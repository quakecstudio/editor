// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves on to an entity that moves, off it and by riding on it (NAV-5.4, NAV-5.8 to NAV-5.12).
//!
//! Implements NAV-5.4, NAV-5.8, NAV-5.10, NAV-5.11 and NAV-5.12.

use qs_sim::{EdictNumber, Motion};
use qs_units::Vec3;

use crate::areas::landings::Landings;
use crate::areas::{Areas, PlaceId};
use crate::moving::ground::Ground;
use crate::moving::rests::{LANDING_DISTANCE, MovingEntities, NewRests, Rest};
use crate::moving::scene::{PATH_POINT_SPACING, Scene};
use crate::reachability::proposed::Proposed;
use crate::reachability::{Landing, Reachability, TravelType};

/// How far across from an entity a floor has a corner that may have an edge as near as that.
const MAX_EDGE_DISTANCE: f64 = 1500.0;
/// How far before its edge, in units, a player jumps off an entity that may be on its way out from
/// under it: as far as a running jump goes with a player's box still on the edge at each end.
const JUMP_OFF_DISTANCE: f32 = 224.0;

impl MovingEntities {
    /// The moves that come of what the player has just `seen` (NAV-5.4).
    pub(crate) fn reachabilities_of_news(
        &self,
        areas: &Areas,
        motion: &Motion,
        seen: &NewRests,
    ) -> Vec<Reachability> {
        let mut found = Proposed::default();
        if let Some((before, [rest, ..])) = seen.rest.and_then(|n| self.rests.split_at_checked(n)) {
            rest.propose(areas, motion, before, &mut found);
        }
        for &[one, two] in &seen.together {
            if let Some((one, two)) = self.rests.get(one).zip(self.rests.get(two)) {
                Ground::new(areas, vec![one, two])
                    .propose_between_rests(one, two, motion, &mut found);
            }
        }
        found.into_reachabilities()
    }
}

impl Rest {
    /// Proposes the moves on to the entity at this rest and off it, as the world's are proposed,
    /// and the rides between this rest and those of the same entity that the player saw `before`.
    fn propose(&self, areas: &Areas, motion: &Motion, before: &[Self], found: &mut Proposed) {
        let alone = Ground::new(areas, vec![self]);
        let mut by = Proposed::default();
        alone.propose_world_connections(self, motion, &mut by);
        let by = by.into_reachabilities();
        alone.propose_jumps_off(self, &by, found);
        for reach in by {
            found.add(reach);
        }
        for other in before.iter().filter(|other| other.entity == self.entity) {
            let mut rides = |(from, start), (to, end)| {
                found.add(Reachability {
                    from,
                    to,
                    travel_type: TravelType::Elevator,
                    start,
                    end,
                    takeoff: 0.0,
                    landing: Landing::Destination,
                });
            };
            for (here, n) in self.stand_points().zip(&self.floor_numbers) {
                let at = other.floor_numbers.iter().position(|number| number == n);
                if let Some(there) = at.and_then(|at| other.stand_points().nth(at)) {
                    rides(here, there);
                    rides(there, here);
                }
            }
            for (from, to) in [(self, other), (other, self)] {
                for (on_way, there) in from.boarding_points(areas, to) {
                    rides(on_way, there);
                }
            }
        }
    }

