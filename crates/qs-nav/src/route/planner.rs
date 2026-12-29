// SPDX-License-Identifier: GPL-3.0-or-later

//! The search for the cheapest route to a place (NAV-4.21). Only the first move of a route is kept,
//! because the player plans again after each move.
//!
//! Implements NAV-4.21, NAV-4.7, NAV-4.12, NAV-4.17, NAV-4.20, NAV-6.9, NAV-6.21 and NAV-6.23.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::sync::Arc;
use std::time::Duration;

use qs_units::{Bounds, Vec3};

use crate::areas::water::Harm;
use crate::areas::{Location, PlaceId};
use crate::moving::scene::Scene;
use crate::moving::vitals::Vitals;
use crate::reachability::cost::{RIDE_COST, RUN_SPEED, running};
use crate::reachability::{Landing, Reachability, TravelType};
use crate::route::avoided::AvoidedReachabilities;
use crate::route::goals::GoalHistory;
use crate::route::known_reachabilities::{KnownReachabilities, ReachabilityId};

/// What an entity that has moved into the way adds to the cost, in milliseconds: the way round it,
/// or a try that fails.
const DETOUR_COST: u32 = 3000;
/// What going into slime adds. It is so much that the player goes there only when there is no other
/// way.
const SLIME_COST: u32 = 60_000;
/// What it adds to go where the player knows no way back from, as down into a pit (NAV-4.12), or to
/// a place that the player was trapped in before (NAV-6.23).
const TRAP_COST: u32 = 60_000;

/// A route, as a player keeps it: its first move, and the place that the player has set out for
/// (NAV-6.21). The first move may lead to another place that is on the way.
///
/// `goal_place` is `None` when the player goes to something that comes before every goal, such as a
/// key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Route {
    pub(crate) first: ReachabilityId,
    pub(crate) goal_place: Option<PlaceId>,
}

impl Route {
    /// The same way, but not toward a goal. The player goes there first and then on to the goal
    /// that it had before (NAV-6.22).
    pub(crate) const fn without_goal_place(self) -> Self {
        Self {
            goal_place: None,
            ..self
        }
    }
}

/// What a player does next at a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    /// It goes by this route.
    Follow(Route),
    /// It is where it wants to be.
    Arrived,
    /// Nothing leads on.
    NoRoute,
}

impl Choice {
    /// [`Choice::Follow`] when there is a route, or else [`Choice::NoRoute`].
    pub(crate) fn of(route: Option<Route>) -> Self {
        route.map_or(Self::NoRoute, Self::Follow)
    }
}

/// The most places that are a dead end together (NAV-4.20). More are a part of the level.
const MAX_DEAD_END_PLACES: usize = 32;

/// What a player is ready to go into (NAV-4.7, NAV-4.12, NAV-4.17). Each allows all that is before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Risk {
    /// Only places that the player can come back from.
    Return,
    /// Also places that the player knows no way back from, as the bottom of a pit.
    NoReturn,
    /// Also slime.
    Slime,
    /// Also lava.
    Lava,
}

/// The places from which a player can come back to the place `to` (NAV-4.12).
#[derive(Clone, Debug)]
struct ReturnPlaces {
    to: PlaceId,
    /// How many moves the player knew when these were worked out.
    reachability_count: usize,
    places: BTreeSet<PlaceId>,
}

impl Scene<'_> {
    /// Whether a player that makes `reach` now need not wait for an entity at the end. On a ride
    /// the player never waits there, nor on a move that sends it elsewhere.
    fn is_destination_ready(&self, reach: &Reachability) -> bool {
        reach.travel_type == TravelType::Elevator
            || reach.landing == Landing::Elsewhere
            || self.is_there(reach.to)
    }
}

/// What a player plans its routes by: the moves that it knows, those that failed it, and where it
/// wants to go.
#[derive(Clone, Debug)]
pub(crate) struct Planner {
    pub(crate) reachabilities: KnownReachabilities,
    pub(crate) avoided: AvoidedReachabilities,
    /// The places that the player has set out for (NAV-6.21, NAV-6.22).
    pub(crate) goals: GoalHistory,
    /// The point that the player is to stand at in the end.
    pub(crate) target: Option<Location>,
    return_places: Option<ReturnPlaces>,
    /// What keeps the player alive now, `None` before it has planned a move.
    pub(crate) vitals: Option<Vitals>,
    /// The places that the player was trapped in before it last started again (NAV-6.23).
    trapped_in: BTreeSet<PlaceId>,
}

