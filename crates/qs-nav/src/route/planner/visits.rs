// SPDX-License-Identifier: GPL-3.0-or-later

//! The places round a player in the order of what it costs to come to them (NAV-4.21).
//!
//! Implements NAV-4.21 and NAV-4.25.

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};

use crate::areas::{Location, PlaceId};
use crate::moving::scene::{Displaced, Scene};
use crate::reachability::Landing;
use crate::reachability::cost::running;
use crate::route::known_reachabilities::ReachabilityId;
use crate::route::planner::{Planner, Risk};

/// A place that a player can come to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Visit {
    /// The place, and the point at which the player comes to it.
    pub(super) at: Location,
    /// What the way there costs, in milliseconds.
    pub(super) cost: u32,
    /// The first move of the way there. `None` for where the player is.
    pub(super) first: Option<ReachabilityId>,
}

/// What is left to visit: the cost, the place, the last move of the way there, and the first.
type Unvisited = (
    Reverse<u32>,
    PlaceId,
    Option<ReachabilityId>,
    Option<ReachabilityId>,
);

/// The places round a player, the cheapest to get to first, by Dijkstra's algorithm. They are worked
/// out only as far as someone asks for them, and are kept for whoever asks next.
///
/// The run over the last floor to the player's target counts too. So where a doorway has the same
/// floor on both sides, the player leaves it on the side of the target (NAV-4.21).
pub(crate) struct Visits<'a> {
    planner: &'a Planner,
    scene: Scene<'a>,
    here: Location,
    risk: Risk,
    target: Option<Location>,
    /// The search goes on only from places for which this is true.
    knows: &'a dyn Fn(PlaceId) -> bool,
    /// The entities that have moved somewhere else.
    displaced: Vec<Displaced<'a>>,
    done: BTreeSet<PlaceId>,
    left: BinaryHeap<Unvisited>,
    visited: Vec<Visit>,
}

impl Planner {
    /// The places round `here`, for a player that takes `risk` and goes on only from places for
    /// which `knows` is true.
    pub(crate) fn visits<'a>(
        &'a self,
        scene: &Scene<'a>,
        here: Location,
        risk: Risk,
        target: Option<Location>,
        knows: &'a dyn Fn(PlaceId) -> bool,
    ) -> Visits<'a> {
        Visits {
            planner: self,
            scene: *scene,
            here,
            risk,
            target,
            knows,
            displaced: scene.displaced_entities(),
            done: BTreeSet::new(),
            left: BinaryHeap::from([(Reverse(0), here.place, None, None)]),
            visited: Vec::new(),
        }
    }
}

impl Visits<'_> {
    /// The places round `start`, for the same player.
    pub(super) fn from(&self, start: Location) -> Self {
        self.planner
            .visits(&self.scene, start, self.risk, self.target, self.knows)
    }

    /// The first place, other than where the player is, for which `is_wanted` is true.
    pub(super) fn nearest(&mut self, is_wanted: impl Fn(Location) -> bool) -> Option<Visit> {
        let is_found = |visit: &Visit| visit.first.is_some() && is_wanted(visit.at);
        let known = self.visited.iter().copied().find(is_found);
        known.or_else(|| self.find(is_found))
    }

    /// Adds the places that the moves from `from` lead to.
    fn go_on_from(&mut self, Visit { at, cost, first }: Visit) {
        let (planner, scene) = (self.planner, &self.scene);
        let is_soon_crushed = |at| planner.is_about_to_be_crushed(scene, at);
        for id in planner.reachabilities.from(at.place) {
            let Some(reach) = planner.reachabilities.get(id) else {
                continue;
            };
            if self.done.contains(&reach.to) || !planner.is_usable(scene, id, reach, self.risk) {
                continue;
            }
            let end = Location {
                place: reach.to,
                point: reach.end,
            };
            if scene.ends_inside(end, &self.displaced) {
                continue;
            }
            let goes_under = || is_soon_crushed(reach.start) || is_soon_crushed(reach.end);
            if goes_under() && !is_soon_crushed(at.point) {
                continue;
            }
            if self.risk != Risk::Lava
                && planner.runs_into_deadly_path(scene, at.point, reach.start)
            {
                continue;
            }
            let run_to_target = self
                .target
                .filter(|target| target.place == reach.to)
                .map_or(0, |target| {
                    running((target.point - reach.end).with_z(0.0).length())
                });
            let cost = cost
                .saturating_add(planner.cost_from(scene, at, id, reach, &self.displaced))
                .saturating_add(run_to_target);
            self.left
                .push((Reverse(cost), reach.to, Some(id), first.or(Some(id))));
        }
    }
}

impl Iterator for Visits<'_> {
    type Item = Visit;

    /// The next place that has not been worked out yet.
    fn next(&mut self) -> Option<Visit> {
        while let Some((Reverse(cost), place, last, first)) = self.left.pop() {
            if !self.done.insert(place) {
                continue;
            }
            let last = last.and_then(|id| self.planner.reachabilities.get(id));
            let point = last.map_or(self.here.point, |reach| match reach.landing {
                Landing::Destination => reach.end,
                Landing::Elsewhere => self.scene.middle_of(place).unwrap_or(reach.end),
            });
            let visit = Visit {
                at: Location { place, point },
                cost,
                first,
            };
            self.visited.push(visit);
            if (self.knows)(place) || place == self.here.place {
                self.go_on_from(visit);
            }
            return Some(visit);
        }
        None
    }
}
