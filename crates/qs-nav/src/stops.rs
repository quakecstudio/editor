// SPDX-License-Identifier: GPL-3.0-or-later

//! The tops of things that move (NAV-5): lifts, trains, bridges and floors that a trigger raises.
//! Each is a brush model that the game moves about. Where one was seen at rest its floors are
//! places, as the world's are, and moves lead on to them, off them and, by riding, from one of its
//! rests to another. What sets it moving is the game's own business: a player finds out by standing
//! on it.
//!
//! Implements NAV-5.

use std::collections::BTreeSet;

use qc_progs::Progs;
use qs_sim::{EdictNumber, Motion, QcValue, World};
use qs_units::{Axis, Bounds, DBounds, DVec3, Vec3};

use crate::areas::{Areas, PlaceId, Shape};
use crate::edicts::Edicts;
use crate::floor::Floor;
use crate::ground::{Ground, NEAR, TOUCHES};
use crate::moves::{Lands, Move, Proposed, Travel};
use crate::scene::ON_WAY;

/// `SOLID_BSP`.
pub(crate) const SOLID_BSP: f32 = 4.0;
/// How near a rest a thing's origin is for it to be there, in units.
pub(crate) const AT_REST: f32 = 1.0;
/// The most rests of one thing that are kept.
const MOST_RESTS: usize = 8;

/// A thing that moves, at one of the places where it was seen at rest (NAV-5.2).
#[derive(Clone, Debug)]
pub(crate) struct Stop {
    /// The edict of the thing.
    pub(crate) edict: EdictNumber,
    pub(crate) model: usize,
    pub(crate) origin: Vec3,
    /// The number of the place that its first floor is.
    first: usize,
    /// Its floors that a player fits on at this rest, where they are in the level.
    floors: Vec<Floor>,
    /// A point of each where a player fits, near its middle.
    stands: Vec<Vec3>,
    /// The number of each among all that its model has.
    numbers: Vec<usize>,
    /// Where a player gets on those of its floors that it swims over, each with the place there.
    wet: Vec<(PlaceId, Vec3)>,
    bounds: DBounds,
    pub(crate) comes: Comes,
    /// Whether the thing was there, and did not move, when the player last looked.
    was_there: bool,
}

impl Stop {
    /// Takes in that the thing is at `origin` now, and says whether that is this rest.
    fn sees_at(&mut self, origin: Vec3) -> bool {
        let is_there = (self.origin - origin).length() < AT_REST;
        self.comes = match (self.comes, is_there) {
            (Comes::Starts, false) => Comes::Left,
            (Comes::Left, true) => Comes::Back,
            (comes, _) => comes,
        };
        is_there
    }

    /// The places its floors are.
    pub(crate) fn places(&self) -> impl Iterator<Item = (PlaceId, &Floor)> {
        (self.first..)
            .map_while(PlaceId::numbered)
            .zip(&self.floors)
    }

    /// The places its floors are, each with the point that a player stands at on it.
    pub(crate) fn stands(&self) -> impl Iterator<Item = (PlaceId, Vec3)> {
        (self.first..)
            .map_while(PlaceId::numbered)
            .zip(self.stands.iter().copied())
    }

    /// Where a player gets on it as it goes from this rest, at which no player stands on it, to
    /// `to`: the first point of the way of each floor where one is at a place, each with where it
    /// gets off (NAV-5.10).
    fn boards_on_way<'a>(
        &'a self,
        areas: &'a Areas,
        to: &'a Self,
    ) -> impl Iterator<Item = ((PlaceId, Vec3), (PlaceId, Vec3))> + 'a {
        let dry = to.numbers.iter().copied().zip(to.stands());
        dry.filter(|(n, _)| !self.numbers.contains(n))
            .filter_map(move |(_, (place, end))| {
                let way = to.origin - self.origin;
                let step = way * (ON_WAY / way.length());
                let ways = std::iter::successors(Some(end - way), |&at| Some(at + step));
                let on_way = ways
                    .take_while(|&at| (end - at).dot(way) > 0.0)
                    .find_map(|at| {
                        areas.at(at)?;
                        Some((areas.place_at(at)?, at))
                    });
                Some((on_way?, (place, end)))
            })
    }

    /// Whether the thing is at this rest now, and does not move.
    pub(crate) fn is_there(&self, edicts: Edicts<'_>) -> bool {
        edicts
            .vector(self.edict, "origin")
            .is_some_and(|origin| (origin - self.origin).length() < AT_REST)
            && !edicts.is_moving(self.edict)
    }

    /// Whether a player on one of its floors may touch `bounds`, as far as those are apart across.
    fn is_beside(&self, bounds: Bounds) -> bool {
        let (low, high) = (self.bounds.mins().to_f32(), self.bounds.maxs().to_f32());
        let near = bounds.grown(Vec3::splat(TOUCHES + AT_REST));
        [Axis::X, Axis::Y]
            .into_iter()
            .all(|axis| near.mins()[axis] <= high[axis] && low[axis] <= near.maxs()[axis])
    }

    /// Whether `at` is no more than `near` across from its floors.
    pub(crate) fn is_by(&self, at: DVec3, near: f64) -> bool {
        let (low, high) = (self.bounds.mins(), self.bounds.maxs());
        at.x() > low.x() - near
            && at.x() < high.x() + near
            && at.y() > low.y() - near
            && at.y() < high.y() + near
    }
}