impl Planner {
    /// The planner of a player that has just come into a level with the moves `reachabilities`.
    pub(crate) fn new(reachabilities: Arc<[Reachability]>) -> Self {
        Self {
            reachabilities: KnownReachabilities::of(reachabilities),
            avoided: AvoidedReachabilities::default(),
            goals: GoalHistory::default(),
            target: None,
            return_places: None,
            vitals: None,
            trapped_in: BTreeSet::new(),
        }
    }

    /// Notes the places that the player was trapped in, as it starts again. It goes there last from
    /// now on (NAV-6.23).
    pub(crate) fn note_trapped_in(&mut self, trapped_in: &BTreeSet<PlaceId>) {
        self.trapped_in.clone_from(trapped_in);
    }

    /// The cheapest route from `here` to a place for which `is_goal` is true (NAV-4.21). `None` when
    /// there is none. The route goes only through places for which `knows` is true.
    ///
    /// The player may be on its way to one such place already. Then it goes on to that place, and
    /// takes in a nearer one only when that is on the way (NAV-6.21).
    pub(crate) fn route(
        &self,
        scene: &Scene<'_>,
        here: Location,
        risk: Risk,
        is_goal: impl Fn(Location) -> bool,
        knows: impl Fn(PlaceId) -> bool,
    ) -> Option<Route> {
        let quickest = |from, is_end: &dyn Fn(Location) -> bool| {
            let mut found = None;
            self.search(
                scene,
                from,
                risk,
                self.target,
                &knows,
                |there, cost, first| {
                    found = first
                        .filter(|_| is_end(there))
                        .map(|first| (first, there, cost));
                    found.is_none()
                },
            );
            found
        };
        let (first, end, _) = quickest(here, &is_goal)?;
        let nearest = Route {
            first,
            goal_place: Some(end.place),
        };
        let Some(kept) = self.goals.place().filter(|&kept| kept != end.place) else {
            return Some(nearest);
        };
        let Some((first, _, left)) = quickest(here, &|there| there.place == kept && is_goal(there))
        else {
            return Some(nearest);
        };
        let on_from_there = quickest(end, &|there| there.place == kept);
        let is_on_the_way = on_from_there.is_some_and(|(_, _, cost)| cost <= left);
        Some(Route {
            first: if is_on_the_way { nearest.first } else { first },
            goal_place: Some(kept),
        })
    }

    /// How far each place is from `here` for a player that `knows` the places between, and the
    /// point at which the player comes to the place (NAV-6.9). The distance is what the player
    /// would run in the time.
    pub(crate) fn lengths(
        &self,
        scene: &Scene<'_>,
        here: Location,
        knows: impl Fn(PlaceId) -> bool,
    ) -> BTreeMap<PlaceId, (f32, Vec3)> {
        let mut lengths = BTreeMap::new();
        self.search(scene, here, Risk::Slime, None, &knows, |there, cost, _| {
            if knows(there.place) || there.place == here.place {
                let seconds = Duration::from_millis(cost.into()).as_secs_f32();
                lengths.insert(there.place, (seconds * RUN_SPEED, there.point));
            }
            true
        });
        lengths
    }

    /// Visits the places round `here`, the cheapest to get to first, through places for which
    /// `knows` is true. This is Dijkstra's algorithm.
    ///
    /// `goes_on` gets each place with the point at which the player comes to it, the cost, and the
    /// first move of the way. The search stops when it returns false. The run over the last floor
    /// to `target` counts too. So where a doorway has the same floor on both sides, the player
    /// leaves it on the side of the target (NAV-4.21).
    fn search(
        &self,
        scene: &Scene<'_>,
        here: Location,
        risk: Risk,
        target: Option<Location>,
        knows: impl Fn(PlaceId) -> bool,
        mut goes_on: impl FnMut(Location, u32, Option<ReachabilityId>) -> bool,
    ) {
        let displaced = scene.displaced_bounds();
        let mut done = BTreeSet::new();
        // The places still to visit: the cost, the place, the last move of the way there, and the
        // first.
        let mut left =
            BinaryHeap::from([(Reverse(0_u32), here.place, None::<ReachabilityId>, None)]);
        while let Some((Reverse(cost), place, last, first)) = left.pop() {
            if !done.insert(place) {
                continue;
            }
            let last = last.and_then(|id| self.reachabilities.get(id));
            let at = last.map_or(here.point, |reach| match reach.landing {
                Landing::Destination => reach.end,
                Landing::Elsewhere => scene.middle_of(place).unwrap_or(reach.end),
            });
            let at = Location { place, point: at };
            if !goes_on(at, cost, first) {
                return;
            }
            if !knows(place) && place != here.place {
                continue;
            }
            for id in self.reachabilities.from(place) {
                let Some(reach) = self.reachabilities.get(id) else {
                    continue;
                };
                if done.contains(&reach.to) || !self.is_usable(scene, id, reach, risk) {
                    continue;
                }
                let is_soon_crushed = |at| self.is_about_to_be_crushed(scene, at);
                let goes_under = || is_soon_crushed(reach.start) || is_soon_crushed(reach.end);
                if goes_under() && !is_soon_crushed(at.point) {
                    continue;
                }
                if risk != Risk::Lava && self.runs_into_deadly_path(scene, at.point, reach.start) {
                    continue;
                }
                let run_to_target = target
                    .filter(|target| target.place == reach.to)
                    .map_or(0, |target| {
                        running((target.point - reach.end).with_z(0.0).length())
                    });
                let cost = cost
                    .saturating_add(self.cost_from(scene, at, id, reach, &displaced))
                    .saturating_add(run_to_target);
                left.push((Reverse(cost), reach.to, Some(id), first.or(Some(id))));
            }
        }
    }

