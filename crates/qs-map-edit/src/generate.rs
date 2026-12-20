// SPDX-License-Identifier: GPL-3.0-or-later

//! `map.generate` (L-48): a random playable level made by `qs-map-gen` from the textures of
//! the game's own levels and the entity classes the project defines, written into the project
//! as a new map and opened.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use qs_bsp::{Bsp, BspFormat, BspLoader};
use qs_commands::{Command, Outcome, Precondition};
use qs_map_gen::playable::{Ground, Moves, Skill, Trap};
use qs_map_gen::{Classes, Level, LevelForm, LockKind, Request, Size};
use qs_map_vis::{Mode, Vis};
use qs_units::{DVec3, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    HasMap, MapEditError, MapProject, RoomKind, WORLD_CLASSNAME, new_map_path, write_new_map,
};

/// The id of `map.generate`.
pub const MAP_GENERATE: &str = "map.generate";

/// The folder a level is made in when no path is given, and what its file's name starts
/// with, before its size and seed (L-233).
const MAPS_FOLDER: &str = "maps";
const NAME_START: &str = "random";

/// How large a generated level is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LevelSize {
    /// Five rooms.
    Small,
    /// Eight rooms.
    #[default]
    Medium,
    /// Twelve rooms.
    Large,
}

impl LevelSize {
    /// The size's name, as a level's default file name holds it.
    fn name(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }
}

impl From<LevelSize> for Size {
    fn from(size: LevelSize) -> Self {
        match size {
            LevelSize::Small => Self::Small,
            LevelSize::Medium => Self::Medium,
            LevelSize::Large => Self::Large,
        }
    }
}

/// The parameters of `map.generate`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GenerateParams {
    /// The seed: one seed and size give one level. One is drawn when none is given.
    #[serde(default)]
    pub seed: Option<u64>,
    /// How large the level is; medium when not given.
    #[serde(default)]
    pub size: LevelSize,
    /// The `.map` file to make, in the open project; `maps/random_<size>_<seed>.map` when not
    /// given.
    /// One that is there already is refused.
    #[serde(default)]
    pub path: Option<PathBuf>,
}

/// One room of a generated level.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RoomMade {
    /// Its shape.
    pub shape: RoomKind,
    /// Where a player's box stands in it, on its floor: a place to look at it from.
    pub stand: DVec3,
}

/// A lock a generated level has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LockMade {
    /// A door the silver key opens.
    SilverKey,
    /// A door the gold key opens.
    GoldKey,
    /// A door a button elsewhere opens.
    Button,
    /// A door that opens when the monsters of the room before it are dead.
    Arena,
}

impl From<LockKind> for LockMade {
    fn from(kind: LockKind) -> Self {
        match kind {
            LockKind::SilverKey => Self::SilverKey,
            LockKind::GoldKey => Self::GoldKey,
            LockKind::Button => Self::Button,
            LockKind::Arena => Self::Arena,
        }
    }
}

/// The form a generated level takes besides its hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FormMade {
    /// The hook alone.
    Hook,
    /// A great room early on, the rooms of its keys and buttons off it.
    Hub,
    /// A courtyard with a lake of water and a walk around it.
    Lake,
    /// Courtyards open into each other under the sky.
    Canyon,
}

impl From<LevelForm> for FormMade {
    fn from(form: LevelForm) -> Self {
        match form {
            LevelForm::Hook => Self::Hook,
            LevelForm::Hub => Self::Hub,
            LevelForm::Lake => Self::Lake,
            LevelForm::Canyon => Self::Canyon,
        }
    }
}

/// What `map.generate` answers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MapGenerated {
    /// The map made, which is now the open map.
    pub path: PathBuf,
    /// The seed it was made from: the one asked for, or the first after it whose level the
    /// playability check finds no trap in.
    pub seed: u64,
    /// The theme its textures are of.
    pub theme: String,
    /// Its rooms; the player starts in the first.
    pub rooms: Vec<RoomMade>,
    /// The place in `rooms` of the room the exit is in.
    pub exit: usize,
    /// Whether a door on the way needs a key, which is then in the level.
    pub locked: bool,
    /// How many floors it is on.
    pub floors: usize,
    /// How many loops its passages make.
    pub loops: usize,
    /// Its locks, in the order they are met.
    pub locks: Vec<LockMade>,
    /// How many places are seen before they are reached: each atrium's balcony.
    pub teasers: usize,
    /// How many secret rooms it has, each behind a wall that opens when shot.
    pub secrets: usize,
    /// The form it takes besides its hook.
    pub form: FormMade,
    /// Its monsters.
    pub monsters: usize,
    /// Its items.
    pub items: usize,
    /// Its world's brushes.
    pub brushes: usize,
    /// Its entities.
    pub entities: usize,
    /// The classnames it holds that the open project's code does not define, each once and
    /// sorted: the game frees each such entity. A project whose code defines no world, such
    /// as a new empty one, has the game's own classes placed, and they are listed here
    /// (L-240).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undefined: Vec<String>,
}

