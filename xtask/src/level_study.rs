// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask level-study` (L-241): measures the levels of games and map packs, and of the
//! level generator, so the generator's numbers come from levels people built rather than
//! guesses.
//!
//! The levels come from three kinds of source, each a column of the report:
//!
//! - a game directory (`--quake <dir>`, `--hexen2 <dir>`): the maps in its pak files, a later
//!   pak's map replacing an earlier one's of the same name, and its loose `maps/*.bsp`;
//! - a map pack of the corpus (`--packs <id>,...`), fetched by checksum, its maps loose in the
//!   archive or in its paks;
//! - the generator (`--seeds <n>`): `n` levels, small, medium and large in turn, painted from the
//!   textures of the first Quake source's levels, compiled with qs-map-bsp and qs-map-vis.
//!
//! Box models (`maps/b_*`) are left out. A source's `.map` files are measured too, for the
//! directions of their brushes' faces, but those under `orig/` (id's vault keeps an earlier
//! copy of each there) or `test/`.
//!
//! Each measure is reduced over a source's levels to its median and its 10th and 90th
//! centiles. The report holds only those: no coordinate, entity or name from any level. With
//! `--write` it replaces the generated part of `docs/level-study.md`, between its markers,
//! and keeps the rest.

mod measure;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use qs_bsp::{Bsp, BspFormat, BspLoader};
use qs_map::MapFile;
use qs_map_edit::textures::GameTextures;
use qs_map_gen::{Classes, Request, Roster, Size};
use qs_map_light::Light;
use qs_map_vis::{Mode, Vis};
use qs_pak::Pak;
use qs_vfs::zip::{Zip, ZipError};

use crate::corpus::cache_dest;
use crate::corpus::manifest::Manifest;
use crate::download::{CURL, Net};
use measure::{Game, Level, Walls, centile, median};

/// The report, relative to the repository.
const REPORT: &str = "docs/level-study.md";
/// The markers around the part of the report the study writes.
const START: &str = "<!-- level-study:start -->";
const END: &str = "<!-- level-study:end -->";
/// The low and high centiles reported beside the median.
const LOW: f64 = 0.1;
const HIGH: f64 = 0.9;
/// The median, as a centile.
const MID: f64 = 0.5;
/// A share is reported in percent.
const PERCENT: f64 = 100.0;
/// How many seconds measuring a level takes before the run names it.
const SLOW: f64 = 30.0;
/// The least share of a column's monsters a class has to be reported.
const LEAST_KIND: f64 = 0.02;

/// `cargo xtask level-study [--quake <dir>]... [--hexen2 <dir>]... [--packs <id>,...]
/// [--seeds <n>] [--write]`.
#[derive(clap::Parser, Debug, Default)]
pub(crate) struct Args {
    /// A Quake game directory (one holding pak files), or a pak file: a column of its own.
    #[arg(long)]
    quake: Vec<PathBuf>,
    /// A Hexen II game directory or pak file, measured by Hexen II's rules.
    #[arg(long)]
    hexen2: Vec<PathBuf>,
    /// Map packs of the corpus, by id, fetched into the cache.
    #[arg(long, value_delimiter = ',')]
    packs: Vec<String>,
    /// How many of the generator's levels to measure.
    #[arg(long, default_value_t = 0)]
    seeds: u64,
    /// The cache directory, `$QS_TEST_ASSETS` or the user's cache by default.
    #[arg(long)]
    dest: Option<PathBuf>,
    /// Write the report into docs/level-study.md.
    #[arg(long)]
    write: bool,
}

/// The levels and map sources of one column.
#[derive(Debug, Default)]
struct Source {
    /// Its column's name.
    label: String,
    /// The game its levels are played in.
    game: Option<Game>,
    /// Each level, by its name and its BSP's bytes.
    levels: Vec<(String, Vec<u8>)>,
    /// Each map source, by its name and its text.
    maps: Vec<(String, Vec<u8>)>,
}

/// What a source's file is, by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    /// A level.
    Level,
    /// A map source.
    Map,
    /// A pak file, whose entries are read in turn.
    Pak,
    /// Nothing the study reads.
    Other,
}

