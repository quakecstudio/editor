// SPDX-License-Identifier: GPL-3.0-or-later

//! `project.export` (P4-28, QA-15): the open project as a zip players install, the mod folder
//! with its programs, its own assets and the notices, never id's game data (LIC-4, LIC-5).
//!
//! What goes in, under `<mod>/` in the zip:
//!
//! - each module's program, from `build/<mod>/` after a build: `progs.dat`, and `csprogs.dat`
//!   or `menu.dat` when the project has those modules. Line maps (`.lno`) stay out;
//! - the project's own assets: every file under its `ASSET_DIRS`, map sources (`.map`) left
//!   out, either as they are or packed into `pak0.pak`;
//! - the mod's `descript.ion` and `bindlist.lst` from `build/<mod>/`, when the project gives
//!   them (MODF-3.2);
//! - `README.txt`, written here: what the mod is, the game it needs and how to install it;
//! - the project's license and notice files, as they are (`NOTICE_PREFIXES`).
//!
//! It reads nothing of `build/` but the programs and those two files, so it never follows the
//! run roots' links under `build/run/` (ADR-0008), and it never follows a link anywhere else.
//! It refuses a file
//! that is id's: one whose size and MD5 are a row of `FS_KNOWN_FILES` (FS-6.2), or whose bytes
//! are a member of a PAK in the game folder's `id1` or `rerelease/id1`. Exporting the same
//! sources twice gives the same zip.

use std::collections::BTreeMap;
use std::fmt;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use qs_commands::{Command, Outcome, Precondition};
use qs_pak::{Pak, PakWriteError, write_pak};
use qs_vfs::StdFs;
use qs_vfs::zip::{NewMember, ZipWriteError, write_zip};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::games::GameName;
use crate::mod_files::{BINDLIST, DESCRIPT_ION, ModFileTexts};
use crate::preview::{HasPreview, Installs, placed_program};
use crate::{Workbench, WorkbenchError};

/// The id of `project.export`.
pub const PROJECT_EXPORT: &str = "project.export";

/// The folders of a project holding its own assets, as a Quake game directory names them.
pub(crate) const ASSET_DIRS: [&str; 7] =
    ["maps", "progs", "sound", "gfx", "music", "textures", "env"];

/// The asset folder that holds maps.
pub(crate) const MAPS_DIR: &str = "maps";

/// The ending of a map's source, which the export leaves out.
const MAP_SOURCE: &str = "map";

/// The beginnings of the names of the project's license and notice files, matched without
/// regard to case: `COPYING`, `LICENSE.txt`, `NOTICE.md`, `ATTRIBUTION.md` and the like.
pub(crate) const NOTICE_PREFIXES: [&str; 5] =
    ["copying", "license", "licence", "notice", "attribution"];

/// The parameters of `project.export`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExportParams {
    /// Pack the assets into `pak0.pak` in the mod folder instead of leaving them as files.
    #[serde(default)]
    pub pak: bool,
    /// Where to write the zip; `build/<mod>.zip` in the project when absent.
    #[serde(default)]
    pub out: Option<PathBuf>,
    /// The game folder whose base folders (`id1`, `rerelease/id1`, `data1`) the export is
    /// checked against, so that nothing of id's or Raven's is shipped. When absent, the folder
    /// Play uses for the exported modules' game (PRJ-3.14), else the first install of it found
    /// (FS-6).
    #[serde(default)]
    pub game: Option<PathBuf>,
    /// The module whose program goes in where several modules build a file of the same name,
    /// as a project's alternative builds do; when absent, the module chosen for Play
    /// (`project.choose_module`), else the first of them declared.
    #[serde(default)]
    pub module: Option<String>,
}

impl GameName {
    /// What the README says the mod needs.
    const fn described(self) -> &'static str {
        match self {
            Self::Quake => "the original Quake (1996), registered: id1/pak0.pak and id1/pak1.pak",
            Self::QuakeRerelease => "Quake's 2021 rerelease (Quake Enhanced)",
            Self::QuakeWorld => {
                "QuakeWorld, over the original Quake's id1/pak0.pak and id1/pak1.pak"
            }
            Self::Hexen2 => "Hexen II: data1/pak0.pak and data1/pak1.pak",
        }
    }

    /// Whose game data the mod leaves out: the game's developer's.
    const fn data_owner(self) -> &'static str {
        match self {
            Self::Quake | Self::QuakeRerelease | Self::QuakeWorld => "id Software",
            Self::Hexen2 => "Raven Software",
        }
    }
}

