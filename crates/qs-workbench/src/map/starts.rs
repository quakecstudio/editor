// SPDX-License-Identifier: GPL-3.0-or-later

//! The player starts of a coop or deathmatch map (L-88, MAP-39): what would spoil the game
//! before it is played, as `map.issues` lists it for the game `preview.set_game` chose
//! (START-3). Each finding quotes what id1's QuakeC does then (START-1, START-2):
//!
//! - too few `info_player_deathmatch`: `SelectSpawnPoint` takes them in turn, so players share
//!   one;
//! - too few starts in coop: players share one, and with no `info_player_coop` all share the
//!   `info_player_start`;
//! - a start whose player box is in a solid brush: the player is stuck there;
//! - two starts of one group close enough that `spawn_tdeath` reaches across: one telefrags
//!   the other.
//!
//! And any other point entity whose class's box is in a solid brush (START-4), stuck there.

use std::collections::HashMap;

use qc_vm::convert::float_to_int;
use qs_map::{Entity, MapFile};
use qs_map_edit::solid::{ASIDE, ClassBox, PlayerBox, ROOM_SEARCH, STEP_ASIDE, Solids};
use qs_map_edit::{EntityIndex, EntityProblem, QuickFix};
use qs_sim::spawn::c_atof;
use qs_units::{Axis, Bounds, DBounds, DVec3, Vec3};

use crate::entity_classes::placement_of;
use crate::{GameMode, GameOptions};

/// The players a deathmatch map is checked for when deathmatch is not the game chosen: four
/// (START-3.1).
pub(crate) const DEATHMATCH_PLAYERS: usize = 4;

/// How far above its spot `PutClientInServer` puts the player: `spot.origin + '0 0 1'`
/// (START-1.3).
const SPAWN_LIFT: f64 = 1.0;
/// How much bigger than the player's box `spawn_tdeath` makes its trigger: `mins - '1 1 1'`
/// to `maxs + '1 1 1'` (START-2.1).
const TDEATH_GROW: f64 = 1.0;
/// How much bigger than its box `SV_LinkEdict` links an entity that is not an item
/// (START-2.2).
const LINK_GROW: f64 = 1.0;
/// How far below its feet a player's place must have a floor (START-3.5).
const FLOOR_REACH: f64 = 16.0;
/// How far above the floor the feet of Hexen II's player are at a start set down as its class's box
/// is drawn, `(-16 -16 -24) (16 16 24)`, from 24 below the origin (START-3.9).
const HEXEN2_START_LIFT: f64 = 24.0;

/// The `spawnflags` bit of Hexen II's `info_player_coop` for a game that begins at the level, the
/// `DEFAULT` of its `/*QUAKED*/` comment (START-1.5).
const COOP_DEFAULT: i32 = 1;

/// The entities a player spawns at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StartClass {
    /// `info_player_start`, single player's, and coop's after the coop starts.
    Start,
    /// `info_player_start2`, the start with a rune (`serverflags`).
    Start2,
    /// `info_player_coop`.
    Coop,
    /// `info_player_deathmatch`.
    Deathmatch,
    /// `testplayerstart`, a regioned level's.
    Test,
}

impl StartClass {
    /// Every class, in the order `SelectSpawnPoint` names them.
    const ALL: [Self; 5] = [
        Self::Test,
        Self::Coop,
        Self::Deathmatch,
        Self::Start2,
        Self::Start,
    ];

    const fn classname(self) -> &'static str {
        match self {
            Self::Start => "info_player_start",
            Self::Start2 => "info_player_start2",
            Self::Coop => "info_player_coop",
            Self::Deathmatch => "info_player_deathmatch",
            Self::Test => "testplayerstart",
        }
    }

    /// The class `entity` is, when it is a start.
    fn of(entity: &Entity) -> Option<Self> {
        let classname = entity.classname()?;
        Self::ALL
            .into_iter()
            .find(|class| class.classname().as_bytes() == classname)
    }
}

