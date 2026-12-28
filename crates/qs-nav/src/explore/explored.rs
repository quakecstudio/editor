// SPDX-License-Identifier: GPL-3.0-or-later

//! The places that a player has seen and been to, and the parts of floors where it has not been
//! (NAV-6.1, NAV-6.6).
//!
//! Implements NAV-6.1 and NAV-6.6.

use std::collections::{BTreeMap, BTreeSet};

use qc_progs::Progs;
use qs_sim::{EdictNumber, Motion, World};
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::explore::known_entities::KnownEntities;
use crate::explore::known_entity::Action;
use crate::motion::level::Level;
use crate::motion::travel::RUN_COMMAND_SPEED;
use crate::moving::ground::TOUCH_MARGIN;
use crate::moving::rests::MovingEntities;
use crate::moving::scene::{EXPLORE_CELL_SIZE, Scene};

/// The most sight lines of one look.
const MAX_SIGHT_LINES: usize = 256;
/// How far away a player sees a place, in units.
const SIGHT_DISTANCE: f32 = 2048.0;

/// A cube of the level with sides of [`EXPLORE_CELL_SIZE`]. A player that has been in a cube has
/// explored it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ExploredCell([i32; 3]);

impl ExploredCell {
    /// The cube that `point` is in.
    fn at(point: Vec3) -> Self {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a map's coordinates are far inside i32's range"
        )]
        let cell = |part: f32| (part / EXPLORE_CELL_SIZE).floor() as i32;
        Self(point.get().map(cell))
    }
}

/// Which places of a level a player has seen and been to.
#[derive(Clone, Debug, Default)]
pub(crate) struct ExploredPlaces {
    seen: BTreeSet<PlaceId>,
    /// The places that the player has stood or swum at.
    visited: BTreeSet<PlaceId>,
    /// The cubes that the player has been in.
    visited_cells: BTreeSet<ExploredCell>,
    /// For each place that the player has seen, one point in each part where it has not been.
    unexplored_points: BTreeMap<PlaceId, Vec<Vec3>>,
    /// The same for places in the water that the player has only swum past (NAV-6.6).
    unexplored_water: BTreeMap<PlaceId, Vec<Vec3>>,
    /// The places in the water that the player goes all over after all.
    explored_water: BTreeSet<PlaceId>,
    /// The number of the place at which the next look begins.
    next_place: usize,
}

impl ExploredPlaces {
    /// The places that the player has seen.
    pub(crate) const fn places(&self) -> &BTreeSet<PlaceId> {
        &self.seen
    }

    /// Whether the player has seen `place`.
    pub(crate) fn has_seen(&self, place: PlaceId) -> bool {
        self.seen.contains(&place)
    }

    /// Whether the player has stood or swum at `place`.
    pub(crate) fn has_visited(&self, place: PlaceId) -> bool {
        self.visited.contains(&place)
    }

    /// Whether part of `place` is left where the player has not been.
    pub(crate) fn has_unexplored_points(&self, place: PlaceId) -> bool {
        self.unexplored_points.contains_key(&place)
    }

    /// How many cubes of the level the player has been in.
    pub(crate) fn visited_cell_count(&self) -> usize {
        self.visited_cells.len()
    }

    /// Notes that the player stands or swims at `place`.
    pub(crate) fn note_visited_place(&mut self, place: PlaceId) {
        self.visited.insert(place);
    }

    /// Notes that the player swims past the places `round` it. They count as visited. The player
    /// goes all over them only when nothing else is left (NAV-6.6).
    pub(crate) fn note_water_passed(&mut self, round: impl IntoIterator<Item = PlaceId>) {
        for place in round {
            if self.seen.contains(&place) && !self.explored_water.contains(&place) {
                self.visited.insert(place);
                self.unexplored_water
                    .extend(self.unexplored_points.remove_entry(&place));
            }
        }
    }

