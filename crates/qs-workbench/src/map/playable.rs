// SPDX-License-Identifier: GPL-3.0-or-later

//! `map.playability` (L-77, MAP-36): whether the open map can be finished, found out by a bot that plays
//! it (BOT-12) with the project's own QuakeC, compiled in memory, in the BSP `map.compile` compiles it
//! to, or the BSP it was opened from. It answers whether the player left the level, each key, weapon,
//! item and secret that a player cannot come to, and each trap, the entities named by their places in
//! the open map. The findings join `map.issues` until the map changes.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use qs_bots::{Coverage, Ending, GameStop, Playthrough};
use qs_bsp::BspFormat;
use qs_commands::{Command, NoParams, Outcome, Precondition, RegisterError, Registry};
use qs_map::{Entity, MapFile};
use qs_map_edit::{EntityIndex, EntityProblem, MapGame as _, MapSource};
use qs_sim::{EdictNumber, MapPlace, Skill};
use qs_units::{DVec3, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::GameMode;
use crate::map::compile::COMPILE_DIALECT;
use crate::map::spawn::MapSpawn;
use crate::preview::HasPreview;
use crate::{Workbench, WorkbenchError};

/// The id of `map.playability`.
pub const MAP_PLAYABILITY: &str = "map.playability";
/// The id of `map.playability_found`.
pub const MAP_PLAYABILITY_FOUND: &str = "map.playability_found";

/// How long the player plays at most, in seconds of the game.
const MOST_PLAYED: f64 = 1800.0;

/// The class of an exit.
const EXIT: &str = "trigger_changelevel";

/// The issue of a place that a player cannot leave.
const TRAP: &str = "a player dies here, or finds no way out of the level";

/// The issue of a map whose exit is not reached.
const NO_EXIT: &str = "no exit (trigger_changelevel) is reached from the player start: the \
    map cannot be finished";

/// What became of the player that looked for an exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExitReach {
    /// It left the level.
    Reached,
    /// It found no way out.
    NotReached,
    /// It was still looking when its time was over.
    OutOfTime,
    /// The map has no exit at that skill.
    NoExit,
}

/// How much of a level the check has settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SeenLevel {
    /// Each key, weapon, item and secret, and each place that may be a trap.
    All,
    /// A part, so what cannot be come to is not told, and there may be more traps.
    Part,
}

/// What a player looks for in a level, besides its exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Sought {
    /// A key (`item_key1`, `item_key2`), or a Hexen II `puzzle_piece`.
    Key,
    /// A weapon (`weapon_*`).
    Weapon,
    /// Any other item (`item_*`).
    Item,
    /// A secret (`trigger_secret`).
    Secret,
}

impl Sought {
    /// What an entity of `classname` is to a player that looks for things; `None` for any other.
    fn of(classname: &str) -> Option<Self> {
        match classname {
            "item_key1" | "item_key2" | "puzzle_piece" => Some(Self::Key),
            "trigger_secret" => Some(Self::Secret),
            _ if classname.starts_with("weapon_") => Some(Self::Weapon),
            _ if classname.starts_with("item_") => Some(Self::Item),
            _ => None,
        }
    }
}

/// A key, weapon, item or secret that a player cannot come to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Unreached {
    /// The entity.
    pub entity: EntityIndex,
    /// What it is.
    pub kind: Sought,
    /// Its classname.
    pub classname: String,
}

impl Unreached {
    /// What is wrong, in words.
    fn message(&self) -> String {
        let what = match self.kind {
            Sought::Key => "this key",
            Sought::Weapon => "this weapon",
            Sought::Item => "this item",
            Sought::Secret => "this secret",
        };
        let classname = &self.classname;
        format!("{what} ({classname}) is never reached from the player start")
    }
}

/// A place where the game stops with an error, as at a teleporter that leads nowhere.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Stop {
    /// Where the player stood.
    pub at: Vec3,
    /// What the game said.
    pub message: String,
}

/// Whether a map can be finished: what a player that played it came to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Playability {
    /// Whether the player left the level.
    pub exit: ExitReach,
    /// The map's exits, its `trigger_changelevel` entities.
    pub exits: Vec<EntityIndex>,
    /// How much of the level the check has settled.
    pub seen: SeenLevel,
    /// Each key, weapon, item and secret that a player cannot come to, once all is settled.
    pub unreached: Vec<Unreached>,
    /// Each point that a player comes to and dies at, or finds no way out of the level from.
    pub traps: Vec<Vec3>,
    /// Each place that the check came upon where the game stops with an error. It does not look for them.
    pub stops: Vec<Stop>,
    /// How long the player played, in seconds of the game.
    pub seconds: f64,
}

