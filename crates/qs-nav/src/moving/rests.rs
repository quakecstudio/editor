// SPDX-License-Identifier: GPL-3.0-or-later

//! The tops of entities that move (NAV-5): lifts, trains, bridges and floors that a trigger raises.
//! Each is a brush model that the game moves about. Where one was seen at rest its floors are
//! places, as the world's are, and moves lead on to them, off them and, by riding, from one of its
//! rests to another. What sets it moving is the game's own business: a player finds out by standing
//! on it.
//!
//! Implements NAV-5.

use std::collections::BTreeSet;

use qc_progs::Progs;
use qs_sim::{EdictNumber, QcValue, World};
use qs_units::{Axis, Bounds, DBounds, DVec3, Vec3};

use crate::areas::floor::Floor;
use crate::areas::{Areas, BrushModel, Location, PlaceId};
use crate::moving::edicts::Edicts;
use crate::moving::ground::{Ground, TOUCH_MARGIN};

/// How far across from an entity the floors lie that moves lead on to it from: a running jump's
/// length.
pub(crate) const LANDING_DISTANCE: f64 = 300.0;
/// `SOLID_BSP`.
pub(crate) const SOLID_BSP: f32 = 4.0;
/// How near a rest an entity's origin is for it to be there, in units.
pub(crate) const REST_TOLERANCE: f32 = 1.0;
/// The most rests of one entity that are kept.
const MAX_RESTS: usize = 8;

/// An entity that moves, at one of the places where it was seen at rest (NAV-5.2).
#[derive(Clone, Debug)]
pub(crate) struct Rest {
    /// The edict of the entity.
    pub(crate) entity: EdictNumber,
    pub(crate) model: usize,
    pub(crate) origin: Vec3,
    /// The number of the place that its first floor is.
    first_place: usize,
    /// Its floors that a player fits on at this rest, where they are in the level.
    floors: Vec<Floor>,
    /// A point of each where a player fits, near its middle.
    stand_points: Vec<Vec3>,
    /// The number of each among all that its model has.
    pub(crate) floor_numbers: Vec<usize>,
    /// Where a player gets on those of its floors that it swims over, each with the place there.
    water_points: Vec<(PlaceId, Vec3)>,
    bounds: DBounds,
    pub(crate) history: RestHistory,
    /// Whether the entity was there, and did not move, when the player last looked.
    was_occupied: bool,
}

impl Rest {
    /// Takes in that the entity is at `origin` now, and says whether that is this rest.
    fn note_origin(&mut self, origin: Vec3) -> bool {
        let is_there = (self.origin - origin).length() < REST_TOLERANCE;
        self.history = match (self.history, is_there) {
            (RestHistory::Initial, false) => RestHistory::Departed,
            (RestHistory::Departed, true) => RestHistory::Returned,
            (comes, _) => comes,
        };
        is_there
    }

    /// The places its floors are.
    pub(crate) fn places(&self) -> impl Iterator<Item = (PlaceId, &Floor)> {
        (self.first_place..)
            .map_while(PlaceId::numbered)
            .zip(&self.floors)
    }

    /// The places its floors are, each with the point that a player stands at on it.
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

    /// Whether a player on one of its floors may touch `bounds`, as far as those are apart across.
    fn is_beside(&self, bounds: Bounds) -> bool {
        let (low, high) = (self.bounds.mins().to_f32(), self.bounds.maxs().to_f32());
        let near = bounds.grown(Vec3::splat(TOUCH_MARGIN + REST_TOLERANCE));
        [Axis::X, Axis::Y]
            .into_iter()
            .all(|axis| near.mins()[axis] <= high[axis] && low[axis] <= near.maxs()[axis])
    }

    /// Whether `at` is no more than `near` across from its floors.
    pub(crate) fn is_near(&self, at: DVec3, near: f64) -> bool {
        let (low, high) = (self.bounds.mins(), self.bounds.maxs());
        at.x() > low.x() - near
            && at.x() < high.x() + near
            && at.y() > low.y() - near
            && at.y() < high.y() + near
    }
}

/// Whether an entity comes to one of its rests, as far as the player has seen (NAV-5.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RestHistory {
    /// It has been there since the player first saw it.
    Initial,
    /// It has left, and not come back.
    Departed,
    /// It was seen to come there from elsewhere.
    Returned,
}