/// What `project.export` answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Exported {
    /// The zip written.
    pub path: PathBuf,
    /// The mod folder's name, the zip's top folder.
    pub mod_name: String,
    /// The game the mod plays (L-182).
    pub game: GameName,
    /// The modules whose programs are in it, in the order declared.
    pub modules: Vec<String>,
    /// Every member of the zip, in its order.
    pub files: Vec<String>,
    /// The assets the project's attribution file does not name, so whose license is unknown;
    /// every asset when the project has none.
    pub unknown_license: Vec<String>,
}

/// Why a mod could not be exported.
#[derive(Debug)]
pub enum ExportError {
    /// The project could not be opened or built.
    Workbench(WorkbenchError),
    /// These modules have errors, so they have no program to export.
    NotBuilt(Vec<String>),
    /// A file of the export is id's game data.
    IdData {
        /// The project's file.
        file: PathBuf,
        /// What of id's it is.
        is: String,
    },
    /// A file could not be read or the zip written.
    Io {
        /// The file.
        path: PathBuf,
        /// The system's message.
        message: String,
    },
    /// The assets cannot go in a PAK.
    Pak(PakWriteError),
    /// The zip cannot be written.
    Zip(ZipWriteError),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Workbench(error) => error.fmt(f),
            Self::NotBuilt(modules) => write!(
                f,
                "the project does not build, so there is nothing to export: {} has errors",
                modules.join(", ")
            ),
            Self::IdData { file, is } => write!(
                f,
                "{} is id Software's game data ({is}), which a mod must never include; remove it \
                 from the project",
                file.display()
            ),
            Self::Io { path, message } => write!(f, "{}: {message}", path.display()),
            Self::Pak(error) => write!(f, "the assets cannot be packed: {error}"),
            Self::Zip(error) => write!(f, "the zip cannot be written: {error}"),
        }
    }
}

impl std::error::Error for ExportError {}

/// A file of the export, before it is zipped: its path in the mod folder and its bytes, and
/// the file it came from.
struct Piece {
    name: String,
    data: Vec<u8>,
    from: PathBuf,
}