/// What `map.playability` last found, for `map.issues` and `map.playability_found`, while the
/// map is the same.
#[derive(Clone, Debug, Default)]
pub(crate) struct PlayFound {
    /// The map's text when they were found.
    map: Vec<u8>,
    problems: Vec<EntityProblem>,
    found: Option<Playability>,
}

impl PlayFound {
    /// What `found` makes of `map`, whose text is `text`, as issues of it (`map.issues`): an
    /// exit not reached, each key, weapon, item and secret never reached, and each trap and each place
    /// where the game stops, at its point.
    fn of(found: &Playability, map: &MapFile, text: Vec<u8>) -> Self {
        let line = |entity: EntityIndex| map.entities.get(entity.get()).map_or(0, Entity::line);
        let mut problems = Vec::new();
        if found.exit == ExitReach::NotReached {
            let entity = found.exits.first().copied();
            problems.push(EntityProblem {
                entity,
                line: entity.map_or(0, line),
                message: NO_EXIT.to_owned(),
                fix: None,
                point: None,
            });
        }
        for unreached in &found.unreached {
            problems.push(EntityProblem {
                entity: Some(unreached.entity),
                line: line(unreached.entity),
                message: unreached.message(),
                fix: None,
                point: None,
            });
        }
        let traps = found.traps.iter().map(|&at| (at, TRAP.to_owned()));
        let stops = found.stops.iter();
        let stops = stops.map(|stop| (stop.at, format!("the game stops here: {}", stop.message)));
        for (at, message) in traps.chain(stops) {
            problems.push(EntityProblem {
                entity: None,
                line: 0,
                message,
                fix: None,
                point: Some(DVec3::from(at)),
            });
        }
        Self {
            map: text,
            problems,
            found: Some(found.clone()),
        }
    }

    /// What was found, while the map's text is still `map`.
    fn found(&self, map: &[u8]) -> Option<Playability> {
        self.found.clone().filter(|_| self.map == map)
    }

    /// The problems, while the map's text is still `map`.
    pub(crate) fn problems(&self, map: &[u8]) -> Vec<EntityProblem> {
        if self.map == map {
            self.problems.clone()
        } else {
            Vec::new()
        }
    }
}

/// The parameters of `map.playability`.
#[derive(Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayabilityParams {
    /// The skill the map is played at. It decides which entities the map keeps.
    #[serde(default)]
    pub skill: Skill,
    /// When the answer is given: at once, the default, or later, the map played on its own
    /// thread and its answer taken with `map.playability_found`.
    #[serde(default)]
    pub answer: Answer,
}

/// When `map.playability` gives its answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// The map is played, and the answer is given.
    #[default]
    Now,
    /// The map is compiled and played on its own thread, and nothing is answered:
    /// `map.playability_found` gives the answer once it is done, so that a window stays live
    /// while a large map is played.
    Later,
}

/// A map to play, all of it its own, to run on any thread.
struct PlaySearch {
    spawn: MapSpawn,
    skill: Skill,
    /// The classname of each entity of the map's lump, in its order.
    classes: Vec<String>,
}

impl PlaySearch {
    /// What the player came to while `is_wanted`, each entity named by its place in the open map.
    fn answer(&self, is_wanted: &dyn Fn() -> bool) -> Result<Playability, WorkbenchError> {
        let bsp = self.spawn.bsp()?;
        let goes_on = |seconds| seconds < MOST_PLAYED && is_wanted();
        self.spawn
            .world(self.skill, GameMode::Single, |progs, world| {
                // The entities that the game keeps at that skill, by the edicts that they took.
                let kept: Vec<(EntityIndex, &str, EdictNumber)> = self
                    .spawn
                    .places()
                    .iter()
                    .zip(&self.classes)
                    .enumerate()
                    .filter_map(|(n, (&entity, class))| {
                        let edict = EdictNumber::new(world.map_edict(MapPlace::new(n))?);
                        Some((EntityIndex::new(entity), class.as_str(), edict))
                    })
                    .collect();
                let sought: Vec<EdictNumber> = kept
                    .iter()
                    .filter(|(_, class, _)| Sought::of(class).is_some())
                    .map(|&(.., edict)| edict)
                    .collect();
                let played = Playthrough::of(&world, progs, &bsp, &sought, &goes_on)
                    .map_err(|error| WorkbenchError::Playability { error })?;
                let exits: Vec<EntityIndex> = kept
                    .iter()
                    .filter(|(_, class, ..)| *class == EXIT)
                    .map(|&(entity, ..)| entity)
                    .collect();
                let missed = kept
                    .iter()
                    .filter(|(.., edict)| played.missed.contains(edict));
                let unreached = missed
                    .filter_map(|&(entity, class, _)| {
                        Some(Unreached {
                            entity,
                            kind: Sought::of(class)?,
                            classname: class.to_owned(),
                        })
                    })
                    .collect();
                let (exit, traps) = match played.ending {
                    // With no way out there is no place that the player should have got out of.
                    _ if exits.is_empty() => (ExitReach::NoExit, Vec::new()),
                    Ending::Left => (ExitReach::Reached, played.traps),
                    Ending::NoWayOut => (ExitReach::NotReached, played.traps),
                    Ending::OutOfTime => (ExitReach::OutOfTime, played.traps),
                };
                Ok(Playability {
                    exit,
                    exits,
                    seen: match played.coverage {
                        Coverage::All => SeenLevel::All,
                        Coverage::Part => SeenLevel::Part,
                    },
                    unreached,
                    traps,
                    stops: played
                        .stops
                        .into_iter()
                        .map(|GameStop { at, message }| Stop { at, message })
                        .collect(),
                    seconds: played.seconds,
                })
            })
    }
}

