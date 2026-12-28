// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves on to a moving entity, off it, and by riding on it (NAV-5.4, NAV-5.8 to NAV-5.12).
//!
//! Implements NAV-5.4, NAV-5.8, NAV-5.10, NAV-5.11 and NAV-5.12.

use qs_sim::{EdictNumber, Motion};

use crate::areas::landings::Landings;
use crate::areas::{Areas, Location, PlaceId};
use crate::moving::ground::Ground;
use crate::moving::rests::{LANDING_DISTANCE, MovingEntities, NewRests, Rest};
use crate::moving::scene::{PATH_POINT_SPACING, Scene};
use crate::reachability::proposed::Proposed;
use crate::reachability::{Reachability, TravelType};

/// A floor with no corner this near to an entity, across, is taken to have no edge near the entity
/// either.
const MAX_EDGE_DISTANCE: f64 = 1500.0;
/// How far before the edge of an entity a player may jump off, in units. The entity may be on its
/// way out from under the player. A running jump goes this far with the player's box on the edge at
/// each end.
const JUMP_OFF_DISTANCE: f32 = 224.0;

impl MovingEntities {
    /// The moves that follow from what the player has just `seen` (NAV-5.4).
    pub(crate) fn new_reachabilities(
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
    /// Proposes the moves on to the entity at this rest and off it, and the rides between this rest
    /// and those of the same entity among `before`, the rests that the player saw earlier.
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
            let mut ride = |from, to| {
                found.add(Reachability::new(TravelType::Elevator, from, to));
            };
            for (here, n) in self.stand_points().zip(&self.floor_numbers) {
                let at = other.floor_numbers.iter().position(|number| number == n);
                if let Some(there) = at.and_then(|at| other.stand_points().nth(at)) {
                    ride(here, there);
                    ride(there, here);
                }
            }
            for (from, to) in [(self, other), (other, self)] {
                for (boards, gets_off) in from.boarding_points(areas, to) {
                    ride(boards, gets_off);
                }
            }
        }
    }

    /// How a player gets on an entity that goes from this rest to `to`, where no player can stand
    /// on it at this rest (NAV-5.10).
    ///
    /// For each floor of the entity, the first point is taken along its path where a player on the
    /// floor is at a place. Each is given with the point where the player gets off.
    fn boarding_points<'a>(
        &'a self,
        areas: &'a Areas,
        to: &'a Self,
    ) -> impl Iterator<Item = (Location, Location)> + 'a {
        let dry = to.floor_numbers.iter().copied().zip(to.stand_points());
        dry.filter(|(n, _)| !self.floor_numbers.contains(n))
            .filter_map(move |(_, there)| {
                let end = there.point;
                let way = to.origin - self.origin;
                let step = way * (PATH_POINT_SPACING / way.length());
                let ways = std::iter::successors(Some(end - way), |&at| Some(at + step));
                let on_way = ways
                    .take_while(|&at| (end - at).dot(way) > 0.0)
                    .find_map(|at| {
                        areas.at(at)?;
                        let place = areas.place_at(at)?;
                        Some(Location { place, point: at })
                    });
                Some((on_way?, there))
            })
    }
}

impl Ground<'_> {
    /// Proposes the moves off `rest`, out over the edges of its floors, to the world.
    pub(crate) fn propose_departures(&self, rest: &Rest, motion: &Motion, found: &mut Proposed) {
        for (id, floor) in rest.places() {
            for edge in self.areas.edges_of(floor) {
                self.propose_over_edge(id, &edge, found);
                self.leaps(self.areas.landings(), id, &edge, motion, found);
            }
        }
    }

    /// Proposes the moves between the world and `rest`. They go out over the edges of the floors of
    /// `rest`, and of the world's floors near it.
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

    /// For each of `walks` that leads off `rest` to another floor, proposes a jump that begins well
    /// before the edge. By then the entity may be on its way out from under the player (NAV-5.11).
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

    /// Proposes the moves between the rests of two entities, both ways.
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
    /// The moves off the entity `edict` to the world, from where the entity is now even if it moves
    /// (NAV-5.8). The shortest come first. They start from a place that nothing else uses.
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