    /// Where a player gets on it as it goes from this rest, at which no player stands on it, to
    /// `to`: the first point of the way of each floor where one is at a place, each with where it
    /// gets off (NAV-5.10).
    fn boarding_points<'a>(
        &'a self,
        areas: &'a Areas,
        to: &'a Self,
    ) -> impl Iterator<Item = ((PlaceId, Vec3), (PlaceId, Vec3))> + 'a {
        let dry = to.floor_numbers.iter().copied().zip(to.stand_points());
        dry.filter(|(n, _)| !self.floor_numbers.contains(n))
            .filter_map(move |(_, (place, end))| {
                let way = to.origin - self.origin;
                let step = way * (PATH_POINT_SPACING / way.length());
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
    pub(crate) fn propose_departures(&self, rest: &Rest, motion: &Motion, found: &mut Proposed) {
        for (id, floor) in rest.places() {
            for edge in self.areas.edges_of(floor) {
                self.propose_over_edge(id, &edge, found);
                self.leaps(self.areas.landings(), id, &edge, motion, found);
            }
        }
    }

    /// Proposes the moves between the world and `rest`, out over the edges of its floors and of the
    /// world's floors near it.
    pub(crate) fn propose_world_connections(
        &self,
        rest: &Rest,
        motion: &Motion,
        found: &mut Proposed,
    ) {
        self.propose_departures(rest, motion, found);
        let tops = Landings::of(self.areas, rest.places());
        let mut near = Proposed::default();
        for (id, floor) in self.areas.named_floors() {
            if !floor
                .corners
                .iter()
                .any(|&corner| rest.is_near(corner, MAX_EDGE_DISTANCE))
            {
                continue;
            }
            for edge in floor.edges() {
                if rest.is_near(edge.point, LANDING_DISTANCE) {
                    self.propose_over_edge(id, &edge, &mut near);
                    self.leaps(&tops, id, &edge, motion, &mut near);
                }
            }
        }
        let is_onto = |reach: &Reachability| {
            rest.places()
                .any(|(id, _)| id == reach.to || id == reach.from)
        };
        for reach in near.into_reachabilities().into_iter().filter(is_onto) {
            found.add(reach);
        }
    }

    /// Proposes, for each walk off `rest` straight on to another floor, a jump that begins well
    /// before the edge, as the entity may be on its way out from under the player by then
    /// (NAV-5.11).
    pub(crate) fn propose_jumps_off(
        &self,
        rest: &Rest,
        walks: &[Reachability],
        found: &mut Proposed,
    ) {
        for walk in walks
            .iter()
            .filter(|reach| reach.travel_type == TravelType::Walk)
        {
            let (way, _) = (walk.end - walk.start).with_z(0.0).normalize();
            let start = walk.start - way * JUMP_OFF_DISTANCE;
            let is_on = |at: PlaceId| rest.places().any(|(place, _)| place == at);
            if is_on(walk.from) && !is_on(walk.to) && self.place_at(start) == Some(walk.from) {
                found.add(Reachability {
                    travel_type: TravelType::Leap,
                    start,
                    ..*walk
                });
            }
        }
    }

    /// Proposes the moves from each of `one` and `two` to the other.
    pub(crate) fn propose_between_rests(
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
                    .filter(|edge| to.is_near(edge.point, LANDING_DISTANCE))
                {
                    self.propose_over_edge(id, edge, &mut near);
                    self.leaps(&tops, id, edge, motion, &mut near);
                }
            }
        }
        let is_entity = |id: PlaceId| {
            let mut places = one.places().chain(two.places());
            places.any(|(place, _)| place == id)
        };
        for reach in near.into_reachabilities() {
            if is_entity(reach.from) && is_entity(reach.to) {
                found.add(reach);
            }
        }
    }
}

impl Scene<'_> {
    /// The moves off the entity `edict` from where it is now, though it moves, to the world, the
    /// shortest first (NAV-5.8). They start from a place that is no other's.
    pub(crate) fn departures_now(&self, edict: EdictNumber, motion: &Motion) -> Vec<Reachability> {
        let entities = self.world.entities();
        let entity = entities.iter().find(|entity| entity.number == edict);
        let shape = entity.and_then(|entity| {
            let model = entity.model.strip_prefix('*')?.parse::<usize>().ok()?;
            Some((model, entity.origin, self.areas.model(model)?))
        });
        let Some((model, origin, shape)) = shape else {
            return Vec::new();
        };
        let now = self
            .entities
            .new_rest(self.areas, shape, edict, model, origin);
        let ground = Ground::new(self.areas, vec![&now]);
        let mut found = Proposed::default();
        ground.propose_departures(&now, motion, &mut found);
        let mut ways = found.into_reachabilities();
        ways.sort_by(|a, b| a.across().total_cmp(&b.across()));
        ways
    }
}
