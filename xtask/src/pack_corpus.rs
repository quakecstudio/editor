// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask pack-corpus [--dest <dir>] [--write] [<pack>...]` (L-96; MAP-19, ENG-16): reads
//! every BSP, `.lit`, alias model, sprite, texture WAD and picture of each map pack in
//! `corpus/manifest.toml`, loose in the archive or inside its pak files, with this project's
//! readers: `qs-bsp`, `qs-mdl`, `qs-wad` and `qs-render`'s picture decoders. A pack is fetched
//! by name into the cache first (`corpus fetch <pack>`) and read from its archive in place.
//!
//! Each file that does not read is listed with the reader's error; each map and model that
//! reads is measured against every engine's limits (ENGT-5.8, ENGT-5.13), and the limits and
//! formats that stop an engine from loading it are listed. With `--write` the result is
//! `corpus/packs.toml`, which `cargo xtask compatibility` writes into `docs/compatibility.md`:
//! the packs are gigabytes, so the release regenerates the page from this record, not from
//! the packs.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use qs_bsp::lit::Lit;
use qs_bsp::{Bsp, BspLoader, BspVersion};
use qs_mdl::mdl::IdLimits;
use qs_mdl::{Mdl, Sprite};
use qs_pak::Pak;
use qs_render::PictureFormat;
use qs_vfs::zip::{Zip, ZipError};
use qs_wad::map_wad::MapWad;
use qs_workbench::map::budget::{Bsp2, Engine, LineBound, MapBudget, Past, Standing, Used};
use qs_workbench::model_budget::ModelBudget;
use serde::{Deserialize, Serialize};

use crate::corpus::cache_dest;
use crate::corpus::manifest::Manifest;
use crate::download::{CURL, Net};

/// The record `--write` writes, relative to the repository.
pub(crate) const RECORD: &str = "corpus/packs.toml";

/// `cargo xtask pack-corpus [--dest <dir>] [--write] [<pack>...]`.
#[derive(clap::Parser, Debug)]
pub(crate) struct Args {
    /// The cache directory, `$QS_TEST_ASSETS` or the user's cache by default.
    #[arg(long)]
    dest: Option<PathBuf>,
    /// Write the result to corpus/packs.toml, replacing the named packs' entries.
    #[arg(long)]
    write: bool,
    /// The packs, every usable one when none is named.
    ids: Vec<String>,
}

/// What a file of a pack is, by its extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A map, read by `qs-bsp`.
    Bsp,
    /// A map's coloured light, read against its map's light.
    Lit,
    /// An alias model, read by `qs-mdl` without id's own limits (MDL-1.12).
    Mdl,
    /// A Quake III model, which no reader of this project reads.
    Md3,
    /// A sprite, read by `qs-mdl`.
    Spr,
    /// A texture WAD a map names, WAD2 or WAD3, read by `qs-wad`.
    Wad,
    /// A picture: TGA, PNG, JPEG or PCX, read by `qs-render`.
    Picture(PictureFormat),
    /// A pak file, whose entries are read in turn.
    Pak,
}

impl Kind {
    /// The kind of the file called `name`, by its extension; `None` for one not read.
    fn of(name: &str) -> Option<Self> {
        let ext = name.rsplit_once('.').map(|(_, ext)| ext)?;
        let known = [
            ("bsp", Self::Bsp),
            ("lit", Self::Lit),
            ("mdl", Self::Mdl),
            ("md3", Self::Md3),
            ("spr", Self::Spr),
            ("wad", Self::Wad),
            ("pak", Self::Pak),
        ];
        known
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(ext))
            .map(|&(_, kind)| kind)
            .or_else(|| PictureFormat::of_extension(ext).map(Self::Picture))
    }

    /// The name the record counts it under.
    const fn label(self) -> &'static str {
        match self {
            Self::Bsp => "bsp",
            Self::Lit => "lit",
            Self::Mdl => "mdl",
            Self::Md3 => "md3",
            Self::Spr => "spr",
            Self::Wad => "wad",
            Self::Picture(_) => "image",
            Self::Pak => "pak",
        }
    }
}

/// One pack's result.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PackRecord {
    /// The pack's manifest id.
    pub(crate) id: String,
    /// For each kind of file, how many there are and how many read.
    pub(crate) read: BTreeMap<String, Count>,
    /// Each file that does not read, or that an engine does not load, and why.
    #[serde(default)]
    pub(crate) finding: Vec<Finding>,
}