/// A start of the map.
#[derive(Clone, Copy, Debug)]
struct Start<'a> {
    entity: EntityIndex,
    line: u32,
    class: StartClass,
    origin: DVec3,
    /// The way it faces, its yaw.
    angle: f64,
    /// Its `targetname`, in Hexen II the entrance of the level it is at (START-1.5).
    targetname: &'a [u8],
    /// Its `spawnflags`.
    spawnflags: i32,
}

impl Start<'_> {
    /// Whether a player spawning at this start telefrags one standing at `other`: the
    /// spawner's `spawn_tdeath` trigger and the other's box, each as `SV_LinkEdict` links it,
    /// touch (START-2.2).
    fn telefrags(self, other: DVec3) -> bool {
        // Each game's player is as big as the other's, so either box tells how far apart two are.
        let reach = |origin, grow| player_at(PlayerBox::Quake, origin, grow);
        reach(self.origin, TDEATH_GROW + LINK_GROW).touches(reach(other, LINK_GROW))
    }
}

/// The box of `player` put at a start at `origin` (START-1.3, START-1.4), `grow` bigger each way.
///
/// Two such boxes touch or share a volume as `SV_TouchLinks` tests them, when neither is wholly
/// past the other (START-2.2): [`DBounds::touches`].
fn player_at(player: PlayerBox, origin: DVec3, grow: f64) -> DBounds {
    let lifted = origin.with(Axis::Z, origin.z() + SPAWN_LIFT);
    player.bounds().moved(lifted).grown(DVec3::splat(grow))
}

/// The most two starts may be apart across, on x and on y, and up and down, and still
/// telefrag (START-2.2).
fn telefrag_reach() -> [f64; 2] {
    let player = PlayerBox::Quake.bounds();
    let [lx, _, lz] = player.mins().get();
    let [hx, _, hz] = player.maxs().get();
    let grown = TDEATH_GROW + LINK_GROW + LINK_GROW;
    [hx - lx + grown, hz - lz + grown]
}

/// What a check reads of the map: its starts and its solid brushes.
struct Starts<'a> {
    starts: Vec<Start<'a>>,
    solids: Solids,
    /// The box of the game's player.
    player: PlayerBox,
}

impl<'a> Starts<'a> {
    fn of(map: &'a MapFile, player: PlayerBox) -> Self {
        let starts = map
            .entities
            .iter()
            .enumerate()
            .filter_map(|(n, entity)| {
                Some(Start {
                    entity: EntityIndex::new(n),
                    line: entity.line(),
                    class: StartClass::of(entity)?,
                    origin: entity.origin(),
                    angle: entity.angles().map_or(0.0, |[_, yaw, _]| yaw),
                    targetname: entity.value(b"targetname").unwrap_or_default(),
                    spawnflags: float_to_int(c_atof(
                        entity.value(b"spawnflags").unwrap_or_default(),
                    )),
                })
            })
            .collect();
        Self {
            starts,
            solids: Solids::of(map),
            player,
        }
    }

