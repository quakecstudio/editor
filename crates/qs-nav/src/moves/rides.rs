// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves on to a thing that moves, off it and by riding on it (NAV-5.4, NAV-5.8 to NAV-5.12).
//!
//! Implements NAV-5.4, NAV-5.8, NAV-5.10, NAV-5.11 and NAV-5.12.

use qs_sim::{EdictNumber, Motion};
use qs_units::Vec3;

use crate::areas::landings::Landings;
use crate::areas::{Areas, PlaceId};
use crate::moves::proposed::Proposed;
use crate::moves::{Lands, Move, Travel};
use crate::moving::ground::Ground;
use crate::moving::rests::{MovingThings, NEAR, News, Rest};
use crate::moving::scene::{ON_WAY, Scene};

/// How far across from a thing a floor has a corner that may have an edge as near as that.
const FAR: f64 = 1500.0;
/// How far before its edge, in units, a player jumps off a thing that may be on its way out from
/// under it: as far as a running jump goes with a player's box still on the edge at each end.
const EARLY: f32 = 224.0;

impl MovingThings {
    /// The moves that come of what the player has just `seen` (NAV-5.4).
    pub(crate) fn moves_of(&self, areas: &Areas, motion: &Motion, seen: &News) -> Vec<Move> {
        let mut found = Proposed::default();
        if let Some((before, [rest, ..])) = seen.rest.and_then(|n| self.rests.split_at_checked(n)) {
            rest.propose(areas, motion, before, &mut found);
        }
        for &[one, two] in &seen.met {
            if let Some((one, two)) = self.rests.get(one).zip(self.rests.get(two)) {
                Ground::new(areas, vec![one, two]).moves_between(one, two, motion, &mut found);
            }
        }
        found.into_moves()
    }
}

impl Rest {
    /// Proposes the moves on to the thing at this rest and off it, as the world's are proposed, and
    /// the rides between this rest and those of the same thing that the player saw `before`.
    fn propose(&self, areas: &Areas, motion: &Motion, before: &[Self], found: &mut Proposed) {
        let alone = Ground::new(areas, vec![self]);
        let mut by = Proposed::default();
        alone.moves_by(self, motion, &mut by);
        let by = by.into_moves();
        alone.jumps_off(self, &by, found);
        for mv in by {
            found.add(mv);
        }
        for other in before.iter().filter(|other| other.edict == self.edict) {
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
            for (here, n) in self.stands().zip(&self.numbers) {
                let at = other.numbers.iter().position(|number| number == n);
                if let Some(there) = at.and_then(|at| other.stands().nth(at)) {
                    rides(here, there);
                    rides(there, here);
                }
            }
            for (from, to) in [(self, other), (other, self)] {
                for (on_way, there) in from.boards_on_way(areas, to) {
                    rides(on_way, there);
                }
            }
        }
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
}

impl Ground<'_> {
    /// Proposes the moves from `rest` to the world, out over the edges of its floors.
    pub(crate) fn leaves(&self, rest: &Rest, motion: &Motion, found: &mut Proposed) {
        for (id, floor) in rest.places() {
            for edge in self.areas.edges_of(floor) {
                self.step_out(id, &edge, found);
                self.leaps(self.areas.landings(), id, &edge, motion, found);
            }
        }
    }

    /// Proposes the moves between the world and `rest`, out over the edges of its floors and of the
    /// world's floors near it.
    pub(crate) fn moves_by(&self, rest: &Rest, motion: &Motion, found: &mut Proposed) {
        self.leaves(rest, motion, found);
        let tops = Landings::of(self.areas, rest.places());
        let mut near = Proposed::default();
        for (id, floor) in self.areas.named_floors() {
            if !floor.corners.iter().any(|&corner| rest.is_by(corner, FAR)) {
                continue;
            }
            for edge in floor.edges() {
                if rest.is_by(edge.at, NEAR) {
                    self.step_out(id, &edge, &mut near);
                    self.leaps(&tops, id, &edge, motion, &mut near);
                }
            }
        }
        let is_onto = |mv: &Move| rest.places().any(|(id, _)| id == mv.to || id == mv.from);
        for mv in near.into_moves().into_iter().filter(is_onto) {
            found.add(mv);
        }
    }

    /// Proposes, for each walk off `rest` straight on to another floor, a jump that begins well
    /// before the edge, as the thing may be on its way out from under the player by then
    /// (NAV-5.11).
    pub(crate) fn jumps_off(&self, rest: &Rest, walks: &[Move], found: &mut Proposed) {
        for walk in walks.iter().filter(|mv| mv.travel == Travel::Walk) {
            let (way, _) = (walk.end - walk.start).with_z(0.0).normalize();
            let start = walk.start - way * EARLY;
            let is_on = |at: PlaceId| rest.places().any(|(place, _)| place == at);
            if is_on(walk.from) && !is_on(walk.to) && self.place_at(start) == Some(walk.from) {
                found.add(Move {
                    travel: Travel::Leap,
                    start,
                    ..*walk
                });
            }
        }
    }

    /// Proposes the moves from each of `one` and `two` to the other.
    pub(crate) fn moves_between(
        &self,
        one: &Rest,
        two: &Rest,
        motion: &Motion,
        found: &mut Proposed,
    ) {
        let mut near = Proposed::default();
        for (from, to) in [(one, two), (two, one)] {
            let tops = Landings::of(self.areas, to.places());
            for (id, floor) in from.places() {
                for edge in self
                    .areas
                    .edges_of(floor)
                    .iter()
                    .filter(|edge| to.is_by(edge.at, NEAR))
                {
                    self.step_out(id, edge, &mut near);
                    self.leaps(&tops, id, edge, motion, &mut near);
                }
            }
        }
        let is_thing = |id: PlaceId| {
            let mut places = one.places().chain(two.places());
            places.any(|(place, _)| place == id)
        };
        for mv in near.into_moves() {
            if is_thing(mv.from) && is_thing(mv.to) {
                found.add(mv);
            }
        }
    }
}

impl Scene<'_> {
    /// The moves off the thing `edict` from where it is now, though it moves, to the world, the
    /// shortest first (NAV-5.8). They start from a place that is no other's.
    pub(crate) fn ways_off(&self, edict: EdictNumber, motion: &Motion) -> Vec<Move> {
        let entities = self.world.entities();
        let thing = entities.iter().find(|entity| entity.number == edict);
        let shape = thing.and_then(|thing| {
            let model = thing.model.strip_prefix('*')?.parse::<usize>().ok()?;
            Some((model, thing.origin, self.areas.model(model)?))
        });
        let Some((model, origin, shape)) = shape else {
            return Vec::new();
        };
        let now = self.things.seen(self.areas, shape, edict, model, origin);
        let ground = Ground::new(self.areas, vec![&now]);
        let mut found = Proposed::default();
        ground.leaves(&now, motion, &mut found);
        let mut ways = found.into_moves();
        ways.sort_by(|a, b| a.across().total_cmp(&b.across()));
        ways
    }
}