impl PackRecord {
    /// Prints its counts and findings.
    fn print(&self) {
        let counts: Vec<String> = self
            .read
            .iter()
            .map(|(kind, count)| format!("{}/{} {kind}", count.read, count.files))
            .collect();
        println!("pack {}: read {}", self.id, counts.join(", "));
        for finding in &self.finding {
            println!("  {}: {}", finding.file, finding.finding);
        }
    }
}

/// How many files of a kind there are, and how many of them read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Count {
    pub(crate) files: usize,
    pub(crate) read: usize,
}

/// A file and what was found of it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Finding {
    /// The file: its path in the archive, then its name in a pak after a colon.
    pub(crate) file: String,
    /// Why it does not read, or the limits and formats that stop engines from loading it.
    pub(crate) finding: String,
}

/// `corpus/packs.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Record {
    #[serde(default)]
    pub(crate) pack: Vec<PackRecord>,
}

impl Record {
    /// The record at `path`; an empty one when there is no file.
    pub(crate) fn load(path: &Path) -> Result<Self, String> {
        match fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// The record of pack `id`.
    pub(crate) fn of(&self, id: &str) -> Option<&PackRecord> {
        self.pack.iter().find(|p| p.id == id)
    }

    /// Replaces the entry of `found`'s pack, keeping the others in manifest order.
    fn put(&mut self, found: PackRecord, m: &Manifest) {
        self.pack.retain(|p| p.id != found.id);
        self.pack.push(found);
        let at = |id: &str| m.pack.iter().position(|e| e.id == id).unwrap_or(usize::MAX);
        self.pack.sort_by_key(|p| at(&p.id));
    }

    /// The file's text: a header, then the packs.
    fn text(&self) -> Result<String, String> {
        let body = toml::to_string(self).map_err(|e| e.to_string())?;
        Ok(format!(
            "# Generated by `cargo xtask pack-corpus --write` (L-96); do not edit by hand.\n\
             # For each map pack of corpus/manifest.toml read: how many files of each kind read,\n\
             # and each file that did not read or that an engine does not load.\n\n{body}"
        ))
    }
}

/// A map's light, kept to read the map's `.lit` against it.
type LightLens = BTreeMap<String, usize>;

/// Reads one pack's files into its record.
#[derive(Default)]
struct Reader {
    found: PackRecord,
    /// The light lump's length of each map read, by its whole path and by its
    /// [`game_stem`], both without extension and lowercase.
    light: LightLens,
    /// Each `.lit` met, read once every map of the pack is: a map and its light may lie
    /// on either side of a pak.
    lits: Vec<(String, Vec<u8>)>,
}

impl Reader {
    /// Counts a file of `kind`, and lists it when `outcome` is a finding.
    fn count(&mut self, kind: Kind, file: &str, outcome: Outcome) {
        let count = self.found.read.entry(kind.label().to_owned()).or_default();
        count.files = count.files.saturating_add(1);
        let finding = match outcome {
            Outcome::Read => None,
            Outcome::Stops(why) => Some(why),
            Outcome::NotRead(why) => return self.list(file, why),
        };
        count.read = count.read.saturating_add(1);
        if let Some(finding) = finding {
            self.list(file, finding);
        }
    }

    /// Lists `finding` of `file`.
    fn list(&mut self, file: &str, finding: String) {
        self.found.finding.push(Finding {
            file: file.to_owned(),
            finding,
        });
    }

    /// Reads one file that is not a pak; a `.lit` waits in `lits` for its map.
    fn file(&mut self, kind: Kind, file: &str, bytes: &[u8]) {
        let outcome = match kind {
            Kind::Bsp => self.bsp(file, bytes),
            Kind::Lit => {
                self.lits.push((file.to_owned(), bytes.to_vec()));
                return;
            }
            Kind::Mdl => mdl(file, bytes),
            Kind::Md3 => Outcome::NotRead("no reader of this project reads MD3 models".to_owned()),
            Kind::Spr => Sprite::read(bytes)
                .map_or_else(|e| Outcome::NotRead(e.to_string()), |_| Outcome::Read),
            Kind::Wad => MapWad::read(bytes)
                .map_or_else(|e| Outcome::NotRead(e.to_string()), |_| Outcome::Read),
            Kind::Picture(format) => match format.decode(bytes) {
                Some(_) => Outcome::Read,
                None => Outcome::NotRead(format!("the {format:?} decoder refuses it")),
            },
            Kind::Pak => return,
        };
        self.count(kind, file, outcome);
    }