/// A map being played on its own thread, for the map whose text is `map`.
#[derive(Debug)]
pub(crate) struct PlayRun {
    map: Vec<u8>,
    done: Receiver<Result<Playability, WorkbenchError>>,
    /// Held as long as the answer is wanted: the thread ends once it is dropped.
    _wanted: Arc<()>,
}

/// The whole open map as `compile_map` last compiled it: its text and its BSP, which
/// `map.playability` reads again while the map is the same rather than compile it twice.
#[derive(Clone, Debug, Default)]
pub(crate) struct LastCompile {
    map: Vec<u8>,
    /// The format it was compiled in, the played game's then (H2-31.4).
    maps: BspFormat,
    bsp: Vec<u8>,
}

impl LastCompile {
    /// What `compile_map` compiled of the map whose text is `map`, in the format `maps`.
    pub(crate) fn new((map, maps): (Vec<u8>, BspFormat), bsp: Vec<u8>) -> Self {
        Self { map, maps, bsp }
    }
}

impl<L: crate::Loader> Workbench<L> {
    /// What playing the open map needs: the project built, and the map's `.map` compiled as `map.compile` compiles it,
    /// with its WADs found in the game at `game`, or the compile kept while the map is the same;
    /// or the BSP it was opened from. Its text too.
    fn play_search(
        &mut self,
        game: Option<&Path>,
        params: &PlayabilityParams,
    ) -> Result<(PlaySearch, Vec<u8>), WorkbenchError> {
        let spawn = self.map_spawn()?;
        let played = self.played_game().maps();
        let document = self.map().ok_or(WorkbenchError::NoMap)?;
        let text = document.file().to_bytes();
        let (bsp, places) = match document.source() {
            MapSource::Bsp(bytes) => (bytes.clone(), (0..document.file().entities.len()).collect()),
            MapSource::Map => {
                let file = document.file();
                // The entities of the lump are those a compile writes of the map exported,
                // its instances (`misc_external_map`) made what they name, as `compile_map`
                // makes them: an instance of a `func_detail` joins the world, as one does.
                let exported = file.exported_places();
                let folders = document.external_folders(self.root());
                let mut load = |name: &str| {
                    folders
                        .iter()
                        .find_map(|dir| std::fs::read(dir.join(name)).ok())
                };
                let made = file
                    .without_omitted_layers()
                    .with_external_maps(&mut load)
                    .map_err(|error| WorkbenchError::MapCompile {
                        error: qs_map_bsp::CompileError::ExternalMap(error),
                    })?;
                let lump = qs_map_bsp::Compiler::default()
                    .with_dialect(COMPILE_DIALECT)
                    .lump_places(&made);
                let places: Vec<usize> = lump
                    .iter()
                    .filter_map(|&n| exported.get(n).copied())
                    .collect();
                let bsp = match &self.map_work.last_compile {
                    Some(last) if last.map == text && last.maps == played => last.bsp.clone(),
                    Some(_) | None => self.compile_map(game, None)?.0.bsp,
                };
                (bsp, places)
            }
        };
        let entities = &self.map().ok_or(WorkbenchError::NoMap)?.file().entities;
        let class = |&place: &usize| {
            let entity = entities.get(place);
            let class = entity.and_then(Entity::classname);
            class.map_or_default(|class| String::from_utf8_lossy(class).into_owned())
        };
        let search = PlaySearch {
            classes: places.iter().map(class).collect(),
            spawn: spawn.compiled_to(bsp, places)?,
            skill: params.skill,
        };
        Ok((search, text))
    }

    /// Keeps `found`, the answer for the map whose text was `text`, for `map.issues` and
    /// `map.playability_found`, while the map is still that.
    fn keep_playability(&mut self, found: &Playability, text: Vec<u8>) {
        if let Some(document) = self.map()
            && document.file().to_bytes() == text
        {
            self.map_work.playable = PlayFound::of(found, document.file(), text);
        }
    }

