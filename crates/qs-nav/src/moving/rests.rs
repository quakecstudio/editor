// SPDX-License-Identifier: GPL-3.0-or-later

//! The entities that move, at the rests where a player has seen them (NAV-5): lifts, trains,
//! bridges and floors that a trigger raises.
//!
//! Each is a brush model that the game moves about. The floors of an entity at a rest are places,
//! as the world's floors are. Moves lead on to them, off them and, by riding, from one rest to
//! another. What sets an entity moving is not known here: a player finds that out by standing on
//! the entity.
//!
//! Implements NAV-5.

use std::cell::LazyCell;
use std::collections::BTreeSet;

use qc_progs::Progs;
use qs_sim::{EdictNumber, QcValue, World};
use qs_units::{Axis, Bounds, DBounds, DVec3, Vec3};

use crate::areas::floor::Floor;
use crate::areas::{Areas, BrushModel, Location, PlaceId};
use crate::moving::edicts::Edicts;
use crate::moving::ground::{Ground, TOUCH_MARGIN};
use crate::moving::vitals::Vitals;

/// Moves on to an entity start at most this far from it, across: the length of a running jump.
pub(crate) const LANDING_DISTANCE: f64 = 300.0;
/// The value of an edict's `solid` that makes it a brush model.
pub(crate) const SOLID_BSP: f32 = 4.0;
/// An entity is at a rest when its origin is nearer than this to the rest, in units.
pub(crate) const REST_TOLERANCE: f32 = 1.0;
/// How long a player takes to turn round and leave when an entity comes at it, in seconds.
pub(crate) const LEAVE_DELAY: f32 = 0.5;
/// How fast a player gets out of the way, in units a second. It swims a little faster.
const LEAVE_SPEED: f32 = 200.0;
/// An entity that has less far to go than it moves in this time stands still for as long, and is then
/// there, in seconds (NAV-6.32).
const SHORTEST_TRIP: f32 = 0.1;
/// The classes of a thing that goes from one `path_corner` to the next. Nothing in its way turns it
/// back. id's `func_train` (`plats.qc`) names itself `train`, and in some mods it keeps its name.
const TRAIN_CLASSES: [&[u8]; 2] = [b"train", b"func_train"];
/// The most rests of one entity that are kept.
const MAX_RESTS: usize = 8;

/// A moving entity at one of the positions where it was seen at rest (NAV-5.2).
#[derive(Clone, Debug)]
pub(crate) struct Rest {
    /// The edict of the entity.
    pub(crate) entity: EdictNumber,
    pub(crate) model: usize,
    pub(crate) origin: Vec3,
    /// The number of the place that the first of `floors` is. The others follow in order.
    first_place: usize,
    /// The floors on the entity at this rest, where a player fits, in the level's coordinates.
    floors: Vec<Floor>,
    /// A point of each of `floors` where a player fits, near the middle.
    stand_points: Vec<Vec3>,
    /// For each of `floors`, its index among all the floors of the brush model.
    pub(crate) floor_numbers: Vec<usize>,
    /// The floors that are under water at this rest. Each has the place of the water and the point
    /// over the floor.
    water_points: Vec<(PlaceId, Vec3)>,
    bounds: DBounds,
    pub(crate) history: RestHistory,
    /// A box round all the points where the entity meets a player on its way between the rests that are
    /// known. A quick look at it tells that a player elsewhere is out of the way.
    pub(crate) sweep: Bounds,
    /// The entity's `dmg`, by which it hurts what is in its way.
    damage: f32,
    /// The entity's `speed`, in units a second. 0 when it has none.
    speed: f32,
    /// Whether nothing was left to set the entity off when the player last looked (NAV-4.23).
    is_spent: bool,
    /// Whether the entity was there, and did not move, when the player last looked.
    was_occupied: bool,
}

impl Rest {
    /// Notes that the entity is at `origin` now, and says whether that is this rest.
    fn note_origin(&mut self, origin: Vec3) -> bool {
        let is_there = (self.origin - origin).length() < REST_TOLERANCE;
        self.history = match (self.history, is_there) {
            (RestHistory::Initial, false) => RestHistory::Departed,
            (RestHistory::Departed, true) => RestHistory::Returned,
            (comes, _) => comes,
        };
        is_there
    }