/// `map.generate`.
pub(crate) struct MapGenerate;

impl<C: HasMap + 'static> Command<C> for MapGenerate {
    const ID: &'static str = MAP_GENERATE;
    const SUMMARY: &'static str = "Makes a random playable level and opens it. Its rooms are of \
        several shapes on several floors, joined by passages, stairs and doors, from a start to an \
        exit. It has loops, a balcony dropped from, locks (keys, a button, an arena), a secret \
        room, lights, monsters split by skill, and weapons. It is textured from the game's own \
        levels, and has no trap a player cannot leave. Each level is compiled and checked as \
        map.playability checks a map, with no jump. A seed whose level fails gives way to the \
        seeds after it, as does one whose level shows more faces at once than the game's own \
        levels do. One seed gives one level.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project];
    type Params = GenerateParams;
    type Output = MapGenerated;
    type Error = MapEditError;

    fn run(
        &self,
        context: &mut C,
        GenerateParams { seed, size, path }: GenerateParams,
    ) -> Result<Outcome<MapGenerated, C>, MapEditError> {
        // The clock is read here and nowhere else: the seed it gives is `seed_at`'s.
        let seed = seed.unwrap_or_else(|| {
            seed_at(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default(),
            )
        });
        let path = path.unwrap_or_else(|| {
            PathBuf::from(MAPS_FOLDER).join(format!("{NAME_START}_{}_{seed}.map", size.name()))
        });
        let path = new_map_path(context, &path)?;
        let name = path
            .file_stem()
            .map_or_default(|stem| stem.to_string_lossy().into_owned());
        let folders = context.game_folders();
        let base = folders.base.ok_or(MapEditError::NoGame)?;
        let textures = context
            .map_store()
            .level_names(&base, folders.maps)
            .to_vec();
        let roster = folders.roster;
        // The project's classes, read once.
        let defined: BTreeSet<String> = (context.map_project().entity_classes().into_iter())
            .map(|class| class.name)
            .collect();
        // Every game's code defines the world: a project that does not is one whose classes
        // cannot be read, such as the command line's, and the played game's own are taken to
        // be there. One that does gets only what it defines, which may be none of them.
        let defines_world = defined.contains(WORLD_CLASSNAME);
        let classes = Classes::Named(
            Classes::wanted(roster)
                .filter(|classname| !defines_world || defined.contains(*classname))
                .map(str::to_owned)
                .collect::<BTreeSet<String>>(),
        );
        let budget = FaceBudget::of(folders.maps);
        let (seed, level) = checked_level((seed, folders.maps, budget), |seed| {
            Request {
                seed,
                size: size.into(),
                textures: &textures,
                classes: &classes,
                roster,
                name: &name,
            }
            .generate()
            .map_err(|error| MapEditError::Generate { error })
        })?;
        let opened = write_new_map(context, path, &level.map)?;
        let placed: BTreeSet<String> = level
            .map
            .entities
            .iter()
            .filter_map(|entity| entity.classname())
            .map(|classname| String::from_utf8_lossy(classname).into_owned())
            .collect();
        let undefined = if context.map_project().project_root().is_some() {
            placed
                .into_iter()
                .filter(|classname| !defined.contains(classname))
                .collect()
        } else {
            Vec::new()
        };
        Ok(Outcome::outside_history(MapGenerated {
            path: opened.path,
            seed,
            theme: level.theme.to_owned(),
            rooms: level
                .rooms
                .iter()
                .map(|room| RoomMade {
                    shape: room.shape.into(),
                    stand: room.stand,
                })
                .collect(),
            exit: level.exit,
            locked: level.locked,
            floors: level.report.floors,
            loops: level.report.loops,
            locks: level
                .report
                .locks
                .iter()
                .copied()
                .map(LockMade::from)
                .collect(),
            teasers: level.report.teasers,
            secrets: level.report.secrets,
            form: level.report.form.into(),
            monsters: level.monsters,
            items: level.items,
            brushes: level.brushes,
            entities: opened.entities,
            undefined,
        }))
    }
}

/// How many seeds, from the one asked for, are tried for a level the check finds no trap in.
const SEEDS_TRIED: u64 = 8;

/// The most faces a player of a generated level may see from the 90th centile of its rooms'
/// standing places and its passages' middles (`Bsp::faces_seen`), by the game whose maps are
/// of a format: the 90th
/// centile over each game's levels of the faces seen from their 90th centile leaf, id1's 1228
/// and Hexen II's data1's 827 (`docs/level-study.md`, "90th centile leaf").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FaceBudget(usize);