impl Found {
    /// What the file called `name` is.
    fn of(name: &str) -> Self {
        let name = name.replace('\\', "/").to_lowercase();
        let file = name.rsplit('/').next().unwrap_or(&name);
        if file.starts_with("b_") {
            return Self::Other;
        }
        if name.ends_with(".pak") {
            Self::Pak
        } else if name.ends_with(".bsp") && in_maps(&name) {
            Self::Level
        } else if name.ends_with(".map") && !name.contains("/orig/") && !name.contains("/test/") {
            Self::Map
        } else {
            Self::Other
        }
    }
}

/// Whether `name` is a file directly in a `maps` directory: a level, not one of the test or
/// earlier builds the rerelease keeps under `maps/test/` and `maps/vault/`.
fn in_maps(name: &str) -> bool {
    let mut parts = name.rsplit('/');
    parts.next();
    parts.next() == Some("maps")
}

impl Source {
    /// A source called `label` of `game`.
    fn new(label: &str, game: Game) -> Self {
        Self {
            label: label.to_owned(),
            game: Some(game),
            ..Self::default()
        }
    }

    /// Takes the file `name` of `bytes`: a level or a map source, kept by its name so a later
    /// one replaces it, or a pak read in turn.
    fn take(&mut self, name: &str, bytes: Vec<u8>) {
        // A level's key is its path from `maps/` on, the same for a pak's entry, a loose file
        // and an archive's member, so a later copy of a level replaces an earlier one.
        let inner = name
            .rsplit(':')
            .next()
            .unwrap_or(name)
            .replace('\\', "/")
            .to_lowercase();
        let key = match inner.rfind("/maps/") {
            Some(at) => inner
                .get(at.saturating_add(1)..)
                .unwrap_or(&inner)
                .to_owned(),
            None => inner,
        };
        match Found::of(&key) {
            Found::Level => put(&mut self.levels, key, bytes),
            Found::Map => put(&mut self.maps, key, bytes),
            Found::Pak => self.pak(name, &bytes),
            Found::Other => {}
        }
    }

    /// Takes every entry of the pak `name` holds in `bytes`.
    fn pak(&mut self, name: &str, bytes: &[u8]) {
        let Ok(pak) = Pak::read(bytes) else {
            println!("skip  {}: {name}: not a pak", self.label);
            return;
        };
        for entry in pak.entries() {
            let entry_name: String = entry.name().iter().map(|&b| char::from(b)).collect();
            if Found::of(&entry_name) == Found::Other {
                continue;
            }
            if let Ok(data) = pak.entry_data(bytes, entry) {
                self.take(&format!("{name}:{entry_name}"), data.to_vec());
            }
        }
    }