    /// Reads a map, keeps its light's length for its `.lit`, and measures it.
    fn bsp(&mut self, file: &str, bytes: &[u8]) -> Outcome {
        match Bsp::read(bytes, BspLoader::default()) {
            Ok(bsp) => {
                self.light.insert(game_stem(file), bsp.lighting.len());
                self.light.insert(whole_stem(file), bsp.lighting.len());
                if bsp.version == BspVersion::Valve {
                    return Outcome::Stops(VALVE.to_owned());
                }
                map_stops(&MapBudget::of_bsp(&bsp, &Engine::ALL))
            }
            Err(e) => Outcome::NotRead(e.to_string()),
        }
    }

    /// Reads the `.lit` called `file` against the map of its name beside it, or else the map
    /// of its game path: a patch pak's map and light replace both of an earlier pak's.
    fn lit(&mut self, file: &str, bytes: &[u8]) {
        let beside = self.light.get(&whole_stem(file));
        let outcome = match beside.or_else(|| self.light.get(&game_stem(file))) {
            Some(&len) => Lit::read(bytes, len)
                .map_or_else(|e| Outcome::NotRead(e.to_string()), |_| Outcome::Read),
            None => Outcome::NotRead("no map of its name was read before it".to_owned()),
        };
        self.count(Kind::Lit, file, outcome);
    }

    /// Reads every entry of the pak `file` holds in `bytes`.
    fn pak(&mut self, file: &str, bytes: &[u8]) {
        let pak = match Pak::read(bytes) {
            Ok(pak) => pak,
            Err(e) => return self.count(Kind::Pak, file, Outcome::NotRead(e.to_string())),
        };
        self.count(Kind::Pak, file, Outcome::Read);
        let named = |entry: &qs_pak::Entry| -> String {
            entry.name().iter().map(|&b| char::from(b)).collect()
        };
        for entry in pak.entries() {
            let name = named(entry);
            let Some(kind) = Kind::of(&name).filter(|&kind| kind != Kind::Pak) else {
                continue;
            };
            let at = format!("{file}:{name}");
            match pak.entry_data(bytes, entry) {
                Ok(data) => self.file(kind, &at, data),
                Err(e) => self.count(kind, &at, Outcome::NotRead(e.to_string())),
            }
        }
    }

    /// Reads every file of the archive `zip`, then the `.lit` files against their maps.
    /// A name met twice, in any case, is read once: an engine finds one file by a name.
    fn archive(&mut self, zip: &mut Zip<File>) {
        let names: Vec<String> = zip.names().map(str::to_owned).collect();
        let mut seen = BTreeSet::new();
        for name in &names {
            let Some(kind) = Kind::of(name) else {
                continue;
            };
            if !seen.insert(name.to_lowercase()) {
                continue;
            }
            match zip.read(name) {
                Ok(Some(bytes)) if kind == Kind::Pak => self.pak(name, &bytes),
                Ok(Some(bytes)) => self.file(kind, name, &bytes),
                Ok(None) => {}
                Err(e) => self.count(kind, name, Outcome::NotRead(e.to_string())),
            }
        }
        for (name, bytes) in std::mem::take(&mut self.lits) {
            self.lit(&name, &bytes);
        }
        self.found.finding.sort();
    }
}

/// What reading a file found.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// It reads, and every engine whose limits are known loads it.
    Read,
    /// It reads, and these limits or formats stop an engine from loading it.
    Stops(String),
    /// It does not read, for this reason.
    NotRead(String),
}

/// `file` as the game finds it, lowercase and without its extension: from its `maps/`
/// directory on, past any pak or game directory, so a map and its `.lit` share it wherever
/// each lies.
fn game_stem(file: &str) -> String {
    let path = file
        .rsplit_once(':')
        .map_or(file, |(_, name)| name)
        .to_lowercase();
    let path = match path.rfind("maps/") {
        Some(at) if at == 0 || path.get(..at).is_some_and(|dir| dir.ends_with('/')) => {
            path.get(at..).unwrap_or(&path).to_owned()
        }
        _ => path,
    };
    path.rsplit_once('.')
        .map_or(path.as_str(), |(stem, _)| stem)
        .to_owned()
}

/// `file` whole, lowercase and without its extension: a map and its `.lit` side by side.
fn whole_stem(file: &str) -> String {
    let path = file.to_lowercase();
    path.rsplit_once('.')
        .map_or(path.as_str(), |(stem, _)| stem)
        .to_owned()
}

/// The finding of a Half-Life map: ENGT-5.6 records which engines read BSP2, not version 30.
const VALVE: &str = "a Half-Life version 30 map, which the engine table does not record";