    /// The floors of the entity at this rest, each with its place.
    pub(crate) fn places(&self) -> impl Iterator<Item = (PlaceId, &Floor)> {
        (self.first_place..)
            .map_while(PlaceId::numbered)
            .zip(&self.floors)
    }

    /// The points that a player stands at, one on each floor, with their places.
    pub(crate) fn stand_points(&self) -> impl Iterator<Item = Location> {
        (self.first_place..)
            .map_while(PlaceId::numbered)
            .zip(&self.stand_points)
            .map(|(place, &point)| Location { place, point })
    }

    /// Whether the entity is at this rest now, and does not move.
    pub(crate) fn is_occupied(&self, edicts: Edicts<'_>) -> bool {
        edicts
            .vector(self.entity, "origin")
            .is_some_and(|origin| (origin - self.origin).length() < REST_TOLERANCE)
            && !edicts.is_moving(self.entity)
    }

    /// Whether the entity may come at a player with `vitals` again, and would kill it (NAV-4.16,
    /// NAV-4.23).
    pub(crate) fn is_deadly(&self, vitals: Vitals) -> bool {
        !self.is_spent && self.damage > 0.0 && vitals.are_ended_by(self.damage)
    }

    /// Whether a player that is `out` units from the nearest side of this entity can get out from
    /// under it before the entity has gone `distance` from this rest (NAV-4.16).
    pub(crate) fn leaves_time(&self, out: f32, distance: f32) -> bool {
        self.speed > 0.0 && distance / self.speed > time_to_leave(out)
    }

    /// Whether a player on this entity may touch `bounds`. Only the distance across counts.
    fn is_beside(&self, bounds: Bounds) -> bool {
        let (low, high) = (self.bounds.mins().to_f32(), self.bounds.maxs().to_f32());
        let near = bounds.grown(Vec3::splat(TOUCH_MARGIN + REST_TOLERANCE));
        [Axis::X, Axis::Y]
            .into_iter()
            .all(|axis| near.mins()[axis] <= high[axis] && low[axis] <= near.maxs()[axis])
    }

    /// Whether `at` is at most `near` from the entity's floors, across.
    pub(crate) fn is_near(&self, at: DVec3, near: f64) -> bool {
        let (low, high) = (self.bounds.mins(), self.bounds.maxs());
        at.x() > low.x() - near
            && at.x() < high.x() + near
            && at.y() > low.y() - near
            && at.y() < high.y() + near
    }
}

/// How long a player takes to get out from under an entity whose nearest side is `out` units away, in
/// seconds (NAV-4.16).
pub(crate) fn time_to_leave(out: f32) -> f32 {
    LEAVE_DELAY + out / LEAVE_SPEED
}

/// A moving entity that hurts what is in its way (NAV-4.19).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Crusher {
    pub(crate) entity: EdictNumber,
    pub(crate) model: usize,
    damage: f32,
    when_blocked: WhenBlocked,
}

/// What a moving entity does when something is in its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WhenBlocked {
    TurnsBack,
    /// It hurts what is in its way until that is dead, as an id door with a `wait` below 0 and each id
    /// train.
    GoesOn,
}

impl Crusher {
    /// The entity `entity` with the brush model `model`. `None` when it hurts nobody.
    fn of(edicts: Edicts<'_>, entity: EdictNumber, model: usize) -> Option<Self> {
        let damage = edicts.float(entity, "dmg").filter(|&damage| damage > 0.0)?;
        let class = edicts.name(entity, "classname");
        let goes_on = edicts.float(entity, "wait").is_some_and(|wait| wait < 0.0)
            || class.is_some_and(|class| TRAIN_CLASSES.contains(&class.as_slice()));
        Some(Self {
            entity,
            model,
            damage,
            when_blocked: if goes_on {
                WhenBlocked::GoesOn
            } else {
                WhenBlocked::TurnsBack
            },
        })
    }

    /// Whether a player with `vitals` that the entity moves against dies.
    pub(crate) fn kills(&self, vitals: Vitals) -> bool {
        self.when_blocked == WhenBlocked::GoesOn || vitals.are_ended_by(self.damage)
    }
}

