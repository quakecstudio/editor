// SPDX-License-Identifier: GPL-3.0-or-later

//! What a player plans a route by, and the quickest route to a place (NAV-4.2). The route is the
//! first of its moves: the player plans again from where that takes it.
//!
//! Implements NAV-4.2, NAV-4.7, NAV-4.12, NAV-6.9 and NAV-6.21.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::sync::Arc;
use std::time::Duration;

use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::areas::water::Harm;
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
/// into a place that trapped it before (NAV-6.23).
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

/// Where a player is that a route is planned for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Location {
    pub(crate) place: PlaceId,
    pub(crate) point: Vec3,
}

/// What a player goes into on its way (NAV-4.7, NAV-4.12, NAV-6.23), each with all before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Risk {
    /// Only places that it can come back from.
    Return,
    /// Places that it knows no way back from, as the bottom of a pit, when no other is left.
    NoReturn,
    /// Places that trapped it before.
    Trap,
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

/// The places that trapped a player (NAV-6.23), each with the number of the trap that it is part
/// of.
#[derive(Clone, Debug, Default)]
struct Traps {
    /// Those that it could still go to where it had no way on, before it last began again.
    dead_ends: BTreeMap<PlaceId, u32>,
    /// Those that it can still go to since then, as it has no way on.
    current_dead_end: BTreeSet<PlaceId>,
    /// Those where the level killed it.
    deadly: BTreeMap<PlaceId, u32>,
    /// How many traps there are.
    count: u32,
}

impl Traps {
    /// Whether the player leaves `place` for last.
    fn has(&self, place: PlaceId) -> bool {
        self.dead_ends.contains_key(&place) || self.deadly.contains_key(&place)
    }

    /// Whether a player that goes from `place` to `to` comes into a trap that it is not in yet.
    fn is_entered(&self, place: PlaceId, to: PlaceId) -> bool {
        [&self.dead_ends, &self.deadly]
            .into_iter()
            .any(|traps| traps.contains_key(&to) && traps.get(&place) != traps.get(&to))
    }

    /// The next number of a trap.
    const fn next(&mut self) -> u32 {
        self.count = self.count.saturating_add(1);
        self.count
    }

    /// Makes `places` one trap of `traps`, numbered `trap`, with those there that share a place
    /// with it: the player goes about in all of them.
    fn join(traps: &mut BTreeMap<PlaceId, u32>, places: BTreeSet<PlaceId>, trap: u32) {
        let shared: BTreeSet<u32> = places
            .iter()
            .filter_map(|place| traps.get(place).copied())
            .collect();
        for was in traps.values_mut().filter(|was| shared.contains(was)) {
            *was = trap;
        }
        traps.extend(places.into_iter().map(|place| (place, trap)));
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
    pub(crate) target: Option<(PlaceId, Vec3)>,
    traps: Traps,
    return_places: Option<ReturnPlaces>,
}

impl Planner {
    /// That of a player that has just come into a level with `moves`.
    pub(crate) fn new(reachabilities: Arc<[Reachability]>) -> Self {
        Self {
            reachabilities: KnownReachabilities::of(reachabilities),
            avoided: AvoidedReachabilities::default(),
            goals: GoalHistory::default(),
            target: None,
            traps: Traps::default(),
            return_places: None,
        }
    }

    /// The player has no way on, and can still go to `places`. They count as a trap when it begins
    /// again before it has gone on (NAV-6.23).
    pub(crate) fn note_dead_end(&mut self, places: impl IntoIterator<Item = PlaceId>) {
        self.traps.current_dead_end = places.into_iter().collect();
    }

    /// The player is at `place`. At one that it had no way to it has found a way after all, or was
    /// taken there (NAV-6.23).
    pub(crate) fn note_position(&mut self, place: PlaceId) {
        if !self.traps.current_dead_end.contains(&place) {
            self.clear_dead_end();
        }
    }

    /// The player goes on after all, as to a foe that it goes back to (NAV-6.23).
    pub(crate) fn clear_dead_end(&mut self) {
        self.traps.current_dead_end.clear();
    }

    /// The level killed the player at a place that does no harm of itself, or as it was on its way
    /// to one (NAV-6.23).
    pub(crate) fn note_deadly_place(&mut self, place: PlaceId) {
        self.note_killed_in(BTreeSet::from([place]));
    }

