// SPDX-License-Identifier: GPL-3.0-or-later

//! What a player plans a route by, and the quickest route to a place (NAV-4.2). The route is the
//! first of its moves: the player plans again from where that takes it.
//!
//! Implements NAV-4.2, NAV-4.7, NAV-4.12, NAV-6.9, NAV-6.21 and NAV-6.23.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::sync::Arc;
use std::time::Duration;

use qs_units::{Bounds, Vec3};

use crate::areas::water::Harm;
use crate::areas::{Location, PlaceId};
use crate::moving::scene::Scene;
use crate::reachability::cost::{RIDE_COST, RUN_SPEED, running};
use crate::reachability::{Landing, Reachability, TravelType};
use crate::route::avoided::AvoidedReachabilities;
use crate::route::goals::GoalHistory;
use crate::route::known_reachabilities::{KnownReachabilities, ReachabilityId};

/// What a run that something which has moved there stands across adds to the cost of a way, in
/// milliseconds: the way round it, or a try in vain.
const DETOUR_COST: u32 = 3000;
/// The same for going into slime, so much that a player does it when it has nowhere else to go.
const SLIME_COST: u32 = 60_000;
/// The same for going where the player knows no way back from, as down into a pit (NAV-4.12), and
/// into a place that it was trapped in before (NAV-6.23).
const TRAP_COST: u32 = 60_000;

/// A route: the first of its moves, by its place among those the player goes by, and where the
/// player has set out for, to which it goes on when it goes elsewhere first (NAV-6.21). `None` when
/// it goes to what comes before all that it sets out for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Route {
    pub(crate) first: ReachabilityId,
    pub(crate) goal_place: Option<PlaceId>,
}

impl Route {
    /// The same way, to what comes before all that the player sets out for: it goes there first,
    /// and then on to what it had set out for (NAV-6.22).
    pub(crate) const fn without_goal_place(self) -> Self {
        Self {
            goal_place: None,
            ..self
        }
    }
}

/// Where a player goes on to from a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    /// Along a route.
    Follow(Route),
    /// It is where it wants to be.
    Arrived,
    /// It has no way on.
    NoRoute,
}

impl Choice {
    /// Along `route`, when there is one.
    pub(crate) fn of(route: Option<Route>) -> Self {
        route.map_or(Self::NoRoute, Self::Follow)
    }
}

/// What a player goes into on its way (NAV-4.7, NAV-4.12), each with all before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Risk {
    /// Only places that it can come back from.
    Return,
    /// Places that it knows no way back from, as the bottom of a pit, when no other is left.
    NoReturn,
    /// Lava.
    Lava,
}

/// The places that a player can come back to one from, by the moves that it knew then (NAV-4.12).
#[derive(Clone, Debug)]
struct ReturnPlaces {
    to: PlaceId,
    /// How many moves it knew.
    reachability_count: usize,
    places: BTreeSet<PlaceId>,
}

impl Scene<'_> {
    /// Whether a player that makes `reach` now need not wait for an entity at the end. It never
    /// waits there for a ride, nor where something sends it.
    fn is_destination_ready(&self, reach: &Reachability) -> bool {
        reach.travel_type == TravelType::Elevator
            || reach.landing == Landing::Elsewhere
            || self.is_there(reach.to)
    }
}

/// What a player plans its routes by: the moves that it knows, those that have failed it, and where
/// it means to go.
#[derive(Clone, Debug)]
pub(crate) struct Planner {
    pub(crate) reachabilities: KnownReachabilities,
    pub(crate) avoided: AvoidedReachabilities,
    /// Where it has set out for (NAV-6.21, NAV-6.22).
    pub(crate) goals: GoalHistory,
    /// Where it goes to stand, and the place of that.
    pub(crate) target: Option<Location>,
    return_places: Option<ReturnPlaces>,
    /// The places that it was trapped in before it last began again (NAV-6.23).
    trapped_in: BTreeSet<PlaceId>,
}

impl Planner {
    /// That of a player that has just come into a level with `moves`.
    pub(crate) fn new(reachabilities: Arc<[Reachability]>) -> Self {
        Self {
            reachabilities: KnownReachabilities::of(reachabilities),
            avoided: AvoidedReachabilities::default(),
            goals: GoalHistory::default(),
            target: None,
            return_places: None,
            trapped_in: BTreeSet::new(),
        }
    }

    /// The player begins again, and leaves the places that it was `trapped_in` for last (NAV-6.23).
    pub(crate) fn note_trapped_in(&mut self, trapped_in: &BTreeSet<PlaceId>) {
        self.trapped_in.clone_from(trapped_in);
    }