/// Whether an entity comes back to one of its rests, as far as the player has seen (NAV-5.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RestHistory {
    /// The entity was at this rest when the player first saw it, and has not left.
    Initial,
    /// The entity has left, and has not come back.
    Departed,
    /// The player saw the entity come here from elsewhere.
    Returned,
}

/// What a look has shown for the first time (NAV-5.4). Each rest is named by its index in
/// [`MovingEntities::rests`]. Its first place would not do, because a rest with no floors has the
/// same first place as the next rest.
#[derive(Clone, Debug)]
pub(crate) struct NewRests {
    /// A new rest of an entity.
    pub(crate) rest: Option<usize>,
    /// Pairs of rests of two entities that were seen at those rests at the same time.
    pub(crate) together: Vec<[usize; 2]>,
}

/// The entities of a level that move, as a player has seen them at rest (NAV-5.2).
#[derive(Clone, Debug, Default)]
pub struct MovingEntities {
    pub(crate) rests: Vec<Rest>,
    /// The edicts of the level's brush models that stop a player.
    pub(crate) edicts: Vec<EdictNumber>,
    /// Those that moved when the player last looked, and hurt what is in their way.
    pub(crate) crushers: Vec<Crusher>,
    /// The pairs of rests that two entities were seen at together (NAV-5.4). Each rest is named by
    /// its first place, the lower one first.
    seen_together: BTreeSet<(usize, usize)>,
}

impl MovingEntities {
    /// The rest that has `place`, `None` for a place of the world.
    pub(crate) fn of(&self, place: PlaceId) -> Option<&Rest> {
        // Most places are the world's. They are numbered before all places on entities.
        if self.rests.first()?.first_place > place.index() {
            return None;
        }
        self.rests.iter().find(|rest| {
            place
                .index()
                .checked_sub(rest.first_place)
                .is_some_and(|n| n < rest.floors.len())
        })
    }

    /// Whether two places are on the same entity at the same rest.
    pub(crate) fn are_on_same_rest(&self, place: PlaceId, other: PlaceId) -> bool {
        let first = |place| self.of(place).map(|rest| rest.first_place);
        first(place).is_some_and(|there| Some(there) == first(other))
    }

    /// Where the entity `edict` was first seen at rest, before anything moved it as far as is
    /// known.
    pub(crate) fn initial_origin(&self, edict: EdictNumber) -> Option<Vec3> {
        let first = self.rests.iter().find(|rest| rest.entity == edict)?;
        Some(first.origin)
    }

    /// Whether the player has seen the entity `edict` at a second rest, so that it knows where a ride
    /// on it leads (NAV-6.32).
    pub(crate) fn has_moved_to_rest(&self, edict: EdictNumber) -> bool {
        let mut rests = self.rests.iter().filter(|rest| rest.entity == edict);
        let Some(first) = rests.next() else {
            return false;
        };
        rests.any(|rest| (rest.origin - first.origin).length() > first.speed * SHORTEST_TRIP)
    }

    /// How many rests of the entity `edict` are known.
    fn rest_count(&self, edict: EdictNumber) -> usize {
        self.rests
            .iter()
            .filter(|rest| rest.entity == edict)
            .count()
    }

    /// The entity that `place` is on, `None` for a place of the world.
    pub(crate) fn entity_of(&self, place: PlaceId) -> Option<EdictNumber> {
        self.of(place).map(|rest| rest.entity)
    }