/// What a look has shown for the first time, each rest by its position in [`MovingEntities::rests`]
/// (NAV-5.4). A rest with no floors has the same first place as the next, so that does not name it.
#[derive(Clone, Debug)]
pub(crate) struct NewRests {
    /// A rest of an entity.
    pub(crate) rest: Option<usize>,
    /// Rests of two entities, seen at them together.
    pub(crate) together: Vec<[usize; 2]>,
}

/// The entities of a level that move, as a player has seen them at rest (NAV-5.2).
#[derive(Clone, Debug, Default)]
pub struct MovingEntities {
    pub(crate) rests: Vec<Rest>,
    /// The edicts of the level's brush models that stop a player.
    pub(crate) edicts: Vec<EdictNumber>,
    /// The rests, by their first places, that two entities were seen at together, the lower first
    /// (NAV-5.4).
    seen_together: BTreeSet<(usize, usize)>,
}

impl MovingEntities {
    /// The rest that has `place`, `None` for a place of the world.
    pub(crate) fn of(&self, place: PlaceId) -> Option<&Rest> {
        // Most places are the world's, and they are numbered before any of these.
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

    /// Whether two places are on one entity at one of its rests.
    pub(crate) fn are_on_same_rest(&self, place: PlaceId, other: PlaceId) -> bool {
        let first = |place| self.of(place).map(|rest| rest.first_place);
        first(place).is_some_and(|there| Some(there) == first(other))
    }

    /// Where the entity `edict` was at rest first, before anything moved it, as far as is known.
    pub(crate) fn initial_origin(&self, edict: EdictNumber) -> Option<Vec3> {
        let first = self.rests.iter().find(|rest| rest.entity == edict)?;
        Some(first.origin)
    }

    /// How many rests of the entity `edict` are known.
    fn rest_count(&self, edict: EdictNumber) -> usize {
        self.rests
            .iter()
            .filter(|rest| rest.entity == edict)
            .count()
    }

    /// The entity that `place` is on, by its edict; `None` for a place of the world.
    pub(crate) fn entity_of(&self, place: PlaceId) -> Option<EdictNumber> {
        self.of(place).map(|rest| rest.entity)
    }

    /// The level with each of the rests in it alone, `None` for those of `edict` itself and those
    /// that no player stands at while it touches `bounds`.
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

    /// The places of the water over entities, each with the entity's edict and where a player is on
    /// it (NAV-6.3).
    pub(crate) fn water_places(&self) -> impl Iterator<Item = (EdictNumber, PlaceId, Vec3)> {
        self.rests.iter().flat_map(|rest| {
            let wet = rest.water_points.iter();
            wet.map(|&(place, at)| (rest.entity, place, at))
        })
    }

    /// The number after the last place's.
    pub(crate) fn place_count(&self, areas: &Areas) -> usize {
        self.rests.last().map_or_else(
            || areas.floors().len().saturating_add(areas.waters().len()),
            |last| last.first_place.saturating_add(last.floors.len()),
        )
    }

    /// Looks where the entities of `world` are (NAV-5.2), `None` when nothing is new.
    pub(crate) fn look(
        &mut self,
        areas: &Areas,
        world: &World,
        progs: &Progs<'_>,
    ) -> Option<NewRests> {
        let edicts = Edicts::of(world, progs);
        self.edicts.clear();
        // One new rest at a time, as finding the moves of each takes a while.
        let mut new = None;
        // Those that have come to rest since the last look.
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
            let Some(shape) = areas.model(model).filter(|shape| !shape.floors.is_empty()) else {
                continue;
            };
            let is_moving = edicts.is_moving(edict);
            let mut is_known = false;
            for rest in self.rests.iter_mut().filter(|rest| rest.entity == edict) {
                let is_there = rest.note_origin(entity.origin);
                is_known |= is_there;
                let is_at_rest = is_there && !is_moving;
                if is_at_rest && !rest.was_occupied {
                    come.push(rest.first_place);
                }
                rest.was_occupied = is_at_rest;
            }
            if new.is_some() || is_known || self.rest_count(edict) >= MAX_RESTS || is_moving {
                continue;
            }
            let rest = self.new_rest(areas, shape, edict, model, entity.origin);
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

    /// Each of the rests `come`, by their first places, which an entity has just come to, with each
    /// of those of other entities near it that are at rest now, once for each two (NAV-5.4).
    fn note_together(&mut self, come: &[usize]) -> Vec<[usize; 2]> {
        let mut met = Vec::new();
        // One entity may lead to another, as the parts of a stair that rises do.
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

    /// The entity `edict` at a rest of its own, whose floors are the next places.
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
            // The top of a shut door is mostly in the wall over it, and over one in water a player
            // swims.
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