    fn of_class(&self, class: StartClass) -> impl Iterator<Item = &Start<'a>> {
        self.starts.iter().filter(move |start| start.class == class)
    }

    /// The entrances of the level, each the `targetname` of its starts, that players of a coop game
    /// may arrive by: in Hexen II the one a game begins at, which has no name, then each that a start
    /// names (START-3.8); in Quake that one alone.
    fn entrances(&self) -> Vec<&'a [u8]> {
        let mut entrances: Vec<&[u8]> = vec![b""];
        match self.player {
            PlayerBox::Quake => {}
            PlayerBox::Hexen2 => {
                for class in [StartClass::Coop, StartClass::Start] {
                    for start in self.of_class(class) {
                        if !entrances.contains(&start.targetname) {
                            entrances.push(start.targetname);
                        }
                    }
                }
            }
        }
        entrances
    }

    /// The starts that players of a coop game who arrive by `entrance` take in turn: the
    /// `info_player_coop`, in Hexen II those at that entrance (START-1.5), then the first
    /// `info_player_start` (START-1.1).
    fn coop_group(&self, entrance: &[u8]) -> Vec<Start<'a>> {
        let is_at = |start: &&Start<'_>| match self.player {
            PlayerBox::Quake => true,
            PlayerBox::Hexen2 => {
                start.targetname == entrance
                    || (entrance.is_empty() && start.spawnflags & COOP_DEFAULT != 0)
            }
        };
        self.of_class(StartClass::Coop)
            .filter(is_at)
            .chain(self.of_class(StartClass::Start).take(1))
            .copied()
            .collect()
    }

    /// The groups of starts that players of one game take in turn (START-3.4, START-3.8): the
    /// `info_player_deathmatch` (START-1.2), then the coop starts of each entrance.
    fn groups(&self) -> Vec<Vec<Start<'a>>> {
        let deathmatch = self.of_class(StartClass::Deathmatch).copied().collect();
        let coop = self.entrances().into_iter();
        core::iter::once(deathmatch)
            .chain(coop.map(|entrance| self.coop_group(entrance)))
            .collect()
    }

    /// The starts `start` takes turns with: those of each group it is in, none for a start in no
    /// group.
    fn group_of(&self, start: Start<'_>) -> Vec<Start<'a>> {
        let mut groups = self.groups();
        let has = |group: &[Start<'_>], entity| group.iter().any(|other| other.entity == entity);
        groups.retain(|group| has(group, start.entity));
        let mut starts = self.starts.clone();
        starts.retain(|other| groups.iter().any(|group| has(group, other.entity)));
        starts
    }

    /// Whether a player at `origin` would be in a solid brush (START-3.3).
    fn in_solid(&self, origin: DVec3) -> bool {
        let area = player_at(self.player, origin, 0.0);
        self.solids.hold(area)
    }

    /// Whether a player at `origin` stands: a solid brush is within [`FLOOR_REACH`] below its
    /// feet (START-3.5), and in Hexen II [`HEXEN2_START_LIFT`] further (START-3.9).
    fn stands(&self, origin: DVec3) -> bool {
        let area = player_at(self.player, origin, 0.0);
        let feet = area.mins().z();
        let reach = match self.player {
            PlayerBox::Quake => FLOOR_REACH,
            PlayerBox::Hexen2 => FLOOR_REACH + HEXEN2_START_LIFT,
        };
        let below = DBounds::new(
            area.mins().with(Axis::Z, feet - reach),
            area.maxs().with(Axis::Z, feet),
        );
        self.solids.hold(below)
    }

    /// Whether `origin` is a place for `start`: a player there is out of solid, stands, and
    /// telefrags none of `others` but itself, nor is telefragged by them.
    fn fits(&self, origin: DVec3, start: Start<'_>, others: &[Start<'_>]) -> bool {
        let placed = Start { origin, ..start };
        !self.in_solid(origin)
            && self.stands(origin)
            && !others.iter().any(|other| {
                other.entity != start.entity
                    && (placed.telefrags(other.origin) || other.telefrags(origin))
            })
    }

    /// The nearest height above, then below, `start` within [`ROOM_SEARCH`] units that fits it
    /// among `others` (START-3.3).
    fn room_for(&self, start: Start<'_>, others: &[Start<'_>]) -> Option<DVec3> {
        let [x, y, z] = start.origin.get();
        let heights = (1..=ROOM_SEARCH)
            .map(|n| z + f64::from(n))
            .chain((1..=ROOM_SEARCH).map(|n| z - f64::from(n)));
        heights
            .map(|at| DVec3::new(x, y, at))
            .find(|&origin| self.fits(origin, start, others))
    }

    /// The first of the eight places [`STEP_ASIDE`] from `start` that fits it among `others`
    /// (START-3.6, START-3.4).
    fn aside(&self, start: Start<'_>, others: &[Start<'_>]) -> Option<DVec3> {
        let [x, y, z] = start.origin.get();
        ASIDE
            .iter()
            .map(|[dx, dy]| DVec3::new(x + dx * STEP_ASIDE, y + dy * STEP_ASIDE, z))
            .find(|&at| self.fits(at, start, others))
    }

    /// Each start whose player is in a solid brush; the fix moves it to the nearest height
    /// with room (START-3.3).
    fn starts_in_solid(&self) -> Vec<EntityProblem> {
        self.starts
            .iter()
            .filter(|start| self.in_solid(start.origin))
            .map(|start| EntityProblem {
                entity: Some(start.entity),
                line: start.line,
                message: format!(
                    "this {} is in solid: PutClientInServer puts the player at it \
                     (`spot.origin + '0 0 1'`) with the box {}, and a player there is stuck",
                    start.class.classname(),
                    self.player
                ),
                fix: self
                    .room_for(*start, &self.group_of(*start))
                    .map(|origin| QuickFix::MoveTo {
                        entity: start.entity,
                        origin,
                    }),
                point: None,
            })
            .collect()
    }

    /// Each start of a group close enough to an earlier one to telefrag; the fix moves it
    /// aside where it telefrags none (START-3.4).
    fn telefrags(&self) -> Vec<EntityProblem> {
        let [across, up] = telefrag_reach();
        let mut problems: Vec<EntityProblem> = Vec::new();
        for starts in self.groups() {
            for (n, start) in starts.iter().enumerate() {
                let Some(earlier) = starts
                    .iter()
                    .take(n)
                    .find(|other| start.telefrags(other.origin))
                else {
                    continue;
                };
                // A start of two entrances is an issue once.
                if problems
                    .iter()
                    .any(|told| told.entity == Some(start.entity))
                {
                    continue;
                }
                problems.push(EntityProblem {
                    entity: Some(start.entity),
                    line: start.line,
                    message: format!(
                        "this {} is close enough to entity {}'s {} to telefrag: a player \
                         spawning at one (`spawn_tdeath (self.origin, self)`) kills whoever \
                         stands on the other; keep starts more than {across} units apart \
                         across or more than {up} up and down",
                        start.class.classname(),
                        earlier.entity.get(),
                        earlier.class.classname()
                    ),
                    fix: self.aside(*start, &self.group_of(*start)).map(|origin| {
                        QuickFix::MoveTo {
                            entity: start.entity,
                            origin,
                        }
                    }),
                    point: None,
                });
            }
        }
        problems
    }
}