    /// Whether a player that takes `risk` may make the move `reach` now. `id` is its number. The
    /// move is kept out when one of these is true:
    ///
    /// - It failed the player lately.
    /// - It goes on to an entity that is away and was never seen to come back.
    /// - It goes into slime, into lava, into the way of what would kill the player, or where the
    ///   player knows no way back from, and `risk` does not allow that.
    fn is_usable(
        &self,
        scene: &Scene<'_>,
        id: ReachabilityId,
        reach: &Reachability,
        risk: Risk,
    ) -> bool {
        let harms = (scene.harm(reach.from), scene.harm(reach.to));
        let into_lava = harms.1 == Harm::Kills && harms.0 != Harm::Kills;
        let into_slime = harms == (Harm::None, Harm::Hurts);
        !self.avoided.is_avoided(id, scene.world.time())
            && (scene.is_destination_ready(reach) || scene.may_return(reach.to))
            && (risk == Risk::Lava || !(into_lava || self.goes_into_a_deadly_path(scene, reach)))
            && (risk >= Risk::Slime || !into_slime)
            && (risk != Risk::Return || !self.is_one_way(reach.from, reach.to))
    }

    /// Whether a player that runs straight from `from` to `to` comes into the way of a moving entity
    /// that would kill it (NAV-4.16).
    pub(crate) fn runs_into_deadly_path(&self, scene: &Scene<'_>, from: Vec3, to: Vec3) -> bool {
        self.vitals
            .is_some_and(|vitals| scene.runs_into_deadly_path(from, to, vitals))
    }

    /// Whether an entity that moves now is about to crush the player at `at` (NAV-4.19).
    pub(crate) fn is_about_to_be_crushed(&self, scene: &Scene<'_>, at: Vec3) -> bool {
        self.vitals
            .is_some_and(|vitals| scene.is_about_to_be_crushed(at, vitals))
    }

    /// Whether the move `reach` ends in the way of a moving entity that would kill the player, and
    /// does not begin there (NAV-4.16).
    fn goes_into_a_deadly_path(&self, scene: &Scene<'_>, reach: &Reachability) -> bool {
        self.vitals.is_some_and(|vitals| {
            scene.is_in_deadly_path(reach.end, vitals)
                && !scene.is_in_deadly_path(reach.start, vitals)
        })
    }

    /// What it costs a player at `at` to run to the start of the move `reach` and make it, in
    /// milliseconds (NAV-4.21). `id` is the move's number. `displaced` has the boxes of the entities
    /// that have moved somewhere else.
    fn cost_from(
        &self,
        scene: &Scene<'_>,
        at: Location,
        id: ReachabilityId,
        reach: &Reachability,
        displaced: &[Bounds],
    ) -> u32 {
        let run = Reachability {
            start: at.point,
            end: reach.start,
            travel_type: TravelType::Walk,
            ..*reach
        };
        let wait = if scene.is_destination_ready(reach) {
            0
        } else {
            RIDE_COST
        };
        let is_blocked = displaced
            .iter()
            .any(|&bounds| run.passes_through(bounds) || reach.passes_through(bounds));
        let detour = if is_blocked { DETOUR_COST } else { 0 };
        let slime = match (scene.harm(reach.from), scene.harm(reach.to)) {
            (Harm::None, Harm::Hurts) => SLIME_COST,
            _ => 0,
        };
        let is_trap =
            self.is_one_way(reach.from, reach.to) || self.leads_into_a_trap(reach.from, reach.to);
        let trap = if is_trap { TRAP_COST } else { 0 };
        running(run.across())
            .saturating_add(reach.travel_cost())
            .saturating_add(wait)
            .saturating_add(detour)
            .saturating_add(self.avoided.failure_cost(id, reach.to))
            .saturating_add(slime)
            .saturating_add(trap)
    }