impl<L: qc_project::Loader> Workbench<L> {
    /// Builds the open project and exports it as [`ExportParams`] asks, checked against the
    /// game folder `params` names, else the one of `installs` for the exported modules' game
    /// (PRJ-3.14).
    ///
    /// # Errors
    ///
    /// [`ExportError`]: no project, a module that does not build, id's data among the files, or
    /// a file that cannot be read or written.
    pub fn export(
        &mut self,
        params: &ExportParams,
        installs: &Installs,
    ) -> Result<Exported, ExportError> {
        if let Some(name) = &params.module {
            self.known_module(name).map_err(ExportError::Workbench)?;
        }
        // PRJ-3.16: the modules exported, built alone, so an alternative left out neither
        // writes over their programs nor stops the export.
        let exported = self.exported_modules(params.module.as_deref());
        let modules: Vec<String> = exported.iter().map(|(module, _)| module.clone()).collect();
        let built = self
            .build_where(|name| modules.iter().any(|module| module == name))
            .map_err(ExportError::Workbench)?;
        let failed: Vec<String> = built
            .iter()
            .filter(|module| !module.built)
            .map(|module| module.name.clone())
            .collect();
        if !failed.is_empty() {
            return Err(ExportError::NotBuilt(failed));
        }
        let info = self
            .project_info()
            .ok_or(ExportError::Workbench(WorkbenchError::NoProject))?;
        let root = info.root;
        let build = root.join("build");
        // PRJ-3.11: the zip's folder is the project's mod, the folder Play runs, whatever
        // folder under `build` each module writes its program to.
        let mod_name = self
            .host
            .project_mod()
            .map(str::to_owned)
            .ok_or(ExportError::Workbench(WorkbenchError::NoProject))?;
        // PRJ-3.18: the program Play plays under the name it plays it by in the mod's folder,
        // each other under its own.
        let mut programs = Vec::new();
        for module in &built {
            let name = exported
                .iter()
                .find(|(exported, _)| *exported == module.name)
                .map_or_else(String::new, |(_, name)| name.to_string_lossy().into_owned());
            programs.push(Piece {
                name,
                data: read(&module.output)?,
                from: module.output.clone(),
            });
        }
        // MODF-3.2: the mod's `descript.ion` and `bindlist.lst`, which the build wrote into the
        // mod's folder (MODF-3.4), when the project gives them.
        let texts = ModFileTexts(self.host.project_mod_files());
        let folder = build.join(&mod_name);
        for (name, given) in [
            (DESCRIPT_ION, texts.descript().is_some()),
            (BINDLIST, texts.bindlist().is_some()),
        ] {
            if given {
                let from = folder.join(name);
                programs.push(Piece {
                    name: name.to_owned(),
                    data: read(&from)?,
                    from,
                });
            }
        }
        // PRJ-3.16: the game of the programs exported, not of an alternative left out.
        let game = self.game_where(|module| modules.iter().any(|name| name == module.name));
        let assets = collect_assets(&root)?;
        let notices = collect_notices(&root)?;
        let title = game.flavour().title();
        let install = match params.game.as_deref().or_else(|| installs.of(title)) {
            Some(folder) => title.examine_folder(folder),
            None => title.find_installs().into_iter().next(),
        };
        let id_files = IdFiles::of(install.as_ref());
        for piece in programs.iter().chain(&assets).chain(&notices) {
            id_files.refuse(piece)?;
        }
        let unknown_license = unknown_licenses(&root, &assets);
        let mut pieces: Vec<Piece> = programs;
        if params.pak && !assets.is_empty() {
            let files: Vec<(&str, &[u8])> = assets
                .iter()
                .map(|piece| (piece.name.as_str(), piece.data.as_slice()))
                .collect();
            pieces.push(Piece {
                name: "pak0.pak".to_owned(),
                data: write_pak(&files).map_err(ExportError::Pak)?,
                from: root.clone(),
            });
        } else {
            pieces.extend(assets);
        }
        pieces.extend(notices);
        pieces.sort_by(|a, b| a.name.cmp(&b.name));
        let built_on = self.host.project_base().map(str::to_owned);
        let readme = readme(&mod_name, game, built_on.as_deref(), &pieces);
        pieces.push(Piece {
            name: "README.txt".to_owned(),
            data: readme.into_bytes(),
            from: root,
        });
        pieces.sort_by(|a, b| a.name.cmp(&b.name));
        let members: Vec<NewMember> = pieces
            .into_iter()
            .map(|piece| NewMember {
                name: format!("{mod_name}/{}", piece.name),
                data: piece.data,
            })
            .collect();
        let zip = write_zip(&members).map_err(ExportError::Zip)?;
        let path = params
            .out
            .clone()
            .unwrap_or_else(|| build.join(format!("{mod_name}.zip")));
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|e| io(folder, &e))?;
        }
        fs::write(&path, zip).map_err(|e| io(&path, &e))?;
        Ok(Exported {
            path,
            mod_name,
            game,
            modules,
            files: members.into_iter().map(|member| member.name).collect(),
            unknown_license,
        })
    }

    /// The modules `project.export` takes, in the order declared, each with the file name its
    /// program is exported under: the module Play plays, the one called `named`, else the one
    /// chosen for Play while the project has it, else the first, under the name Play plays it
    /// by (PRJ-3.18), each other under its own. Of modules whose programs have the same file
    /// name, the one Play plays is taken, else the first (PRJ-3.16).
    fn exported_modules(&mut self, named: Option<&str>) -> Vec<(String, std::ffi::OsString)> {
        let root = self.root().map_or_default(Path::to_path_buf);
        let mod_name = self.host.project_mod().unwrap_or_default().to_owned();
        let preferred = named
            .map(str::to_owned)
            .or_else(|| self.played_module())
            .or_else(|| self.module_names().into_iter().next());
        let outputs: Vec<(String, PathBuf)> = self
            .host
            .project_modules()
            .iter()
            .map(|module| (module.name.to_owned(), module.output.to_path_buf()))
            .collect();
        let mut taken: Vec<(usize, std::ffi::OsString, String)> = Vec::new();
        for (index, (name, output)) in outputs.iter().enumerate() {
            let preferred = preferred.as_deref() == Some(name.as_str());
            let file = if preferred {
                let game = self.module_game(name);
                placed_program(&root, &mod_name, output, game)
                    .file_name()
                    .unwrap_or_default()
                    .to_owned()
            } else {
                output.file_name().unwrap_or_default().to_owned()
            };
            match taken.iter_mut().find(|(_, taken, _)| *taken == file) {
                None => taken.push((index, file, name.clone())),
                Some(slot) if preferred => *slot = (index, file, name.clone()),
                Some(_) => {}
            }
        }
        taken.sort_by_key(|(index, _, _)| *index);
        taken
            .into_iter()
            .map(|(_, file, name)| (name, file))
            .collect()
    }
}