    /// The source of the game directory or pak file `path`.
    fn of_path(path: &Path, game: Game) -> Result<Self, String> {
        let label = path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let mut source = Self::new(&label, game);
        let read = |p: &Path| fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
        if path.is_file() {
            source.take(&path.to_string_lossy(), read(path)?);
            return Ok(source);
        }
        let mut paks: Vec<PathBuf> = fs::read_dir(path)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|p| Found::of(&p.to_string_lossy()) == Found::Pak)
            .collect();
        // pak0 before pak1: a later pak's file replaces an earlier one's.
        paks.sort_by_key(|p| p.to_string_lossy().to_lowercase());
        for pak in &paks {
            source.take(&pak.to_string_lossy(), read(pak)?);
        }
        let maps = path.join("maps");
        if maps.is_dir() {
            for entry in fs::read_dir(&maps)
                .map_err(|e| format!("{}: {e}", maps.display()))?
                .filter_map(Result::ok)
            {
                let file = entry.path();
                source.take(&file.to_string_lossy(), read(&file)?);
            }
        }
        Ok(source)
    }

    /// The source of the corpus pack `id`, fetched into `dest`.
    fn of_pack(m: &Manifest, id: &str, dest: &Path, net: &dyn Net) -> Result<Self, String> {
        let archive = m.fetch_pack(id, dest, net)?;
        let mut zip = fs::File::open(&archive)
            .map_err(ZipError::from)
            .and_then(Zip::open)
            .map_err(|e| format!("pack {id}: {}: {e}", archive.display()))?;
        let mut source = Self::new(id, Game::Quake);
        let names: Vec<String> = zip.names().map(str::to_owned).collect();
        for name in &names {
            if Found::of(name) == Found::Other {
                continue;
            }
            if let Ok(Some(bytes)) = zip.read(name) {
                source.take(name, bytes);
            }
        }
        Ok(source)
    }

    /// The generator's levels of seeds `0..seeds`, painted from the textures of the levels of
    /// `quake`, made in parallel.
    fn of_generator(seeds: u64, quake: &Self) -> Self {
        let textures = &quake.textures();
        let library = &GameTextures::of_levels(&quake.levels, BspFormat::Quake);
        const SIZES: [Size; 3] = [Size::Small, Size::Medium, Size::Large];
        let all: Vec<(u64, Size)> = (0..seeds).zip(SIZES.into_iter().cycle()).collect();
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let chunk = all.len().div_ceil(threads).max(1);
        let mut source = Self::new("generator", Game::Quake);
        source.levels = std::thread::scope(|scope| {
            #[expect(
                clippy::needless_collect,
                reason = "every worker starts before the first is joined"
            )]
            let workers: Vec<_> = all
                .chunks(chunk)
                .map(|chunk| {
                    scope.spawn(move || {
                        chunk
                            .iter()
                            .filter_map(|&(seed, size)| {
                                Self::generated(seed, size, (textures, library))
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().unwrap_or_default())
                .collect()
        });
        source
    }

    /// The generator's level of `seed` and `size`, compiled with the textures of `library`, its
    /// visibility and its light, as `map.generate`'s level is by the Full profile; `None`, said
    /// so, when it does not compile.
    fn generated(
        seed: u64,
        size: Size,
        (textures, library): (&[String], &GameTextures),
    ) -> Option<(String, Vec<u8>)> {
        let made = Request {
            seed,
            size,
            textures,
            classes: &Classes::Any,
            roster: Roster::Quake,
            name: "study",
        }
        .generate();
        let compiled = made.ok().and_then(|level| {
            let names: Vec<&[u8]> = level
                .map
                .entities
                .iter()
                .flat_map(|entity| entity.brushes())
                .flat_map(|brush| brush.faces.iter().map(|face| face.texture()))
                .collect();
            let wad = library.wad_of(names);
            qs_map_bsp::Compiler::default()
                .compile(&level.map.to_bytes(), wad.as_deref())
                .ok()
        });
        let lit = compiled.and_then(|compiled| {
            let prt = String::from_utf8(compiled.portal_file?).ok()?;
            let visible = Vis::new(Mode::default()).run(&compiled.bsp, &prt).ok()?;
            Light::default().run(&visible).ok().map(|lit| lit.bsp)
        });
        if lit.is_none() {
            println!("skip  generator: seed {seed} did not compile with vis and light");
        }
        lit.map(|bsp| (format!("seed {seed}"), bsp))
    }

    /// The names of the textures its levels use, for the generator to paint from.
    fn textures(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .levels
            .iter()
            .filter_map(|(_, bytes)| Bsp::read(bytes, BspLoader::default()).ok())
            .flat_map(|bsp| {
                bsp.textures
                    .iter()
                    .flatten()
                    .map(|texture| String::from_utf8_lossy(&texture.name).into_owned())
                    .collect::<Vec<_>>()
            })
            .collect();
        names.sort();
        names.dedup();
        names
    }
}

/// Puts `bytes` in `files` under `key`, replacing a file of that name.
fn put(files: &mut Vec<(String, Vec<u8>)>, key: String, bytes: Vec<u8>) {
    match files.iter_mut().find(|(name, _)| *name == key) {
        Some(slot) => slot.1 = bytes,
        None => files.push((key, bytes)),
    }
}

/// A row of the report: one measure of a level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Metric {
    /// The share of the walls' area on the axes.
    AxisWalls,
    /// At 45 degrees to them.
    DiagonalWalls,
    /// At any other heading.
    OtherWalls,
    /// The share of floors and ceilings that slope.
    Sloped,
    /// The faces in view from the median reached leaf.
    ViewMedian,
    /// From the reached leaf at the 90th centile.
    ViewHigh,
    /// Rooms.
    Rooms,
    /// A room's floor area.
    RoomArea,
    /// Passages.
    Passages,
    /// A passage's width.
    PassageWidth,
    /// A passage's length.
    PassageLength,
    /// The share of passages that bend.
    Bends,
    /// Loops among the rooms.
    Loops,
    /// The share of rooms with one way in.
    DeadEnds,
    /// The share of rooms on the shortest way from the start to the exit.
    MainRoute,
    /// The share of rooms seen two room steps before they are reached.
    SeenAhead,
    /// The height from floor to ceiling.
    Ceiling,
    /// Storeys.
    Storeys,
    /// The rise from the lowest floor to the highest.
    Rise,
    /// Monsters on easy.
    EasyMonsters,
    /// On normal.
    NormalMonsters,
    /// On hard.
    HardMonsters,
    /// Easy's monsters against hard's.
    EasyAgainstHard,
    /// The share of monsters in ambush.
    Ambush,
    /// Items for each monster, in tenths.
    ItemsPerMonster,
    /// Secrets.
    Secrets,
    /// Keys.
    Keys,
    /// Doors.
    Doors,
    /// Plats.
    Plats,
    /// Buttons.
    Buttons,
    /// Lights.
    Lights,
    /// The share of lights below 200.
    DimLights,
    /// The share of lights with a style.
    StyledLights,
    /// The textures a level's faces are drawn with.
    Textures,
    /// The share of the walls painted with the texture most are.
    TopWallTexture,
    /// The mean light of the faces.
    MeanLight,
    /// The light of the darkest tenth of the faces.
    DarkLight,
    /// The light of the brightest tenth of the faces.
    BrightLight,
}

/// Tenths, for a ratio shown whole.
const TENTHS: f64 = 10.0;

/// The tables of the report, each with its title and rows.
const TABLES: [(&str, &[Metric]); 5] = [
    (
        "Walls and floors, by area",
        &[
            Metric::AxisWalls,
            Metric::DiagonalWalls,
            Metric::OtherWalls,
            Metric::Sloped,
        ],
    ),
    (
        "Faces in view: each reached leaf's faces and its PVS's",
        &[Metric::ViewMedian, Metric::ViewHigh],
    ),
    (
        "Rooms and passages, from the player's graph",
        &[
            Metric::Rooms,
            Metric::RoomArea,
            Metric::Passages,
            Metric::PassageWidth,
            Metric::PassageLength,
            Metric::Bends,
            Metric::Loops,
            Metric::DeadEnds,
            Metric::MainRoute,
            Metric::SeenAhead,
            Metric::Ceiling,
            Metric::Storeys,
            Metric::Rise,
        ],
    ),
    (
        "Entities",
        &[
            Metric::EasyMonsters,
            Metric::NormalMonsters,
            Metric::HardMonsters,
            Metric::EasyAgainstHard,
            Metric::Ambush,
            Metric::ItemsPerMonster,
            Metric::Secrets,
            Metric::Keys,
            Metric::Doors,
            Metric::Plats,
            Metric::Buttons,
            Metric::Lights,
            Metric::DimLights,
            Metric::StyledLights,
        ],
    ),
    (
        "Textures and light",
        &[
            Metric::Textures,
            Metric::TopWallTexture,
            Metric::MeanLight,
            Metric::DarkLight,
            Metric::BrightLight,
        ],
    ),
];

impl Metric {
    /// Its heading.
    const fn name(self) -> &'static str {
        match self {
            Self::AxisWalls => "walls on the axes",
            Self::DiagonalWalls => "walls at 45 degrees",
            Self::OtherWalls => "walls at other angles",
            Self::Sloped => "floors and ceilings that slope",
            Self::ViewMedian => "median leaf",
            Self::ViewHigh => "90th centile leaf",
            Self::Rooms => "rooms",
            Self::RoomArea => "room floor area",
            Self::Passages => "passages",
            Self::PassageWidth => "passage width",
            Self::PassageLength => "passage length",
            Self::Bends => "passages that bend",
            Self::Loops => "loops",
            Self::DeadEnds => "rooms with one way in",
            Self::MainRoute => "rooms on the way to the exit",
            Self::SeenAhead => "rooms seen two rooms ahead",
            Self::Ceiling => "floor to ceiling",
            Self::Storeys => "storeys",
            Self::Rise => "rise, lowest to highest floor",
            Self::EasyMonsters => "monsters on easy",
            Self::NormalMonsters => "monsters on normal",
            Self::HardMonsters => "monsters on hard",
            Self::EasyAgainstHard => "easy's monsters against hard's",
            Self::Ambush => "monsters in ambush",
            Self::ItemsPerMonster => "items for each monster, in tenths",
            Self::Secrets => "secrets",
            Self::Keys => "keys",
            Self::Doors => "doors",
            Self::Plats => "plats",
            Self::Buttons => "buttons",
            Self::Lights => "lights",
            Self::DimLights => "lights below 200",
            Self::StyledLights => "lights with a style",
            Self::Textures => "textures",
            Self::TopWallTexture => "walls in the most used texture",
            Self::MeanLight => "mean light of the faces, 0 to 255",
            Self::DarkLight => "light of the darkest tenth of the faces",
            Self::BrightLight => "light of the brightest tenth of the faces",
        }
    }

    /// How its value is shown.
    const fn shown(self) -> Shown {
        match self {
            Self::AxisWalls
            | Self::DiagonalWalls
            | Self::OtherWalls
            | Self::Sloped
            | Self::Bends
            | Self::DeadEnds
            | Self::MainRoute
            | Self::SeenAhead
            | Self::EasyAgainstHard
            | Self::Ambush
            | Self::DimLights
            | Self::StyledLights
            | Self::TopWallTexture => Shown::Share,
            _ => Shown::Whole,
        }
    }

    /// Its value for `level`, `None` where the level has none.
    fn of(self, level: &Level) -> Option<f64> {
        let wall = |n: usize| level.walls.shares().and_then(|s| s.get(n).copied());
        let sight = |share: f64| {
            level
                .sight
                .as_ref()
                .and_then(|s| centile(&mut s.faces.clone(), share))
        };
        let layout = level.layout.as_ref();
        let entities = level.entities.as_ref();
        let surfaces = level.surfaces.as_ref();
        match self {
            Self::AxisWalls => wall(0),
            Self::DiagonalWalls => wall(1),
            Self::OtherWalls => wall(2),
            Self::Sloped => wall(3),
            Self::ViewMedian => sight(MID),
            Self::ViewHigh => sight(HIGH),
            Self::Rooms => layout.map(|x| x.rooms),
            Self::RoomArea => layout.map(|x| x.room_area),
            Self::Passages => layout.map(|x| x.passages),
            Self::PassageWidth => layout.map(|x| x.passage_width),
            Self::PassageLength => layout.map(|x| x.passage_length),
            Self::Bends => layout.map(|x| x.bends),
            Self::Loops => layout.map(|x| x.loops),
            Self::DeadEnds => layout.map(|x| x.dead_ends),
            Self::MainRoute => layout.and_then(|x| x.main_route),
            Self::SeenAhead => layout.map(|x| x.seen_ahead),
            Self::Ceiling => layout.map(|x| x.ceiling),
            Self::Storeys => layout.map(|x| x.storeys),
            Self::Rise => layout.map(|x| x.rise),
            Self::EasyMonsters => entities.map(|e| e.monsters.easy),
            Self::NormalMonsters => entities.map(|e| e.monsters.normal),
            Self::HardMonsters => entities.map(|e| e.monsters.hard),
            Self::EasyAgainstHard => entities
                .and_then(|e| (e.monsters.hard > 0.0).then(|| e.monsters.easy / e.monsters.hard)),
            Self::Ambush => entities.map(|e| e.ambush),
            Self::ItemsPerMonster => entities.map(|e| e.items_per_monster * TENTHS),
            Self::Secrets => entities.map(|e| e.secrets),
            Self::Keys => entities.map(|e| e.keys),
            Self::Doors => entities.map(|e| e.doors),
            Self::Plats => entities.map(|e| e.plats),
            Self::Buttons => entities.map(|e| e.buttons),
            Self::Lights => entities.map(|e| e.lights),
            Self::DimLights => entities.map(|e| e.dim),
            Self::StyledLights => entities.map(|e| e.styled),
            Self::Textures => surfaces.map(|x| x.textures),
            Self::TopWallTexture => surfaces.map(|x| x.top_wall),
            Self::MeanLight => surfaces.map(|x| x.light),
            Self::DarkLight => surfaces.map(|x| x.dark),
            Self::BrightLight => surfaces.map(|x| x.bright),
        }
    }
}