/// The boxes of the project's classes, by classname (START-4.1).
#[derive(Clone, Debug, Default)]
pub(crate) struct ClassBoxes(HashMap<String, ClassBox>);

impl ClassBoxes {
    /// The boxes of `classes`, in a game whose player's box is `player`.
    pub(crate) fn of<'a>(
        classes: impl IntoIterator<Item = &'a qc_entities::EntityClass>,
        player: PlayerBox,
    ) -> Self {
        Self(
            classes
                .into_iter()
                .filter_map(|class| {
                    let size = class
                        .size
                        .map(|[min, max]| Bounds::new(Vec3::from(min), Vec3::from(max)));
                    let shift = class.shift.map(Vec3::from);
                    let area = ClassBox::new(size, shift, placement_of(class, player))?;
                    Some((class.name.clone(), area))
                })
                .collect(),
        )
    }

    /// Each point entity of `map` but a start (START-3.3) whose class's box is in a solid brush
    /// (START-4.1); the fix moves it to the nearest place out of solid (START-4.6).
    pub(crate) fn problems(&self, map: &MapFile) -> Vec<EntityProblem> {
        let solids = Solids::of(map);
        let mut problems = Vec::new();
        for (n, entity) in map.entities.iter().enumerate() {
            if entity.has_brushes() || StartClass::of(entity).is_some() {
                continue;
            }
            let Some(classname) = entity.classname() else {
                continue;
            };
            let classname = String::from_utf8_lossy(classname);
            let Some(&area) = self.0.get(classname.as_ref()) else {
                continue;
            };
            let Some(found) = solids.in_solid(&classname, area, entity.origin()) else {
                continue;
            };
            let index = EntityIndex::new(n);
            problems.push(EntityProblem {
                entity: Some(index),
                line: entity.line(),
                message: found.message,
                fix: found.free.map(|origin| QuickFix::MoveTo {
                    entity: index,
                    origin,
                }),
                point: None,
            });
        }
        problems
    }
}