/// The error of `path`.
fn io(path: &Path, error: &std::io::Error) -> ExportError {
    ExportError::Io {
        path: path.to_path_buf(),
        message: error.to_string(),
    }
}

/// The bytes of the file at `path`.
fn read(path: &Path) -> Result<Vec<u8>, ExportError> {
    fs::read(path).map_err(|e| io(path, &e))
}

/// The project's assets as Play places them ([`asset_files`]), each read: of the `maps` folder
/// the compiled maps alone, never what a compile or an autosave leaves beside them.
fn collect_assets(root: &Path) -> Result<Vec<Piece>, ExportError> {
    asset_files(root)?
        .into_iter()
        .map(|(name, from)| {
            Ok(Piece {
                name,
                data: read(&from)?,
                from,
            })
        })
        .collect()
}

/// The files of a compiled map the game reads beside each other: the BSP, its coloured light
/// (BSP-18.2) and the entities that override its own (BSP-19.1).
pub(crate) const MAP_FILES: [&str; 3] = ["bsp", "lit", "ent"];

/// Every file of the project's own assets, by its path in the mod folder and where it is:
/// what Play places where the game reads it (ADR-0008). Of the `maps` folder these are the
/// compiled maps alone, each a level or a model of an item (`maps/b_bh25.bsp`), with its
/// [`MAP_FILES`]: not what a compile leaves beside them.
pub(crate) fn asset_files(root: &Path) -> Result<BTreeMap<String, PathBuf>, ExportError> {
    let mut found = BTreeMap::new();
    for dir in ASSET_DIRS {
        walk(&root.join(dir), dir, &mut found)?;
    }
    found.retain(|name, _| {
        let name = Path::new(name);
        !name.starts_with(MAPS_DIR)
            || name
                .extension()
                .is_some_and(|ending| MAP_FILES.iter().any(|map| ending.eq_ignore_ascii_case(map)))
    });
    Ok(found)
}

/// The files under `dir`, by `prefix/<path under dir>`; links and `.map` files are not taken.
fn walk(
    dir: &Path,
    prefix: &str,
    found: &mut BTreeMap<String, PathBuf>,
) -> Result<(), ExportError> {
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return Ok(());
    };
    if !meta.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir).map_err(|e| io(dir, &e))? {
        let entry = entry.map_err(|e| io(dir, &e))?;
        let path = entry.path();
        let kind = entry.file_type().map_err(|e| io(&path, &e))?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let inside = format!("{prefix}/{name}");
        if kind.is_dir() {
            walk(&path, &inside, found)?;
        } else if kind.is_file()
            && !Path::new(&name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(MAP_SOURCE))
        {
            found.insert(inside, path);
        }
    }
    Ok(())
}

/// The project's license and notice files at its top, by name.
fn collect_notices(root: &Path) -> Result<Vec<Piece>, ExportError> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root).map_err(|e| io(root, &e))? {
        let entry = entry.map_err(|e| io(root, &e))?;
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let lower = name.to_lowercase();
        let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
        if is_file && NOTICE_PREFIXES.iter().any(|p| lower.starts_with(p)) {
            found.push(Piece {
                name,
                data: read(&path)?,
                from: path,
            });
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

/// The assets the project's `ATTRIBUTION.md` does not name, by path in the mod folder or by
/// file name; all of them when it has none. A compiled map whose `.map` source is beside it in
/// the project is the author's own work, so its license is known.
fn unknown_licenses(root: &Path, assets: &[Piece]) -> Vec<String> {
    let attribution = fs::read_dir(root)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .find(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.to_lowercase().starts_with("attribution"))
        })
        .and_then(|entry| fs::read_to_string(entry.path()).ok())
        .unwrap_or_default();
    assets
        .iter()
        .filter(|piece| {
            let file = piece.name.rsplit('/').next().unwrap_or(&piece.name);
            let own_map = Path::new(&piece.name).starts_with(MAPS_DIR)
                && piece.from.with_extension(MAP_SOURCE).is_file();
            !own_map && !attribution.contains(&piece.name) && !attribution.contains(file)
        })
        .map(|piece| piece.name.clone())
        .collect()
}