    /// The level killed the player in slime at `died`: the whole of that pool is a trap, and not
    /// the part of it alone (NAV-6.23). A floor that is only partly in the slime is no part of it,
    /// and may lie by other pools too.
    pub(crate) fn note_deadly_pool(&mut self, scene: &Scene<'_>, died: Location) {
        let mut pool = BTreeSet::from([died.place]);
        let mut left = vec![died.place];
        while let Some(part) = left.pop() {
            let is_slime = scene.harm(part) == Harm::Hurts;
            for reach in self
                .reachabilities
                .from(part)
                .filter_map(|way| self.reachabilities.get(way))
            {
                let stays_in = match reach.travel_type {
                    TravelType::Leap | TravelType::Elevator => false,
                    TravelType::Walk
                    | TravelType::BarrierJump
                    | TravelType::WalkOffLedge
                    | TravelType::Swim
                    | TravelType::WaterJump => {
                        is_slime || scene.areas.hurts_between(died.point, reach.start)
                    }
                };
                if stays_in && scene.harm(reach.to) == Harm::Hurts && pool.insert(reach.to) {
                    left.push(reach.to);
                }
            }
        }
        pool.retain(|&part| scene.harm(part) == Harm::Hurts);
        self.note_killed_in(pool);
    }

    fn note_killed_in(&mut self, places: BTreeSet<PlaceId>) {
        let trap = self.traps.next();
        Traps::join(&mut self.traps.deadly, places, trap);
    }

    /// Whether any place has trapped the player.
    pub(crate) fn has_traps(&self) -> bool {
        !self.traps.dead_ends.is_empty() || !self.traps.deadly.is_empty()
    }

    /// Whether a way that the player `knows` leads from `here` into a trap, to a place that it
    /// comes to in no other way (NAV-6.23).
    pub(crate) fn has_way_into_a_trap(
        &self,
        scene: &Scene<'_>,
        here: Location,
        knows: impl Fn(PlaceId) -> bool,
    ) -> bool {
        if !self.has_traps() {
            return false;
        }
        let mut outside = BTreeSet::new();
        self.search(
            scene,
            here,
            (Risk::NoReturn, None),
            &knows,
            |there, _, _| {
                outside.insert(there.place);
                true
            },
        );
        let mut found = false;
        self.search(scene, here, (Risk::Trap, None), &knows, |there, _, _| {
            found = !outside.contains(&there.place);
            !found
        });
        found
    }

    /// Whether `reach` takes the player into a trap that it is not in where that starts (NAV-6.23).
    pub(crate) fn enters_trap(&self, reach: &Reachability) -> bool {
        self.traps.is_entered(reach.from, reach.to)
    }

    /// Whether `place` has trapped the player.
    pub(crate) fn is_trap(&self, place: PlaceId) -> bool {
        self.traps.has(place)
    }