    /// The quickest route from `here` to a place that `is_goal`, `None` when there is none
    /// (NAV-4.2). It goes only through places that the player `knows`. When the player has set out
    /// for another such place, it goes there, and to the nearest first only when that is on its way
    /// (NAV-6.21).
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

    /// How long the way from `here` to each place that the player `knows` is, in the units that it
    /// runs in the time, and where it comes to the place (NAV-6.9).
    pub(crate) fn lengths(
        &self,
        scene: &Scene<'_>,
        here: Location,
        knows: impl Fn(PlaceId) -> bool,
    ) -> BTreeMap<PlaceId, (f32, Vec3)> {
        let mut lengths = BTreeMap::new();
        self.search(
            scene,
            here,
            Risk::NoReturn,
            None,
            &knows,
            |there, cost, _| {
                if knows(there.place) || there.place == here.place {
                    let seconds = Duration::from_millis(cost.into()).as_secs_f32();
                    lengths.insert(there.place, (seconds * RUN_SPEED, there.point));
                }
                true
            },
        );
        lengths
    }

    /// Goes on from `here` to one place after another, the nearest first, through those that the
    /// player `knows`, while `goes_on` with where it comes to the place, its cost and the first
    /// move of the way. When it goes to stand somewhere, the run there over the last floor counts,
    /// so that it leaves a doorway on the far side when the floor on both sides is one place
    /// (NAV-4.2).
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
        // Each place still to go on from, with the last move of the way there and the first.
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

    /// Whether a route may go by the move `id` now, which is `reach`, for a player that takes
    /// `risk`. These keep a move out:
    ///
    /// - it has failed the player lately;
    /// - it goes on to an entity that is away and was never seen to come back;
    /// - it goes into lava, or where the player knows no way back from, and `risk` does not go so
    ///   far.
    fn is_usable(
        &self,
        scene: &Scene<'_>,
        id: ReachabilityId,
        reach: &Reachability,
        risk: Risk,
    ) -> bool {
        let into_lava =
            scene.harm(reach.to) == Harm::Kills && scene.harm(reach.from) != Harm::Kills;
        !self.avoided.is_avoided(id, scene.world.time())
            && (scene.is_destination_ready(reach) || scene.may_return(reach.to))
            && (risk == Risk::Lava || !into_lava)
            && (risk != Risk::Return || !self.is_one_way(reach.from, reach.to))
    }

    /// What it costs a player at `at` to run to the start of the move `id`, which is `reach`, and
    /// to make it (NAV-4.2). `displaced` has the boxes of the entities that have moved into the way.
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

    /// The way of a player that no route leads on for from `here` but through lava (NAV-4.7):
    /// [`Choice::Arrived`] when another does, or none does.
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
        // It has tried the ways back to a place already.
        if route(Risk::NoReturn, &to_any).is_some() {
            return Choice::Arrived;
        }
        let route = route(Risk::Lava, &to_dry).or_else(|| route(Risk::Lava, &to_any));
        route.map_or(Choice::Arrived, Choice::Follow)
    }

    /// Finds the places that `here` can be come back to from, unless it knows them (NAV-4.12).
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

    /// Whether a player that goes from `place` to `to` knows no way back.
    fn is_one_way(&self, place: PlaceId, to: PlaceId) -> bool {
        self.return_places
            .as_ref()
            .is_some_and(|returns| returns.places.contains(&place) && !returns.places.contains(&to))
    }

    /// Whether a player that goes from `place` to `to` comes to where it was trapped before.
    pub(crate) fn leads_into_a_trap(&self, place: PlaceId, to: PlaceId) -> bool {
        self.trapped_in.contains(&to) && !self.trapped_in.contains(&place)
    }

    /// The run over the floor `place` to `to` that has failed the player, by its number among the
    /// moves.
    pub(crate) fn failed_floor_run(&self, place: PlaceId, to: Vec3) -> Option<ReachabilityId> {
        self.reachabilities.from(place).find(|&id| {
            let reach = self.reachabilities.get(id);
            reach.is_some_and(|reach| reach.to == place && reach.end == to)
        })
    }

    /// Whether the run to `to` over the floor that a player at `here` is on has failed it and is
    /// kept out of its way now, as what stopped it then is between them (NAV-4.13).
    pub(crate) fn is_run_avoided(&self, scene: &Scene<'_>, here: Location, to: Vec3) -> bool {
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