/// The alias model `file` read whole, past id's own limits (MDL-1.12), and measured; one that
/// does not read is refused with the engine's message, naming it.
fn mdl(file: &str, bytes: &[u8]) -> Outcome {
    match Mdl::read_with(bytes, IdLimits::Unchecked) {
        Ok(model) => {
            let budget = ModelBudget::of(&model, &Engine::ALL);
            let stops = budget.engines.iter().flat_map(|engine| {
                engine.lines.iter().filter_map(|line| {
                    refused(line.standing, &line.bound)
                        .map(|most| format!("{} {} past {most}", line.used, line.name))
                        .map(|limit| (engine.name.clone(), limit))
                })
            });
            stops_outcome(stops)
        }
        Err(e) => Outcome::NotRead(e.message(file)),
    }
}

/// The bound a line is past that refuses what is past it (ENGT-5.5); `None` for one within
/// its bound or past one the engine only warns of.
fn refused(standing: Standing, bound: &LineBound) -> Option<usize> {
    match (standing, bound) {
        (
            Standing::Past,
            LineBound::At {
                most,
                past: Past::Refused,
                ..
            },
        ) => Some(*most),
        _ => None,
    }
}

/// What stops each engine of `budget` from loading the map: a limit it refuses past
/// (ENGT-5.8), or BSP2 when it does not read BSP2 (ENGT-5.6).
fn map_stops(budget: &MapBudget) -> Outcome {
    let bsp2 = matches!(budget.format, Some(qs_map_edit::Written::Bsp2 { .. }));
    let stops = budget.engines.iter().flat_map(|engine| {
        let format = (bsp2 && engine.bsp2 == Bsp2::DoesNotRead).then(|| {
            (
                engine.name.clone(),
                "BSP2, which it does not read".to_owned(),
            )
        });
        let limits = engine.lines.iter().filter_map(|line| {
            let Used::Count { count, .. } = line.used else {
                return None;
            };
            refused(line.standing, &line.bound).map(|most| {
                (
                    engine.name.clone(),
                    format!("{count} {} past {most}", line.name),
                )
            })
        });
        format.into_iter().chain(limits)
    });
    stops_outcome(stops)
}

/// [`Outcome::Stops`] naming each engine and what stops it, or [`Outcome::Read`] for none.
fn stops_outcome(stops: impl Iterator<Item = (String, String)>) -> Outcome {
    let mut by_engine: Vec<(String, Vec<String>)> = Vec::new();
    for (engine, why) in stops {
        match by_engine.iter_mut().find(|(name, _)| *name == engine) {
            Some((_, whys)) => whys.push(why),
            None => by_engine.push((engine, vec![why])),
        }
    }
    if by_engine.is_empty() {
        return Outcome::Read;
    }
    let parts: Vec<String> = by_engine
        .into_iter()
        .map(|(engine, whys)| format!("{engine} does not load it: {}", whys.join(", ")))
        .collect();
    Outcome::Stops(parts.join("; "))
}

/// Runs `cargo xtask pack-corpus`.
pub(crate) fn main(root: &Path, args: &Args) -> Result<bool, String> {
    run(root, args, &CURL)
}

/// [`main`] with the files `net` fetches.
fn run(root: &Path, args: &Args, net: &dyn Net) -> Result<bool, String> {
    let m = Manifest::load(&root.join("corpus/manifest.toml"))?;
    let dest = cache_dest(root, args.dest.as_deref())?;
    let ids: Vec<String> = if args.ids.is_empty() {
        m.pack
            .iter()
            .filter(|e| e.usable())
            .map(|e| e.id.clone())
            .collect()
    } else {
        args.ids.clone()
    };
    let record_path = root.join(RECORD);
    let mut record = Record::load(&record_path)?;
    for id in &ids {
        let found = read_pack(&m, id, &dest, net)?;
        found.print();
        record.put(found, &m);
    }
    if args.write {
        fs::write(&record_path, record.text()?)
            .map_err(|e| format!("{}: {e}", record_path.display()))?;
        println!("wrote {RECORD}");
    }
    Ok(true)
}

/// Fetches pack `id` and reads every file of it.
fn read_pack(m: &Manifest, id: &str, dest: &Path, net: &dyn Net) -> Result<PackRecord, String> {
    let archive = m.fetch_pack(id, dest, net)?;
    let mut zip = File::open(&archive)
        .map_err(ZipError::from)
        .and_then(Zip::open)
        .map_err(|e| format!("pack {id}: {}: {e}", archive.display()))?;
    let mut reader = Reader::default();
    id.clone_into(&mut reader.found.id);
    reader.archive(&mut zip);
    Ok(reader.found)
}

#[cfg(test)]
mod tests;