/// How a measure's value is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    /// A share, in percent.
    Share,
    /// A count or a length, whole.
    Whole,
}

impl Shown {
    /// `value` as shown.
    fn text(self, value: f64) -> String {
        match self {
            Self::Share => format!("{:.0}%", value * PERCENT),
            Self::Whole => format!("{value:.0}"),
        }
    }
}

/// One column's measured levels.
struct Column {
    /// Its name.
    label: String,
    /// Its single player levels, those with monsters on hard, measured.
    levels: Vec<Level>,
    /// How many levels it has with no monster on hard: deathmatch levels, starts and ends.
    left_out: usize,
    /// Its map sources' faces, each source's walls.
    maps: Vec<Walls>,
}

impl Column {
    /// Measures every level and map source of `source`.
    fn of(source: &Source) -> Self {
        let game = source.game.unwrap_or(Game::Quake);
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        // Each worker takes the next level left, so one large level holds up only its own.
        let next = AtomicUsize::new(0);
        let measure = || {
            let mut done = Vec::new();
            while let Some((name, bytes)) = source.levels.get(next.fetch_add(1, Ordering::Relaxed))
            {
                let began = std::time::Instant::now();
                let level = Bsp::read_format(bytes, BspLoader::default(), game.format(), &[])
                    .map_err(|e| println!("skip  {name}: {e}"))
                    .ok()
                    .map(|bsp| Level::of(&bsp, game));
                let took = began.elapsed().as_secs_f64();
                if took >= SLOW {
                    println!("slow  {name}: {took:.0} s");
                }
                done.extend(level);
            }
            done
        };
        let measured: Vec<Level> = std::thread::scope(|scope| {
            #[expect(
                clippy::needless_collect,
                reason = "every worker starts before the first is joined"
            )]
            let workers: Vec<_> = (0..threads).map(|_| scope.spawn(measure)).collect();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().unwrap_or_default())
                .collect()
        });
        let (levels, others): (Vec<Level>, Vec<Level>) =
            measured.into_iter().partition(Level::single_player);
        let maps = source
            .maps
            .iter()
            .filter_map(|(_, text)| MapFile::parse(text).ok())
            .map(|map| Walls::of_map(&map))
            .collect();
        println!(
            "read  {}: {} single player levels, {} others, {} map sources",
            source.label,
            levels.len(),
            others.len(),
            source.maps.len()
        );
        Self {
            label: source.label.clone(),
            levels,
            left_out: others.len(),
            maps,
        }
    }

    /// Each monster class's share of its levels' monsters on normal, all together.
    fn mix(&self) -> BTreeMap<String, f64> {
        let mut counts: BTreeMap<String, f64> = BTreeMap::new();
        for entities in self.levels.iter().filter_map(|l| l.entities.as_ref()) {
            for (kind, count) in &entities.kinds {
                *counts.entry(kind.clone()).or_default() += count;
            }
        }
        let total: f64 = counts.values().sum();
        if total > 0.0 {
            for share in counts.values_mut() {
                *share /= total;
            }
        }
        counts
    }

    /// The cell of `measure` over its levels: the median, then the 10th to 90th centiles.
    fn cell(&self, metric: Metric) -> String {
        let mut values: Vec<f64> = self.levels.iter().filter_map(|l| metric.of(l)).collect();
        let (Some(low), Some(mid), Some(high)) = (
            centile(&mut values, LOW),
            median(&mut values),
            centile(&mut values, HIGH),
        ) else {
            return "-".to_owned();
        };
        let shown = metric.shown();
        format!(
            "{} ({} to {})",
            shown.text(mid),
            shown.text(low),
            shown.text(high)
        )
    }
}