    /// The player begins again: gives the places where it has had no way on (NAV-6.12).
    pub(crate) fn note_death(&mut self) -> BTreeSet<PlaceId> {
        let now = std::mem::take(&mut self.traps.current_dead_end);
        let trap = self.traps.next();
        Traps::join(&mut self.traps.dead_ends, now, trap);
        self.goals.note_death();
        self.traps.dead_ends.keys().copied().collect()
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
                (risk, self.target),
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
    /// runs in the time, and where it comes to the place (NAV-6.9). It goes into no more than
    /// `risk`.
    pub(crate) fn lengths(
        &self,
        scene: &Scene<'_>,
        here: Location,
        risk: Risk,
        knows: impl Fn(PlaceId) -> bool,
    ) -> BTreeMap<PlaceId, (f32, Vec3)> {
        let mut lengths = BTreeMap::new();
        self.search(scene, here, (risk, None), &knows, |there, cost, _| {
            if knows(there.place) || there.place == here.place {
                let seconds = Duration::from_millis(cost.into()).as_secs_f32();
                lengths.insert(there.place, (seconds * RUN_SPEED, there.point));
            }
            true
        });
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
        (risk, stands): (Risk, Option<(PlaceId, Vec3)>),
        knows: impl Fn(PlaceId) -> bool,
        mut goes_on: impl FnMut(Location, u32, Option<ReachabilityId>) -> bool,
    ) {
        let now = scene.world.time();
        let moved_away = scene.displaced_bounds();
        let mut done = BTreeSet::new();
        // Each place still to go on from, with the last move of the way there and the first.
        let mut left =
            BinaryHeap::from([(Reverse(0_u32), here.place, None::<ReachabilityId>, None)]);
        while let Some((Reverse(cost), place, last, first)) = left.pop() {
            if !done.insert(place) {
                continue;
            }
            let last = last.and_then(|way| self.reachabilities.get(way));
            let at = last.map_or(here.point, |reach| match reach.landing {
                Landing::Destination => reach.end,
                Landing::Elsewhere => scene.middle_of(place).unwrap_or(reach.end),
            });
            if !goes_on(Location { place, point: at }, cost, first) {
                return;
            }
            if !knows(place) && place != here.place {
                continue;
            }
            for way in self.reachabilities.from(place) {
                let Some(reach) = self.reachabilities.get(way) else {
                    continue;
                };
                if done.contains(&reach.to) || self.avoided.is_avoided(way, now) {
                    continue;
                }
                let is_there = reach.travel_type == TravelType::Elevator
                    || reach.landing == Landing::Elsewhere
                    || scene.is_there(reach.to);
                if !is_there && !scene.may_return(reach.to) {
                    continue;
                }
                // One that is in a trap goes about in it.
                let trapped = match self.traps.is_entered(place, reach.to) {
                    true if risk < Risk::Trap => continue,
                    true => TRAP_COST,
                    false => 0,
                };
                let hurts = match (scene.harm(place), scene.harm(reach.to)) {
                    (Harm::None | Harm::Hurts, Harm::Kills) if risk < Risk::Lava => continue,
                    (Harm::None, Harm::Hurts) => SLIME_COST,
                    _ => 0,
                };
                let waits = if is_there { 0 } else { RIDE_COST };
                let traps = match self.is_one_way(place, reach.to) {
                    true if risk == Risk::Return => continue,
                    true => TRAP_COST,
                    false => 0,
                };
                let run = Reachability {
                    start: at,
                    end: reach.start,
                    travel_type: TravelType::Walk,
                    ..*reach
                };
                let is_blocked = moved_away
                    .iter()
                    .any(|&bounds| run.passes_through(bounds) || reach.passes_through(bounds));
                let goes_round = if is_blocked { DETOUR_COST } else { 0 };
                let runs_on = stands
                    .filter(|&(place, _)| place == reach.to)
                    .map_or(0, |(_, to)| running((to - reach.end).with_z(0.0).length()));
                let cost = cost
                    .saturating_add(runs_on)
                    .saturating_add(running((reach.start - at).with_z(0.0).length()))
                    .saturating_add(reach.travel_cost())
                    .saturating_add(waits)
                    .saturating_add(goes_round)
                    .saturating_add(self.avoided.failure_cost(way, reach.to))
                    .saturating_add(hurts)
                    .saturating_add(traps)
                    .saturating_add(trapped);
                left.push((Reverse(cost), reach.to, Some(way), first.or(Some(way))));
            }
        }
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
                (risk, None),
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
        if route(Risk::Trap, &to_any).is_some() {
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
    pub(crate) fn is_one_way(&self, place: PlaceId, to: PlaceId) -> bool {
        self.return_places
            .as_ref()
            .is_some_and(|returns| returns.places.contains(&place) && !returns.places.contains(&to))
    }

    /// The run over the floor `place` to `to` that has failed the player, by its number among the
    /// moves.
    pub(crate) fn failed_floor_run(&self, place: PlaceId, to: Vec3) -> Option<ReachabilityId> {
        self.reachabilities.from(place).find(|&way| {
            let reach = self.reachabilities.get(way);
            reach.is_some_and(|reach| reach.to == place && reach.end == to)
        })
    }

    /// Whether the run to `to` over the floor that a player at `here` is on has failed it and is
    /// kept out of its way now, as what stopped it then is between them (NAV-4.13).
    pub(crate) fn is_run_avoided(&self, scene: &Scene<'_>, here: Location, to: Vec3) -> bool {
        let Some(way) = self.failed_floor_run(here.place, to) else {
            return false;
        };
        let Some((reach, failed)) = self
            .reachabilities
            .get(way)
            .zip(self.avoided.avoided.get(&way))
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

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use super::*;

    // spec NAV-6.23: a player goes about in the trap that it is in, and into no other from there:
    // not into another where it had no way on, nor into a part of the same where the level killed
    // it
    #[test]
    fn a_player_in_one_trap_leaves_another_alone() {
        let [hall, room, island, pit] = [0, 1, 2, 3].map(|n| PlaceId::numbered(n).unwrap());
        let mut planner = Planner::new(Arc::from([]));
        assert!(!planner.has_traps());
        planner.note_dead_end([pit]);
        planner.note_death();
        assert!(planner.has_traps());
        planner.note_dead_end([hall, room, island]);
        planner.note_death();
        planner.note_deadly_place(island);
        let enters = |to| planner.traps.is_entered(hall, to);
        assert!(!enters(room));
        assert!(enters(island));
        assert!(enters(pit));
        assert!(!planner.traps.is_entered(island, hall));
        // A trap that shares the hall with the first is one with it.
        planner.note_dead_end([hall, pit]);
        planner.note_death();
        assert!(!planner.traps.is_entered(room, pit));
    }

    // spec NAV-6.23: a place without a way on is a trap once the player begins again, unless it
    // went on before, and one where the level killed it at once; the player leaves the items alone
    // of the first only
    #[test]
    fn only_a_place_with_no_way_on_keeps_a_player_from_its_items() {
        let [pit, killing, hall] = [0, 1, 2].map(|n| PlaceId::numbered(n).unwrap());
        let mut planner = Planner::new(Arc::from([]));
        planner.note_dead_end([hall]);
        planner.note_position(pit);
        assert!(planner.note_death().is_empty());
        planner.note_dead_end([pit]);
        planner.note_position(pit);
        planner.note_deadly_place(killing);
        assert!(!planner.traps.has(pit) && planner.traps.has(killing));
        assert_eq!(planner.note_death(), BTreeSet::from([pit]));
        assert!(planner.traps.has(pit) && planner.traps.has(killing));
    }
}