impl GameOptions {
    /// What would spoil the open map for this game (START-3), whose player's box is `player`: too
    /// few deathmatch or coop starts for the players and bots, a start in solid, and two starts
    /// close enough to telefrag; each with a quick fix where one puts it right.
    #[must_use]
    pub(crate) fn start_problems(self, map: &MapFile, player: PlayerBox) -> Vec<EntityProblem> {
        let found = Starts::of(map, player);
        let mut problems: Vec<EntityProblem> = self.deathmatch_count(&found).into_iter().collect();
        problems.extend(self.coop_counts(&found));
        problems.extend(found.starts_in_solid());
        problems.extend(found.telefrags());
        problems
    }

    /// The players and bots this game has.
    fn clients(self) -> usize {
        usize::from(self.players).saturating_add(usize::from(self.bots))
    }

    /// Too few `info_player_deathmatch` on a deathmatch map, or one played as deathmatch, for
    /// the players and bots of a deathmatch chosen, else [`DEATHMATCH_PLAYERS`] (START-3.1).
    fn deathmatch_count(self, found: &Starts<'_>) -> Option<EntityProblem> {
        let starts: Vec<&Start<'_>> = found.of_class(StartClass::Deathmatch).collect();
        let chosen = self.mode == GameMode::Deathmatch;
        if starts.is_empty() && !chosen {
            return None;
        }
        let players = if chosen {
            self.clients()
        } else {
            DEATHMATCH_PLAYERS
        };
        if starts.len() >= players {
            return None;
        }
        let missing = players.saturating_sub(starts.len());
        let message = match (found.player, starts.len()) {
            (PlayerBox::Hexen2, 0) => "no info_player_deathmatch: in deathmatch Hexen II's \
             SelectSpawnPoint looks for one until it finds it (`spot = find(spot, classname, \
             \"info_player_deathmatch\");` in a `loop`), so the engine stops the game with a \
             runaway loop error as the first player spawns"
                .to_owned(),
            (PlayerBox::Hexen2, count) => format!(
                "{count} info_player_deathmatch for {players} players and bots: Hexen II's \
                 SelectSpawnPoint takes the next with no player within 64 units, and the last \
                 one taken when each has one (`if (spot == lastspawn) return lastspawn;`), so \
                 players share a start and one spawning telefrags whoever stands on it \
                 (`spawn_tdeath`); add {missing} more"
            ),
            (PlayerBox::Quake, 0) => {
                "no info_player_deathmatch: in deathmatch id1's SelectSpawnPoint finds none \
             (`lastspawn = find(lastspawn, classname, \"info_player_deathmatch\")`) and puts \
             every player at the info_player_start (`spot = find (world, classname, \
             \"info_player_start\")`), so each one spawning telefrags the one there \
             (`spawn_tdeath`)"
                    .to_owned()
            }
            (PlayerBox::Quake, count) => format!(
                "{count} info_player_deathmatch for {players} players and bots: id1's \
                 SelectSpawnPoint takes them in turn (`lastspawn = find(lastspawn, classname, \
                 \"info_player_deathmatch\")`), so players share a start and one spawning \
                 telefrags whoever stands on it (`spawn_tdeath`); add {missing} more"
            ),
        };
        Some(EntityProblem {
            entity: starts.first().map(|start| start.entity),
            line: starts.first().map_or(0, |start| start.line),
            message,
            fix: None,
            point: None,
        })
    }