    /// Whether the open map can be finished (L-77): answered at once, or with
    /// [`Answer::Later`] the search started on its own thread and `None` answered.
    fn map_playability(
        &mut self,
        game: Option<&Path>,
        params: &PlayabilityParams,
    ) -> Result<Option<Playability>, WorkbenchError> {
        let (search, text) = self.play_search(game, params)?;
        match params.answer {
            Answer::Now => {
                let found = search.answer(&|| true)?;
                self.keep_playability(&found, text);
                Ok(Some(found))
            }
            Answer::Later => {
                let (send, done) = mpsc::channel();
                let wanted = Arc::new(());
                let waits = Arc::downgrade(&wanted);
                std::thread::spawn(move || {
                    // A run the workbench dropped, for a later one, is waited on by no one and ends.
                    drop(send.send(search.answer(&|| waits.strong_count() > 0)));
                });
                self.map_work.play_run = Some(PlayRun {
                    map: text,
                    done,
                    _wanted: wanted,
                });
                Ok(None)
            }
        }
    }

    /// The answer of the search started last, once it is done and the map is still the one it
    /// searched, kept as [`Answer::Now`] keeps one; else what was kept, while the map is the
    /// same; else `None`.
    ///
    /// # Errors
    ///
    /// What the search failed with.
    fn playability_found(&mut self) -> Result<Option<Playability>, WorkbenchError> {
        if let Some(run) = self.map_work.play_run.take() {
            match run.done.try_recv() {
                Ok(answer) => {
                    let found = answer?;
                    self.keep_playability(&found, run.map);
                }
                Err(TryRecvError::Empty) => {
                    self.map_work.play_run = Some(run);
                    return Ok(None);
                }
                Err(TryRecvError::Disconnected) => {}
            }
        }
        let text = self.map().map(|document| document.file().to_bytes());
        Ok(text.and_then(|text| self.map_work.playable.found(&text)))
    }
}

/// `map.playability`.
struct MapPlayability;

impl<C: HasPreview + 'static> Command<C> for MapPlayability {
    const ID: &'static str = MAP_PLAYABILITY;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Checks quickly that the open map can be finished: a player plays \
        it from the player start to its exit, with the project's own QuakeC compiled in memory, so \
        it needs the keys, buttons and triggers that your code asks for. Lava, slime and other harm \
        in the level can kill the player, and monsters cannot. \
        Answers whether it reached an exit, or was still looking after 30 minutes of the game. It \
        also answers each trap, a place that a player gets into and dies in or does not get out of, and \
        each key, weapon, item and secret that a player cannot come to, and names a place where \
        the game stops with an error when it comes upon one. Its findings join \
        map.issues until the map changes. With answer \"later\" it answers null at once and plays \
        on its own thread; map.playability_found gives the answer.";
    const PRECONDITIONS: &'static [Precondition] = &[Precondition::Project, Precondition::Map];
    type Params = PlayabilityParams;
    type Output = Option<Playability>;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        params: PlayabilityParams,
    ) -> Result<Outcome<Option<Playability>, C>, WorkbenchError> {
        let (workbench, preview) = context.workbench_and_preview();
        let game = preview.game_base_path(workbench.played_game());
        let found = workbench.map_playability(game.as_deref(), &params)?;
        Ok(Outcome::outside_history(found))
    }
}

/// `map.playability_found`.
struct MapPlayabilityFound;

impl<C: HasPreview + 'static> Command<C> for MapPlayabilityFound {
    const ID: &'static str = MAP_PLAYABILITY_FOUND;
    const ACCESS: qs_commands::Access = qs_commands::Access::Read;
    const SUMMARY: &'static str = "Answers what map.playability found of the open map as it is \
        now. That is the answer of a check started with answer \"later\" once it is done, or the \
        last answer while the map has not changed since. It is null while the map is played, and when \
        there is none.";
    type Params = NoParams;
    type Output = Option<Playability>;
    type Error = WorkbenchError;

    fn run(
        &self,
        context: &mut C,
        _: NoParams,
    ) -> Result<Outcome<Option<Playability>, C>, WorkbenchError> {
        let (workbench, _) = context.workbench_and_preview();
        Ok(Outcome::outside_history(workbench.playability_found()?))
    }
}

/// Registers `map.playability` and `map.playability_found`.
///
/// # Errors
///
/// [`RegisterError`] when one is already registered.
pub(crate) fn register_map_playable<C: HasPreview + 'static>(
    registry: &mut Registry<C>,
) -> Result<(), RegisterError> {
    registry.register(MapPlayability)?;
    registry.register(MapPlayabilityFound)
}

#[cfg(test)]
mod tests;