    /// For each rest, the world with only that rest added. `None` for a rest of `edict` itself, and
    /// for a rest where no player on the entity touches `bounds`.
    pub(crate) fn grounds_with_rests<'a>(
        &'a self,
        areas: &'a Areas,
        edict: EdictNumber,
        bounds: Bounds,
    ) -> impl Iterator<Item = Option<Ground<'a>>> {
        self.rests.iter().map(move |rest| {
            let is_other = rest.entity != edict && rest.is_beside(bounds);
            is_other.then(|| Ground::new(areas, vec![rest]))
        })
    }

    /// The places on entities, each with its floor.
    pub(crate) fn places(&self) -> impl Iterator<Item = (PlaceId, &Floor)> {
        self.rests.iter().flat_map(Rest::places)
    }

    /// The places in the water over entities. Each has the entity, and the point over the entity's
    /// top (NAV-6.3).
    pub(crate) fn water_places(&self) -> impl Iterator<Item = (EdictNumber, PlaceId, Vec3)> {
        self.rests.iter().flat_map(|rest| {
            let wet = rest.water_points.iter();
            wet.map(|&(place, at)| (rest.entity, place, at))
        })
    }

    /// The number of places there are now, the world's among them.
    pub(crate) fn place_count(&self, areas: &Areas) -> usize {
        self.rests.last().map_or_else(
            || areas.floors().len().saturating_add(areas.waters().len()),
            |last| last.first_place.saturating_add(last.floors.len()),
        )
    }

    /// Notes where the entities of `world` are, and gives what is new. `None` when nothing is
    /// (NAV-5.2).
    pub(crate) fn look(
        &mut self,
        areas: &Areas,
        world: &World,
        progs: &Progs<'_>,
    ) -> Option<NewRests> {
        let edicts = Edicts::of(world, progs);
        self.edicts.clear();
        self.crushers.clear();
        // Finding the moves of a rest takes a while, so each look adds at most one new rest.
        let mut new = None;
        // Few entities hurt anyone, so this is worked out only when there is one.
        let triggerable = LazyCell::new(|| edicts.triggerable());
        // The rests that an entity has come to since the last look.
        let mut come = Vec::new();
        for entity in world.entities() {
            let edict = entity.number;
            let Some(model) = entity
                .model
                .strip_prefix('*')
                .and_then(|model| model.parse::<usize>().ok())
            else {
                continue;
            };
            if edicts.field(edict, "solid") != Some(QcValue::Float(SOLID_BSP)) {
                continue;
            }
            self.edicts.push(edict);
            let is_moving = edicts.is_moving(edict);
            if is_moving {
                self.crushers.extend(Crusher::of(edicts, edict, model));
            }
            let Some(shape) = areas.model(model).filter(|shape| !shape.floors.is_empty()) else {
                continue;
            };
            let mut is_known = false;
            for rest in self.rests.iter_mut().filter(|rest| rest.entity == edict) {
                let is_there = rest.note_origin(entity.origin);
                is_known |= is_there;
                let is_at_rest = is_there && !is_moving;
                if is_at_rest && !rest.was_occupied {
                    come.push(rest.first_place);
                }
                rest.was_occupied = is_at_rest;
                rest.is_spent = rest.damage > 0.0 && edicts.is_spent(edict, &triggerable);
            }
            if new.is_some() || is_known || self.rest_count(edict) >= MAX_RESTS || is_moving {
                continue;
            }
            let mut sweep = shape.reach.moved(entity.origin);
            for other in self.rests.iter().filter(|other| other.entity == edict) {
                sweep = sweep.joined(other.sweep);
            }
            for other in self.rests.iter_mut().filter(|other| other.entity == edict) {
                other.sweep = sweep;
            }
            let rest = Rest {
                sweep,
                damage: edicts.float(edict, "dmg").unwrap_or(0.0),
                speed: edicts.float(edict, "speed").unwrap_or(0.0),
                ..self.new_rest(areas, shape, edict, model, entity.origin)
            };
            new = Some(self.rests.len());
            come.push(rest.first_place);
            self.rests.push(rest);
        }
        let met = self.note_together(&come);
        (new.is_some() || !met.is_empty()).then_some(NewRests {
            rest: new,
            together: met,
        })
    }

    /// Pairs each of the rests `come`, which an entity has just come to, with the rests near it
    /// where other entities are now. Gives each pair only the first time (NAV-5.4). `come` holds
    /// first places.
    fn note_together(&mut self, come: &[usize]) -> Vec<[usize; 2]> {
        let mut met = Vec::new();
        // One entity may lead to another, as the parts of a rising stair do.
        let has_come = |rest: &Rest| !rest.floors.is_empty() && come.contains(&rest.first_place);
        let rests = || self.rests.iter().enumerate();
        for (n, rest) in rests().filter(|(_, rest)| has_come(rest)) {
            for (m, other) in rests().filter(|(_, other)| other.was_occupied) {
                let mut near = other.floors.iter().flat_map(|floor| &floor.corners);
                let two = (
                    rest.first_place.min(other.first_place),
                    rest.first_place.max(other.first_place),
                );
                if other.entity != rest.entity
                    && near.any(|&corner| rest.is_near(corner, LANDING_DISTANCE))
                    && self.seen_together.insert(two)
                {
                    met.push([n, m]);
                }
            }
        }
        met
    }

    /// The entity `edict` at `origin`, as a new rest. Its floors get the next free places.
    pub(crate) fn new_rest(
        &self,
        areas: &Areas,
        shape: &BrushModel,
        edict: EdictNumber,
        model: usize,
        origin: Vec3,
    ) -> Rest {
        let tops = shape.floors.iter().map(|floor| Floor {
            area: floor.area,
            corners: floor
                .corners
                .iter()
                .map(|&corner| corner + DVec3::from(origin))
                .collect(),
        });
        let (mut numbers, mut floors, mut stands) = (Vec::new(), Vec::new(), Vec::new());
        let mut wet = Vec::new();
        for (number, floor) in tops.enumerate() {
            // A floor is left out when a player fits nowhere on it, as the top of a shut door in a
            // wall. A floor under water is kept apart, because a player swims over it.
            let Some(at) = areas.stand_point_on(&floor).map(DVec3::to_f32) else {
                continue;
            };
            if !areas.swims(at) {
                numbers.push(number);
                stands.push(at);
                floors.push(floor);
            } else if let Some(place) = areas.place_at(at) {
                wet.push((place, at));
            }
        }
        let corners: Vec<DVec3> = floors
            .iter()
            .flat_map(|floor| floor.corners.iter().copied())
            .collect();
        Rest {
            entity: edict,
            model,
            origin,
            history: if self.rest_count(edict) > 0 {
                RestHistory::Returned
            } else {
                RestHistory::Initial
            },
            first_place: self.place_count(areas),
            bounds: DBounds::around(&corners).unwrap_or_else(|| DBounds::at(DVec3::from(origin))),
            floors,
            stand_points: stands,
            floor_numbers: numbers,
            water_points: wet,
            sweep: Bounds::at(origin),
            damage: 0.0,
            speed: 0.0,
            is_spent: false,
            was_occupied: true,
        }
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use super::*;
    use crate::areas::tests::{areas, slab};

    /// An entity at a rest, whose floors are the places from `first` on.
    fn at_rest(first: usize, floors: Vec<Floor>) -> Rest {
        Rest {
            entity: EdictNumber::new(8),
            model: 1,
            origin: Vec3::ZERO,
            first_place: first,
            floors,
            stand_points: Vec::new(),
            floor_numbers: vec![0, 1],
            water_points: Vec::new(),
            bounds: DBounds::at(DVec3::ZERO),
            history: RestHistory::Returned,
            sweep: Bounds::at(Vec3::ZERO),
            damage: 0.0,
            speed: 0.0,
            is_spent: false,
            was_occupied: true,
        }
    }

    // spec NAV-3.5: the floors of an entity at one rest are one end to a ride, and those of its
    // other rests and of the world are not
    #[test]
    fn the_floors_of_one_rest_are_one_end() {
        let level = areas(vec![slab(-256.0, 0.0, 0.0), slab(0.0, 256.0, 16.0)]);
        let floors: Vec<Floor> = level.floors().iter().take(2).cloned().collect();
        let world = level.floors().len();
        let rest = |first| at_rest(first, floors.clone());
        let entities = MovingEntities {
            rests: vec![rest(world), rest(world + 2)],
            ..MovingEntities::default()
        };
        let place = |n| PlaceId::numbered(n).unwrap();
        let foot = [world, world + 1].map(place);
        let top = [world + 2, world + 3].map(place);
        assert!(
            entities.are_on_same_rest(foot[0], foot[1])
                && entities.are_on_same_rest(top[1], top[0])
        );
        assert!(!entities.are_on_same_rest(foot[1], top[0]));
        assert!(
            !entities.are_on_same_rest(place(0), foot[0])
                && !entities.are_on_same_rest(place(0), place(1))
        );
    }
}