    /// Too few coop starts for the players and bots, at each entrance of the level, when coop is the
    /// game chosen for more than one (START-3.6, START-3.8).
    fn coop_counts(self, found: &Starts<'_>) -> Vec<EntityProblem> {
        if self.mode != GameMode::Coop || self.clients() < 2 {
            return Vec::new();
        }
        found
            .entrances()
            .into_iter()
            .filter_map(|entrance| self.coop_count(found, entrance))
            .collect()
    }

    /// Too few coop starts at `entrance`, the first `info_player_start` among them (START-1.1).
    /// The fix places an `info_player_coop` beside one of them (START-3.6).
    fn coop_count(self, found: &Starts<'_>, entrance: &[u8]) -> Option<EntityProblem> {
        let players = self.clients();
        let starts = found.coop_group(entrance);
        if starts.len() >= players {
            return None;
        }
        let name = String::from_utf8_lossy(entrance);
        let at = if entrance.is_empty() {
            String::new()
        } else {
            format!(" at the entrance \"{name}\"")
        };
        let first = found
            .of_class(StartClass::Start)
            .find(|start| entrance.is_empty() || start.targetname == entrance);
        let beside = first.into_iter().chain(&starts);
        let fix = beside.into_iter().find_map(|start| {
            // A new entity, which is none of the map's.
            let coop = Start {
                entity: EntityIndex::new(usize::MAX),
                class: StartClass::Coop,
                ..*start
            };
            Some(QuickFix::AddCoopStart {
                origin: found.aside(coop, &starts)?,
                angle: start.angle,
                entrance: (!entrance.is_empty()).then(|| name.to_string()),
            })
        });
        let missing = players.saturating_sub(starts.len());
        let count = starts.len();
        let is_coop = |start: &&Start<'_>| start.class == StartClass::Coop;
        let coop_starts = starts.iter().filter(is_coop).count();
        let message = match (found.player, coop_starts) {
            (PlayerBox::Hexen2, 0) => format!(
                "no info_player_coop{at}: in coop Hexen II's SelectSpawnPoint \
             resorts to the info_player_start (`lastspawn = find (lastspawn, classname, \
             \"info_player_start\");`), so every player spawns on it and telefrags the one there \
             (`spawn_tdeath`)"
            ),
            (PlayerBox::Hexen2, _) => format!(
                "{count} coop starts{at} for {players} players and bots: Hexen II's SelectSpawnPoint \
                 takes the next info_player_coop with no player within 64 units, and resorts to \
                 the info_player_start when there is none (`lastspawn = find (lastspawn, \
                 classname, \"info_player_start\");`), so players share it and one spawning \
                 telefrags whoever stands on it (`spawn_tdeath`); add {missing} more"
            ),
            (PlayerBox::Quake, 0) => {
                "no info_player_coop: in coop id1's SelectSpawnPoint falls back to the \
             info_player_start (`if (lastspawn == world) lastspawn = find (lastspawn, classname, \
             \"info_player_start\");`), so every player spawns on it and telefrags the one there \
             (`spawn_tdeath`)"
                    .to_owned()
            }
            (PlayerBox::Quake, _) => format!(
                "{count} coop starts for {players} players and bots: id1's SelectSpawnPoint takes the \
                 info_player_coop and the first info_player_start in turn (`lastspawn = \
                 find(lastspawn, classname, \"info_player_coop\");`), so players share a start \
                 and one spawning telefrags whoever stands on it (`spawn_tdeath`); add {missing} \
                 more"
            ),
        };
        let about = first.or_else(|| starts.first());
        Some(EntityProblem {
            entity: about.map(|start| start.entity),
            line: about.map_or(0, |start| start.line),
            message,
            fix,
            point: None,
        })
    }
}

#[cfg(test)]
mod tests;