/// id1's and Hexen II's data1's faces seen from the 90th centile leaf, at their 90th centile.
const ID1_FACES: usize = 1228;
const DATA1_FACES: usize = 827;

/// The centile of the faces seen from a level's places that its [`FaceBudget`] holds, and what
/// a centile is out of.
const CENTILE: usize = 90;
const HUNDREDTHS: usize = 100;

impl FaceBudget {
    /// The budget of the game whose maps are of the format `maps`.
    const fn of(maps: BspFormat) -> Self {
        match maps {
            BspFormat::Quake => Self(ID1_FACES),
            BspFormat::Hexen2 => Self(DATA1_FACES),
        }
    }

    /// Whether `level`, compiled to `compiled`, keeps to the budget: `true` when the faces it
    /// shows cannot be counted, as when its visibility does not build, since the check of its
    /// traps has passed.
    fn kept(self, level: &Level, compiled: &qs_map_bsp::Compiled, maps: BspFormat) -> bool {
        let Some(prt) = (compiled.portal_file.as_ref()).and_then(|prt| str::from_utf8(prt).ok())
        else {
            return true;
        };
        let Ok(visible) = Vis::new(Mode::default())
            .for_game(maps)
            .run(&compiled.bsp, prt)
        else {
            return true;
        };
        let Ok(bsp) = Bsp::read_format(&visible, BspLoader::default(), maps, &[]) else {
            return true;
        };
        let places = (level.rooms.iter().map(|room| room.stand))
            .chain(level.passages.iter().map(|passage| passage.bend));
        let mut seen: Vec<usize> = places
            .filter_map(|place| bsp.point_in_leaf(place.get().map(single)))
            .filter_map(|leaf| bsp.faces_seen(leaf).ok())
            .collect();
        seen.sort_unstable();
        // The 90th centile, as the study measures it.
        let at = seen
            .len()
            .saturating_mul(CENTILE)
            .checked_div(HUNDREDTHS)
            .unwrap_or(0);
        seen.get(at).is_none_or(|&faces| faces <= self.0)
    }
}

/// The first level `make` makes from `seed` or a seed after it, at most [`SEEDS_TRIED`], in which
/// the playability check (L-77) with the generator's moves finds no trap between its first room
/// and its exit, compiled as `qs-map-bsp` compiles it for the game whose maps are of the format
/// `maps` (H2-31.4); and its seed. A level that shows more faces than `budget` gives way to the
/// next seed's, unless no seed tried keeps to it: then the first with no trap is taken, also
/// when a later seed's level cannot be made or checked.
fn checked_level(
    (seed, maps, budget): (u64, BspFormat, FaceBudget),
    mut make: impl FnMut(u64) -> Result<Level, MapEditError>,
) -> Result<(u64, Level), MapEditError> {
    let mut last = Trap::NoExit;
    let mut over_budget = None;
    for tried in 0..SEEDS_TRIED {
        let at = seed.wrapping_add(tried);
        let mut check = || -> Result<(Level, Result<bool, Trap>), MapEditError> {
            let level = make(at)?;
            let compiled = qs_map_bsp::Compiler::default()
                .for_game(maps)
                .compile(&level.map.to_bytes(), None)
                .map_err(|error| MapEditError::LevelCompile { error })?;
            let bsp = Bsp::read_format(&compiled.bsp, BspLoader::default(), maps, &[])
                .map_err(|error| MapEditError::LevelBsp { error })?;
            let ground = Ground::new(&bsp, Moves::Generator, Skill::Normal)
                .map_err(|error| MapEditError::LevelUnchecked { error })?;
            let stand = |room: usize| {
                level
                    .rooms
                    .get(room)
                    .map_or_default(|room| Vec3::from(room.stand.get().map(single)))
            };
            let checked = ground
                .check(stand(0), stand(level.exit))
                .map(|()| budget.kept(&level, &compiled, maps));
            Ok((level, checked))
        };
        match check() {
            Ok((level, Ok(true))) => return Ok((at, level)),
            Ok((level, Ok(false))) => {
                over_budget.get_or_insert((at, level));
            }
            Ok((_, Err(trap))) => last = trap,
            // A later seed that cannot be made or checked does not lose a level already found
            // with no trap.
            Err(error) => return over_budget.ok_or(error),
        }
    }
    over_budget.ok_or(MapEditError::Trapped { seed, trap: last })
}

/// A position of the map, as the game's single precision holds it.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the game holds positions in single precision"
)]
const fn single(value: f64) -> f32 {
    value as f32
}

/// The seed of a level asked for with none at the time `since` the epoch: its seconds mixed
/// with the fraction of its second, so two asked for a moment apart differ, and small enough
/// to read and type.
fn seed_at(since: Duration) -> u64 {
    u64::from(since.subsec_nanos()) ^ since.as_secs()
}

#[cfg(test)]
mod tests;