/// How a mod built on the add-on `base` (PRJ-2.13) is started, for the README: Ironwail adds
/// a directory for each `-game` in turn (FS-1.11), and QuakeSpasm takes the two mission
/// packs by their own options before one `-game` (FS-1.7).
fn built_on(mod_name: &str, base: &str) -> String {
    let mut text = format!(
        "\n{mod_name} is built on {base}, which the engine must load under it. An engine that\n\
         adds a folder for each -game in turn, as Ironwail does, takes them in that order:\n   \
         ironwail -game {base} -game {mod_name}\n"
    );
    if MISSION_PACK_OPTIONS
        .iter()
        .any(|pack| pack.eq_ignore_ascii_case(base))
    {
        let option = base.to_ascii_lowercase();
        _ = write!(
            text,
            "QuakeSpasm takes this mission pack by its own option:\n   \
             quakespasm -{option} -game {mod_name}\n"
        );
    }
    text
}

/// The add-ons QuakeSpasm's `COM_InitFilesystem` adds for an option of their own name
/// (FS-1.7).
const MISSION_PACK_OPTIONS: [&str; 2] = ["hipnotic", "rogue"];

/// The README of the mod `mod_name`, which needs `game` and the add-on `base` when it is
/// built on one, holding `pieces`.
fn readme(mod_name: &str, game: GameName, base: Option<&str>, pieces: &[Piece]) -> String {
    let install = match (base, game) {
        (Some(base), GameName::Hexen2) => format!(
            "1. Unzip this archive into your Hexen II folder, the one that holds data1 and\n   \
             {base}, so that {mod_name} sits beside them.\n\
             2. Start a Hexen II engine with {base} and then -game {mod_name}.\n"
        ),
        (Some(base), GameName::Quake | GameName::QuakeRerelease | GameName::QuakeWorld) => format!(
            "1. Unzip this archive into the folder of your Quake install that holds {base},\n   \
             so that {mod_name} sits beside it and id1.\n\
             2. Start an engine with both.{}",
            built_on(mod_name, base)
        ),
        (None, game) => match game {
            GameName::Quake => format!(
                "1. Unzip this archive into your Quake folder, the one that holds id1, so that\n   \
             {mod_name} sits beside id1.\n\
             2. Start a Quake engine with -game {mod_name}, for example:\n   \
             quakespasm -game {mod_name}\n   ironwail -game {mod_name}\n   \
             vkquake -game {mod_name}\n"
            ),
            GameName::QuakeRerelease => format!(
                "1. Unzip this archive into the rerelease folder of your Quake install, the\n   \
             one that holds the rerelease's id1, so that {mod_name} sits beside it.\n\
             2. Start an engine that plays the rerelease with -game {mod_name}, for example:\n   \
             ironwail -game {mod_name}\n   vkquake -game {mod_name}\n"
            ),
            GameName::QuakeWorld => format!(
                "1. Unzip this archive into your Quake folder, the one that holds id1, so that\n   \
             {mod_name} sits beside id1.\n\
             2. Start a QuakeWorld server and client with -game {mod_name}, for example:\n   \
             mvdsv -game {mod_name}\n   fteqw -game {mod_name}\n"
            ),
            GameName::Hexen2 => format!(
                "1. Unzip this archive into your Hexen II folder, the one that holds data1, so\n   \
             that {mod_name} sits beside data1.\n\
             2. Start a Hexen II engine with -game {mod_name}, for example:\n   \
             glhexen2 -game {mod_name}\n"
            ),
        },
    };
    let needs = base.map_or_else(String::new, |base| format!(" and its add-on {base}"));
    let mut text = format!(
        "{mod_name}\n{}\n\nA {} mod, made with QuakeC Studio.\n\n\
         It needs {}{needs}. It does not include any of {}'s game data: you need your\n\
         own copy of the game.\n\nInstalling\n----------\n\n{install}\nContents\n--------\n\n",
        "=".repeat(mod_name.chars().count()),
        game.label(),
        game.described(),
        game.data_owner()
    );
    for piece in pieces {
        _ = writeln!(text, "{mod_name}/{}", piece.name);
    }
    let notices: Vec<&str> = pieces
        .iter()
        .map(|piece| piece.name.as_str())
        .filter(|name| {
            let lower = name.to_lowercase();
            !name.contains('/') && NOTICE_PREFIXES.iter().any(|p| lower.starts_with(p))
        })
        .collect();
    text.push_str("\nLicense\n-------\n\n");
    if notices.is_empty() {
        text.push_str("The project has no license file.\n");
    } else {
        _ = writeln!(
            text,
            "The mod's license and notices are in {}, in this folder.",
            notices.join(", ")
        );
    }
    text
}