/// Whether a thing comes to one of its rests, as far as the player has seen (NAV-5.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Comes {
    /// It has been there since the player first saw it.
    Starts,
    /// It has left, and not come back.
    Left,
    /// It was seen to come there from elsewhere.
    Back,
}

/// The things of a level that move, as a player has seen them at rest (NAV-5.2).
#[derive(Clone, Debug, Default)]
pub struct MovingThings {
    pub(crate) stops: Vec<Stop>,
    /// The edicts of the level's brush models that stop a player.
    pub(crate) edicts: Vec<EdictNumber>,
    /// The rests, by their first places, that two things were seen at together, the lower first
    /// (NAV-5.4).
    met: BTreeSet<(usize, usize)>,
}

impl MovingThings {
    /// The rest that has `place`, `None` for a place of the world.
    pub(crate) fn of(&self, place: PlaceId) -> Option<&Stop> {
        // Most places are the world's, and they are numbered before any of these.
        if self.stops.first()?.first > place.index() {
            return None;
        }
        self.stops.iter().find(|stop| {
            place
                .index()
                .checked_sub(stop.first)
                .is_some_and(|n| n < stop.floors.len())
        })
    }

    /// Whether two places are on one thing at one of its rests.
    pub(crate) fn are_on_one(&self, place: PlaceId, other: PlaceId) -> bool {
        let first = |place| self.of(place).map(|stop| stop.first);
        first(place).is_some_and(|there| Some(there) == first(other))
    }

    /// Where the thing `edict` was at rest first, before anything moved it, as far as is known.
    pub(crate) fn starts_at(&self, edict: EdictNumber) -> Option<Vec3> {
        let first = self.stops.iter().find(|stop| stop.edict == edict)?;
        Some(first.origin)
    }

    /// How many rests of the thing `edict` are known.
    fn known(&self, edict: EdictNumber) -> usize {
        self.stops.iter().filter(|stop| stop.edict == edict).count()
    }

    /// The thing that `place` is on, by its edict; `None` for a place of the world.
    pub(crate) fn thing(&self, place: PlaceId) -> Option<EdictNumber> {
        self.of(place).map(|stop| stop.edict)
    }