/// The generated part of the report for `columns`.
fn report(columns: &[Column]) -> String {
    let mut out = String::new();
    let heading: Vec<String> = columns
        .iter()
        .map(|c| {
            let unmapped = c.levels.iter().filter(|l| l.layout.is_none()).count();
            format!(
                "{} ({}, {}, {unmapped})",
                c.label,
                c.levels.len(),
                c.left_out
            )
        })
        .collect();
    out.push_str(
        "Each cell is the median over the column's single player levels, then the 10th to the \
         90th centile. A level with no monster on hard is left out: deathmatch levels, start \
         maps and end maps. The column's name gives the levels measured, then those left out, then \
         those measured whose search passed a million places and states, which have no rooms \
         and passages.\n",
    );
    for (title, rows) in TABLES {
        _ = write!(
            out,
            "\n### {title}\n\n| Measure | {} |\n",
            heading.join(" | ")
        );
        _ = writeln!(out, "| --- |{}", " --- |".repeat(columns.len()));
        for &row in rows {
            let cells: Vec<String> = columns.iter().map(|c| c.cell(row)).collect();
            _ = writeln!(out, "| {} | {} |", row.name(), cells.join(" | "));
        }
    }
    _ = write!(
        out,
        "\n### Monsters on normal, by class\n\nEach class's share of the column's monsters on \
         normal, over all its levels together; a class under {} of every column is left out.\n\n\
         | Class | {} |\n| --- |{}\n",
        Shown::Share.text(LEAST_KIND),
        heading.join(" | "),
        " --- |".repeat(columns.len())
    );
    let mixes: Vec<BTreeMap<String, f64>> = columns.iter().map(Column::mix).collect();
    let mut kinds: Vec<&String> = mixes
        .iter()
        .flat_map(|mix| {
            mix.iter()
                .filter(|&(_, &share)| share >= LEAST_KIND)
                .map(|(k, _)| k)
        })
        .collect();
    kinds.sort();
    kinds.dedup();
    for kind in kinds {
        let cells: Vec<String> = mixes
            .iter()
            .map(|mix| Shown::Share.text(mix.get(kind).copied().unwrap_or(0.0)))
            .collect();
        _ = writeln!(
            out,
            "| {} | {} |",
            kind.trim_start_matches("monster_"),
            cells.join(" | ")
        );
    }
    let sourced: Vec<&Column> = columns.iter().filter(|c| !c.maps.is_empty()).collect();
    if !sourced.is_empty() {
        out.push_str(
            "\n### Brush faces of the map sources, by area\n\n\
             | Source | Maps | On the axes | At 45 degrees | At other angles | Sloped floors |\n\
             | --- | --- | --- | --- | --- | --- |\n",
        );
        for column in sourced {
            let mut sum = Walls::default();
            for walls in &column.maps {
                sum.axis += walls.axis;
                sum.diagonal += walls.diagonal;
                sum.other += walls.other;
                sum.flat += walls.flat;
                sum.sloped += walls.sloped;
            }
            let shares = sum
                .shares()
                .unwrap_or_default()
                .map(|s| Shown::Share.text(s));
            _ = writeln!(
                out,
                "| {} | {} | {} |",
                column.label,
                column.maps.len(),
                shares.join(" | ")
            );
        }
    }
    out
}