/// id's files an export is checked against: the members of the game folder's PAKs, by size.
struct IdFiles {
    by_size: BTreeMap<usize, Vec<(PathBuf, String, Vec<u8>)>>,
}

impl IdFiles {
    /// The PAK members of the `id1` of each game `install` holds, wherever the install keeps
    /// it (FS-6.1, FS-6.6, FS-6.7); none without an install.
    fn of(install: Option<&qs_install::Install>) -> Self {
        let mut by_size: BTreeMap<usize, Vec<(PathBuf, String, Vec<u8>)>> = BTreeMap::new();
        for dir in install
            .into_iter()
            .flat_map(|install| [&install.original, &install.rerelease])
            .flatten()
            .map(|base| base.id1.clone())
        {
            for entry in fs::read_dir(&dir).ok().into_iter().flatten().flatten() {
                let path = entry.path();
                let is_pak = path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("pak"));
                let Some(bytes) = is_pak.then(|| fs::read(&path).ok()).flatten() else {
                    continue;
                };
                let Ok(pak) = Pak::read(&bytes) else {
                    continue;
                };
                for member in pak.entries() {
                    if let Ok(data) = pak.entry_data(&bytes, member) {
                        let name = String::from_utf8_lossy(member.name()).into_owned();
                        by_size.entry(data.len()).or_default().push((
                            path.clone(),
                            name,
                            data.to_vec(),
                        ));
                    }
                }
            }
        }
        Self { by_size }
    }

    /// Refuses `piece` when it is id's: a known file of FS-6.2, or a member of the game's PAKs.
    fn refuse(&self, piece: &Piece) -> Result<(), ExportError> {
        let refused = |is: String| ExportError::IdData {
            file: piece.from.clone(),
            is,
        };
        if let Ok((size, md5)) = qs_install::size_and_md5(&StdFs, &piece.from)
            && let Some(known) = qs_install::FS_KNOWN_FILES
                .iter()
                .find(|known| known.size == size && known.md5 == md5)
        {
            return Err(refused(format!(
                "{}/{}, {}",
                known.game_dir, known.name, known.description
            )));
        }
        for (pak, name, data) in self.by_size.get(&piece.data.len()).into_iter().flatten() {
            if *data == piece.data {
                return Err(refused(format!("{name} in {}", pak.display())));
            }
        }
        Ok(())
    }
}

/// `project.export`.
pub(crate) struct ExportProject;

impl<C: HasPreview + 'static> Command<C> for ExportProject {
    const ID: &'static str = PROJECT_EXPORT;
    const SUMMARY: &'static str = "Builds the open project and exports it as a zip players \
        install: its programs, its own assets (optionally in pak0.pak), a README and its \
        license notices, never id's game data.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = ExportParams;
    type Output = Exported;
    type Error = ExportError;

    fn run(
        &self,
        context: &mut C,
        params: ExportParams,
    ) -> Result<Outcome<Exported, C>, ExportError> {
        let (workbench, preview) = context.workbench_and_preview();
        let installs = preview.installs();
        workbench
            .export(&params, &installs)
            .map(Outcome::outside_history)
    }
}

#[cfg(test)]
mod tests;