    /// Notes that the player has seen `place`. False when it had seen the place before.
    pub(crate) fn note_seen(&mut self, scene: &Scene<'_>, place: PlaceId) -> bool {
        let is_new = self.seen.insert(place);
        if is_new {
            let mut points = scene.points_over(place);
            points.retain(|&point| !self.visited_cells.contains(&ExploredCell::at(point)));
            if !points.is_empty() {
                self.unexplored_points.insert(place, points);
            }
        }
        is_new
    }

    /// Looks at the places that the player has not seen yet, some in each call. True when it sees
    /// one.
    pub(crate) fn look_at_places(
        &mut self,
        level: &Level<'_>,
        entities: &MovingEntities,
        looking: &mut SightLine<'_>,
    ) -> bool {
        let scene = level.scene(entities);
        let count = entities.place_count(&level.map.areas);
        let mut casts = 0..MAX_SIGHT_LINES;
        let mut any = false;
        for _ in 0..count {
            let n = self.next_place;
            self.next_place = n.saturating_add(1);
            if self.next_place >= count {
                self.next_place = 0;
            }
            let Some(place) = PlaceId::numbered(n).filter(|place| !self.seen.contains(place))
            else {
                continue;
            };
            let Some(at) = scene
                .middle_of(place)
                .filter(|&at| (at - looking.origin).length() < SIGHT_DISTANCE)
            else {
                continue;
            };
            if looking.sees(at, None) {
                any |= self.note_seen(&scene, place);
            }
            if casts.next().is_none() {
                break;
            }
        }
        any
    }

    /// Forgets the points where the player would touch an exit that it knows, or slide into one. It
    /// goes to an exit only to leave (NAV-6.6).
    pub(crate) fn exclude_exit_points(&mut self, known_entities: &KnownEntities, motion: &Motion) {
        let across = TOUCH_MARGIN + motion.slide(motion.run_speed(RUN_COMMAND_SPEED));
        let entities = known_entities.by_edict.values();
        for exit in entities.filter(|entity| entity.action == Action::Exit) {
            self.unexplored_points.retain(|_, points| {
                points.retain(|&point| !exit.is_within_reach(point, across));
                !points.is_empty()
            });
        }
    }

    /// Notes that the player has been at `at`, or could not get there.
    pub(crate) fn note_visited(&mut self, at: Vec3) {
        let here = ExploredCell::at(at);
        if self.visited_cells.insert(here) {
            self.unexplored_points.retain(|_, points| {
                points.retain(|&point| ExploredCell::at(point) != here);
                !points.is_empty()
            });
        }
    }

    /// The nearest point to `at` on the place `here`, in a part where the player has not been.
    pub(crate) fn nearest_unexplored_point(&self, here: PlaceId, at: Vec3) -> Option<Vec3> {
        let far = |point: &Vec3| (*point - at).length();
        let points = self.unexplored_points.get(&here)?.iter().copied();
        points.min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Has the player go all over the water that it has only swum past. False when there is none.
    pub(crate) fn explore_water(&mut self) -> bool {
        self.unexplored_water.retain(|_, points| {
            points.retain(|&point| !self.visited_cells.contains(&ExploredCell::at(point)));
            !points.is_empty()
        });
        if self.unexplored_water.is_empty() {
            return false;
        }
        self.explored_water.extend(self.unexplored_water.keys());
        self.unexplored_points.append(&mut self.unexplored_water);
        true
    }
}

/// What a player sees from its eye at `origin`.
pub(crate) struct SightLine<'a> {
    pub(crate) world: World,
    pub(crate) progs: &'a Progs<'a>,
    pub(crate) origin: Vec3,
}

impl SightLine<'_> {
    /// Whether nothing is between the eye and `at`. The entity `edict` itself does not count.
    pub(crate) fn sees(&mut self, at: Vec3, edict: Option<EdictNumber>) -> bool {
        self.world
            .sight_line(self.progs, self.origin, at)
            .is_ok_and(|hit| hit.point.is_none() || (edict.is_some() && hit.edict == edict))
    }
}