/// Runs `cargo xtask level-study`.
pub(crate) fn main(root: &Path, args: &Args) -> Result<bool, String> {
    run(root, args, &CURL)
}

/// [`main`] with the files `net` fetches.
fn run(root: &Path, args: &Args, net: &dyn Net) -> Result<bool, String> {
    let mut sources = Vec::new();
    for path in &args.quake {
        sources.push(Source::of_path(path, Game::Quake)?);
    }
    for path in &args.hexen2 {
        sources.push(Source::of_path(path, Game::Hexen2)?);
    }
    if !args.packs.is_empty() {
        let m = Manifest::load(&root.join("corpus/manifest.toml"))?;
        let dest = cache_dest(root, args.dest.as_deref())?;
        for id in &args.packs {
            sources.push(Source::of_pack(&m, id, &dest, net)?);
        }
    }
    if args.seeds > 0 {
        let Some(quake) = sources
            .iter()
            .find(|s| s.game == Some(Game::Quake) && !s.textures().is_empty())
        else {
            return Err(
                "--seeds needs a Quake source to take the generator's textures from".into(),
            );
        };
        let generator = Source::of_generator(args.seeds, quake);
        sources.push(generator);
    }
    if sources.is_empty() {
        return Err("no source: name a game directory, a pack or --seeds".into());
    }
    let columns: Vec<Column> = sources.iter().map(Column::of).collect();
    let generated = report(&columns);
    println!("{generated}");
    if args.write {
        let path = root.join(REPORT);
        let text = fs::read_to_string(&path).map_err(|e| format!("{REPORT}: {e}"))?;
        let written = splice(&text, &generated)
            .ok_or_else(|| format!("{REPORT}: no {START} and {END} to write between"))?;
        fs::write(&path, written).map_err(|e| format!("{REPORT}: {e}"))?;
        println!("wrote {REPORT}");
    }
    Ok(true)
}

/// `text` with what lies between its markers replaced by `generated`; `None` without both.
fn splice(text: &str, generated: &str) -> Option<String> {
    let (before, rest) = text.split_once(START)?;
    let (_, after) = rest.split_once(END)?;
    Some(format!("{before}{START}\n\n{generated}\n{END}{after}"))
}

#[cfg(test)]
mod tests;