    /// The level with each of the rests in it alone, `None` for those of `edict` itself and those
    /// that no player stands at while it touches `bounds`.
    pub(crate) fn grounds<'a>(
        &'a self,
        areas: &'a Areas,
        edict: EdictNumber,
        bounds: Bounds,
    ) -> impl Iterator<Item = Option<Ground<'a>>> {
        self.stops.iter().map(move |stop| {
            let is_other = stop.edict != edict && stop.is_beside(bounds);
            is_other.then(|| Ground::new(areas, vec![stop]))
        })
    }

    /// The places on things, each with its floor.
    pub(crate) fn places(&self) -> impl Iterator<Item = (PlaceId, &Floor)> {
        self.stops.iter().flat_map(Stop::places)
    }

    /// The places of the water over things, each with the thing's edict and where a player is on it
    /// (NAV-6.3).
    pub(crate) fn wet(&self) -> impl Iterator<Item = (EdictNumber, PlaceId, Vec3)> {
        self.stops.iter().flat_map(|stop| {
            let wet = stop.wet.iter();
            wet.map(|&(place, at)| (stop.edict, place, at))
        })
    }

    /// The number after the last place's.
    pub(crate) fn end(&self, areas: &Areas) -> usize {
        self.stops.last().map_or_else(
            || areas.floors().len().saturating_add(areas.waters().len()),
            |last| last.first.saturating_add(last.floors.len()),
        )
    }

    /// Looks where the things of `world` are, and gives the moves that come of each that is at a
    /// rest for the first time (NAV-5.2 to NAV-5.4), `None` when there is none.
    pub(crate) fn look(
        &mut self,
        areas: &Areas,
        world: &World,
        progs: &Progs<'_>,
        motion: &Motion,
    ) -> Option<Vec<Move>> {
        let mut found = Proposed::default();
        let edicts = Edicts::of(world, progs);
        self.edicts.clear();
        // One new rest at a time, as finding the moves of each takes a while.
        let mut is_new = true;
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
            let moves = edicts.is_moving(edict);
            let mut is_known = false;
            for stop in self.stops.iter_mut().filter(|stop| stop.edict == edict) {
                let is_there = stop.sees_at(entity.origin);
                is_known |= is_there;
                let is_at_rest = is_there && !moves;
                if is_at_rest && !stop.was_there {
                    come.push(stop.first);
                }
                stop.was_there = is_at_rest;
            }
            if !is_new || is_known || self.known(edict) >= MOST_RESTS || moves {
                continue;
            }
            is_new = false;
            let stop = self.seen(areas, shape, edict, model, entity.origin);
            self.propose(areas, motion, &stop, &mut found);
            come.push(stop.first);
            self.stops.push(stop);
        }
        let has_met = self.meet(areas, motion, &come, &mut found);
        (!is_new || has_met).then(|| found.into_moves())
    }

    /// Proposes the moves between each of the rests `come`, by their first places, which a thing
    /// has just come to, and those of other things near it that are at rest now, once for each two
    /// (NAV-5.4). Says whether there were any two.
    fn meet(
        &mut self,
        areas: &Areas,
        motion: &Motion,
        come: &[usize],
        found: &mut Proposed,
    ) -> bool {
        let mut has_met = false;
        // One thing may lead to another, as the parts of a stair that rises do.
        let has_come = |stop: &&Stop| !stop.floors.is_empty() && come.contains(&stop.first);
        for stop in self.stops.iter().filter(has_come) {
            for other in self.stops.iter().filter(|other| other.was_there) {
                let mut near = other.floors.iter().flat_map(|floor| &floor.corners);
                let two = (stop.first.min(other.first), stop.first.max(other.first));
                if other.edict != stop.edict
                    && near.any(|&corner| stop.is_by(corner, NEAR))
                    && self.met.insert(two)
                {
                    has_met = true;
                    Ground::new(areas, vec![stop, other]).moves_between(stop, other, motion, found);
                }
            }
        }
        has_met
    }

    /// The thing `edict` at a rest of its own, whose floors are the next places.
    pub(crate) fn seen(
        &self,
        areas: &Areas,
        shape: &Shape,
        edict: EdictNumber,
        model: usize,
        origin: Vec3,
    ) -> Stop {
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
            let Some(at) = areas.stands_on(&floor).map(DVec3::to_f32) else {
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
        Stop {
            edict,
            model,
            origin,
            comes: if self.known(edict) > 0 {
                Comes::Back
            } else {
                Comes::Starts
            },
            first: self.end(areas),
            bounds: DBounds::around(&corners).unwrap_or_else(|| DBounds::at(DVec3::from(origin))),
            floors,
            stands,
            numbers,
            wet,
            was_there: true,
        }
    }

    /// Proposes the moves on to `rest` and off it, as the world's are proposed, and the rides from
    /// it and to it.
    fn propose(&self, areas: &Areas, motion: &Motion, stop: &Stop, found: &mut Proposed) {
        let alone = Ground::new(areas, vec![stop]);
        let mut by = Proposed::default();
        alone.moves_by(stop, motion, &mut by);
        let by = by.into_moves();
        alone.jumps_off(stop, &by, found);
        for mv in by {
            found.add(mv);
        }
        for other in self.stops.iter().filter(|other| other.edict == stop.edict) {
            let mut rides = |(from, start), (to, end)| {
                found.add(Move {
                    from,
                    to,
                    travel: Travel::Ride,
                    start,
                    end,
                    edge: 0.0,
                    lands: Lands::AtEnd,
                });
            };
            for (here, n) in stop.stands().zip(&stop.numbers) {
                let at = other.numbers.iter().position(|number| number == n);
                if let Some(there) = at.and_then(|at| other.stands().nth(at)) {
                    rides(here, there);
                    rides(there, here);
                }
            }
            for (from, to) in [(stop, other), (other, stop)] {
                for (on_way, there) in from.boards_on_way(areas, to) {
                    rides(on_way, there);
                }
            }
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

    /// A thing at a rest, whose floors are the places from `first` on.
    fn at_rest(first: usize, floors: Vec<Floor>) -> Stop {
        Stop {
            edict: EdictNumber::new(8),
            model: 1,
            origin: Vec3::ZERO,
            first,
            floors,
            stands: Vec::new(),
            numbers: vec![0, 1],
            wet: Vec::new(),
            bounds: DBounds::at(DVec3::ZERO),
            comes: Comes::Back,
            was_there: true,
        }
    }

    // spec NAV-3.5: the floors of a thing at one rest are one end to a ride, and those of its other
    // rests and of the world are not
    #[test]
    fn the_floors_of_one_rest_are_one_end() {
        let level = areas(vec![slab(-256.0, 0.0, 0.0), slab(0.0, 256.0, 16.0)]);
        let floors: Vec<Floor> = level.floors().iter().take(2).cloned().collect();
        let world = level.floors().len();
        let stop = |first| at_rest(first, floors.clone());
        let things = MovingThings {
            stops: vec![stop(world), stop(world + 2)],
            ..MovingThings::default()
        };
        let place = |n| PlaceId::numbered(n).unwrap();
        let foot = [world, world + 1].map(place);
        let top = [world + 2, world + 3].map(place);
        assert!(things.are_on_one(foot[0], foot[1]) && things.are_on_one(top[1], top[0]));
        assert!(!things.are_on_one(foot[1], top[0]));
        assert!(!things.are_on_one(place(0), foot[0]) && !things.are_on_one(place(0), place(1)));
    }
}