    /// What a player does that no route leads on for from `here` (NAV-4.7). When only lava is in
    /// the way, it goes through the lava. [`Choice::Arrived`] when a way without lava leads
    /// somewhere, or when nothing does.
    pub(crate) fn route_through_lava(&self, scene: &Scene<'_>, here: Location) -> Choice {
        let to_dry = |place| place != here.place && scene.harm(place) != Harm::Kills;
        let to_any = |place| place != here.place;
        let route = |risk, is_goal: &dyn Fn(PlaceId) -> bool| {
            let mut found = None;
            self.search(
                scene,
                here,
                risk,
                None,
                |_| true,
                |there, _, first| {
                    found = first.filter(|_| is_goal(there.place)).map(|first| Route {
                        first,
                        goal_place: None,
                    });
                    found.is_none()
                },
            );
            found
        };
        // The moves without lava have had their turn already.
        if route(Risk::Slime, &to_any).is_some() {
            return Choice::Arrived;
        }
        let route = route(Risk::Lava, &to_dry).or_else(|| route(Risk::Lava, &to_any));
        route.map_or(Choice::Arrived, Choice::Follow)
    }

    /// Works out the places from which the player can come back to `here`, unless that is done
    /// (NAV-4.12).
    pub(crate) fn note_return_places(&mut self, here: PlaceId) {
        let known = self.return_places.as_ref();
        if known.is_some_and(|known| {
            known.to == here && known.reachability_count == self.reachabilities.len()
        }) {
            return;
        }
        self.return_places = Some(ReturnPlaces {
            to: here,
            reachability_count: self.reachabilities.len(),
            places: self.reachabilities.sources_of(here),
        });
    }

    /// Whether a player that goes from `place` to `to` goes where it knows no way back from.
    fn is_one_way(&self, place: PlaceId, to: PlaceId) -> bool {
        self.return_places
            .as_ref()
            .is_some_and(|returns| returns.places.contains(&place) && !returns.places.contains(&to))
    }

    /// Whether only lava leads on from `place`, and the player knows no way back from there to
    /// `here` (NAV-4.20).
    pub(crate) fn is_dead_end(&self, scene: &Scene<'_>, here: PlaceId, place: PlaceId) -> bool {
        if !self.is_one_way(here, place) {
            return false;
        }
        let mut found = BTreeSet::from([place]);
        let mut left = vec![place];
        let mut is_by_lava = false;
        while let Some(at) = left.pop() {
            let moves = self.reachabilities.from(at);
            for to in moves.filter_map(|id| Some(self.reachabilities.get(id)?.to)) {
                if scene.harm(to) == Harm::Kills {
                    is_by_lava = true;
                } else if found.insert(to) {
                    left.push(to);
                }
            }
            if found.len() > MAX_DEAD_END_PLACES {
                return false;
            }
        }
        is_by_lava
    }

    /// Whether a player that goes from `place` to `to` goes where it was trapped before.
    pub(crate) fn leads_into_a_trap(&self, place: PlaceId, to: PlaceId) -> bool {
        self.trapped_in.contains(&to) && !self.trapped_in.contains(&place)
    }

    /// The number of the run over the floor `place` to the point `to`, when such a run has failed
    /// before.
    pub(crate) fn failed_floor_run(&self, place: PlaceId, to: Vec3) -> Option<ReachabilityId> {
        self.reachabilities.from(place).find(|&id| {
            let reach = self.reachabilities.get(id);
            reach.is_some_and(|reach| reach.to == place && reach.end == to)
        })
    }

    /// Whether the run from `here` to `to` over the same floor is avoided now. It is when it goes
    /// into the way of what would kill the player (NAV-4.16), or when what stopped the player last
    /// time is still between them (NAV-4.13).
    pub(crate) fn is_run_avoided(&self, scene: &Scene<'_>, here: Location, to: Vec3) -> bool {
        if self.runs_into_deadly_path(scene, here.point, to) {
            return true;
        }
        let Some(id) = self.failed_floor_run(here.place, to) else {
            return false;
        };
        let Some((reach, failed)) = self
            .reachabilities
            .get(id)
            .zip(self.avoided.avoided.get(&id))
        else {
            return false;
        };
        let run = Reachability {
            start: here.point,
            ..*reach
        };
        failed.avoid_until > scene.world.time() && failed.still_blocks(&run, scene)
    }
}
