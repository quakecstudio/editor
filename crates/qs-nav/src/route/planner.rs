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
use crate::moves::cost::{RIDE_COST, RUNS, running};
use crate::moves::{Lands, Move, Travel};
use crate::moving::scene::Scene;
use crate::route::failures::Failures;
use crate::route::goals::Goals;
use crate::route::known_moves::{KnownMoves, MoveId};

/// What a run that something which has moved there stands across adds to the cost of a way, in
/// milliseconds: the way round it, or a try in vain.
const ROUND_COST: u32 = 3000;
/// The same for going into slime, so much that a player does it when it has nowhere else to go.
const SLIME_COST: u32 = 60_000;
/// The same for going where the player knows no way back from, as down into a pit (NAV-4.12), and
/// into a place that trapped it before (NAV-6.23).
const TRAP_COST: u32 = 60_000;
/// How far a player goes from where it had no way on when it has found one after all, as far as it
/// must have come for NAV-6.7.
const GOES_ON: f32 = 32.0;

/// A route: the first of its moves, by its place among those the player goes by, and where the
/// player has set out for, to which it goes on when it goes elsewhere first (NAV-6.21). `None` when
/// it goes to what comes before all that it sets out for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Route {
    pub(crate) first: MoveId,
    pub(crate) sets_out_for: Option<PlaceId>,
}

impl Route {
    /// The same way, to what comes before all that the player sets out for: it goes there first,
    /// and then on to what it had set out for (NAV-6.22).
    pub(crate) const fn to_first(self) -> Self {
        Self {
            sets_out_for: None,
            ..self
        }
    }
}

/// Where a player goes on to from a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    /// Along a route.
    Go(Route),
    /// It is where it wants to be.
    Here,
    /// It has no way on.
    Nowhere,
}

impl Choice {
    /// Along `route`, when there is one.
    pub(crate) fn of(route: Option<Route>) -> Self {
        route.map_or(Self::Nowhere, Self::Go)
    }
}

/// Where a player is that a route is planned for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Position {
    pub(crate) place: PlaceId,
    pub(crate) at: Vec3,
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
struct WaysBack {
    to: PlaceId,
    /// How many moves it knew.
    moves: usize,
    from: BTreeSet<PlaceId>,
}

/// The places that trapped a player (NAV-6.23), each with the number of the trap that it is part of.
#[derive(Clone, Debug, Default)]
struct Traps {
    /// Those that it could still go to where it had no way on, before it last began again.
    no_way_on: BTreeMap<PlaceId, u32>,
    /// Where it had no way on since then, and those that it could still go to from there.
    no_way_on_now: Option<(Vec3, BTreeSet<PlaceId>)>,
    /// Those where the level killed it.
    killed_in: BTreeMap<PlaceId, u32>,
    /// How many traps there are.
    count: u32,
}

impl Traps {
    /// Whether the player leaves `place` for last.
    fn has(&self, place: PlaceId) -> bool {
        self.no_way_on.contains_key(&place) || self.killed_in.contains_key(&place)
    }

    /// Whether a player that goes from `place` to `to` comes into a trap that it is not in yet.
    fn is_entered(&self, place: PlaceId, to: PlaceId) -> bool {
        [&self.no_way_on, &self.killed_in]
            .into_iter()
            .any(|traps| traps.contains_key(&to) && traps.get(&place) != traps.get(&to))
    }

    /// The next number of a trap.
    const fn next(&mut self) -> u32 {
        self.count = self.count.saturating_add(1);
        self.count
    }

    /// Makes `places` one trap of `traps`, numbered `trap`, with those there that share a place with
    /// it: the player goes about in all of them.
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
    pub(crate) moves: KnownMoves,
    pub(crate) failed: Failures,
    /// Where it has set out for (NAV-6.21, NAV-6.22).
    pub(crate) goals: Goals,
    /// Where it goes to stand, and the place of that.
    pub(crate) stands: Option<(PlaceId, Vec3)>,
    traps: Traps,
    returns: Option<WaysBack>,
}

impl Planner {
    /// That of a player that has just come into a level with `moves`.
    pub(crate) fn new(moves: Arc<[Move]>) -> Self {
        Self {
            moves: KnownMoves::of(moves),
            failed: Failures::default(),
            goals: Goals::default(),
            stands: None,
            traps: Traps::default(),
            returns: None,
        }
    }

    /// The player at `at` has no way on, and can still go to `places`. They count as a trap when it
    /// begins again before it has gone on (NAV-6.23).
    pub(crate) fn note_no_way_on(&mut self, at: Vec3, places: impl IntoIterator<Item = PlaceId>) {
        self.traps.no_way_on_now = Some((at, places.into_iter().collect()));
    }

    /// The player is at `at`. Once it has gone away from where it had no way on it has found one, as
    /// to a foe that it goes back to (NAV-6.23).
    pub(crate) fn note_at(&mut self, at: Vec3) {
        self.traps
            .no_way_on_now
            .take_if(|(gave_up, _)| (at - *gave_up).length() > GOES_ON);
    }

    /// The level killed the player at a place that does no harm of itself, or as it was on its way to
    /// one (NAV-6.23).
    pub(crate) fn note_killed_at(&mut self, place: PlaceId) {
        self.note_killed_in(BTreeSet::from([place]));
    }

    /// The level killed the player in slime at `place`: the whole of that pool is a trap, and not
    /// the part of it alone (NAV-6.23). A floor that is only partly in the slime is no part of it.
    pub(crate) fn note_killed_in_pool(&mut self, scene: &Scene<'_>, place: PlaceId) {
        let mut pool = BTreeSet::from([place]);
        let mut left = vec![place];
        while let Some(part) = left.pop() {
            for mv in self.moves.from(part).filter_map(|way| self.moves.get(way)) {
                if scene.harm(mv.to) == Harm::Hurts && pool.insert(mv.to) {
                    left.push(mv.to);
                }
            }
        }
        pool.retain(|&part| scene.harm(part) == Harm::Hurts);
        self.note_killed_in(pool);
    }

    fn note_killed_in(&mut self, places: BTreeSet<PlaceId>) {
        let trap = self.traps.next();
        Traps::join(&mut self.traps.killed_in, places, trap);
    }

    /// Whether any place has trapped the player.
    pub(crate) fn has_traps(&self) -> bool {
        !self.traps.no_way_on.is_empty() || !self.traps.killed_in.is_empty()
    }

    /// Whether `place` has trapped the player.
    pub(crate) fn is_trap(&self, place: PlaceId) -> bool {
        self.traps.has(place)
    }

    /// The player begins again: gives the places where it has had no way on (NAV-6.12).
    pub(crate) fn note_death(&mut self) -> BTreeSet<PlaceId> {
        if let Some((_, now)) = self.traps.no_way_on_now.take() {
            let trap = self.traps.next();
            Traps::join(&mut self.traps.no_way_on, now, trap);
        }
        self.goals.note_death();
        self.traps.no_way_on.keys().copied().collect()
    }

    /// The quickest route from `here` to a place that `is_goal`, `None` when there is none
    /// (NAV-4.2). It goes only through places that the player `knows`. When the player has set out
    /// for another such place, it goes there, and to the nearest first only when that is on its way
    /// (NAV-6.21).
    pub(crate) fn route(
        &self,
        scene: &Scene<'_>,
        here: Position,
        risk: Risk,
        is_goal: impl Fn(Position) -> bool,
        knows: impl Fn(PlaceId) -> bool,
    ) -> Option<Route> {
        let quickest = |from, is_end: &dyn Fn(Position) -> bool| {
            let mut found = None;
            self.search(
                scene,
                from,
                (risk, self.stands),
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
            sets_out_for: Some(end.place),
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
            sets_out_for: Some(kept),
        })
    }

    /// How long the way from `here` to each place that the player `knows` is, in the units that it
    /// runs in the time, and where it comes to the place (NAV-6.9). It goes into no more than `risk`.
    pub(crate) fn lengths(
        &self,
        scene: &Scene<'_>,
        here: Position,
        risk: Risk,
        knows: impl Fn(PlaceId) -> bool,
    ) -> BTreeMap<PlaceId, (f32, Vec3)> {
        let mut lengths = BTreeMap::new();
        self.search(scene, here, (risk, None), &knows, |there, cost, _| {
            if knows(there.place) || there.place == here.place {
                let seconds = Duration::from_millis(cost.into()).as_secs_f32();
                lengths.insert(there.place, (seconds * RUNS, there.at));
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
        here: Position,
        (risk, stands): (Risk, Option<(PlaceId, Vec3)>),
        knows: impl Fn(PlaceId) -> bool,
        mut goes_on: impl FnMut(Position, u32, Option<MoveId>) -> bool,
    ) {
        let now = scene.world.time();
        let moved_away = scene.moved_away();
        let mut done = BTreeSet::new();
        // Each place still to go on from, with the last move of the way there and the first.
        let mut left = BinaryHeap::from([(Reverse(0_u32), here.place, None::<MoveId>, None)]);
        while let Some((Reverse(cost), place, last, first)) = left.pop() {
            if !done.insert(place) {
                continue;
            }
            let last = last.and_then(|way| self.moves.get(way));
            let at = last.map_or(here.at, |mv| match mv.lands {
                Lands::AtEnd => mv.end,
                Lands::Elsewhere => scene.middle_of(place).unwrap_or(mv.end),
            });
            if !goes_on(Position { place, at }, cost, first) {
                return;
            }
            if !knows(place) && place != here.place {
                continue;
            }
            for way in self.moves.from(place) {
                let Some(mv) = self.moves.get(way) else {
                    continue;
                };
                if done.contains(&mv.to) || self.failed.is_kept_out(way, now) {
                    continue;
                }
                let is_there = mv.travel == Travel::Ride
                    || mv.lands == Lands::Elsewhere
                    || scene.is_there(mv.to);
                if !is_there && !scene.may_come(mv.to) {
                    continue;
                }
                // One that is in a trap goes about in it.
                let trapped = match self.traps.is_entered(place, mv.to) {
                    true if risk < Risk::Trap => continue,
                    true => TRAP_COST,
                    false => 0,
                };
                let hurts = match (scene.harm(place), scene.harm(mv.to)) {
                    (Harm::None | Harm::Hurts, Harm::Kills) if risk < Risk::Lava => continue,
                    (Harm::None, Harm::Hurts) => SLIME_COST,
                    _ => 0,
                };
                let waits = if is_there { 0 } else { RIDE_COST };
                let traps = match self.is_one_way(place, mv.to) {
                    true if risk == Risk::Return => continue,
                    true => TRAP_COST,
                    false => 0,
                };
                let run = Move {
                    start: at,
                    end: mv.start,
                    travel: Travel::Walk,
                    ..*mv
                };
                let is_blocked = moved_away
                    .iter()
                    .any(|&bounds| run.is_through(bounds) || mv.is_through(bounds));
                let goes_round = if is_blocked { ROUND_COST } else { 0 };
                let runs_on = stands
                    .filter(|&(place, _)| place == mv.to)
                    .map_or(0, |(_, to)| running((to - mv.end).with_z(0.0).length()));
                let cost = cost
                    .saturating_add(runs_on)
                    .saturating_add(running((mv.start - at).with_z(0.0).length()))
                    .saturating_add(mv.cost())
                    .saturating_add(waits)
                    .saturating_add(goes_round)
                    .saturating_add(self.failed.cost_of_failures(way, mv.to))
                    .saturating_add(hurts)
                    .saturating_add(traps)
                    .saturating_add(trapped);
                left.push((Reverse(cost), mv.to, Some(way), first.or(Some(way))));
            }
        }
    }

    /// The way of a player that no route leads on for from `here` but through lava (NAV-4.7):
    /// [`Choice::Here`] when another does, or none does.
    pub(crate) fn way_through_lava(&self, scene: &Scene<'_>, here: Position) -> Choice {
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
                        sets_out_for: None,
                    });
                    found.is_none()
                },
            );
            found
        };
        // It has tried the ways back to a place already.
        if route(Risk::Trap, &to_any).is_some() {
            return Choice::Here;
        }
        let route = route(Risk::Lava, &to_dry).or_else(|| route(Risk::Lava, &to_any));
        route.map_or(Choice::Here, Choice::Go)
    }

    /// Finds the places that `here` can be come back to from, unless it knows them (NAV-4.12).
    pub(crate) fn note_ways_back(&mut self, here: PlaceId) {
        let known = self.returns.as_ref();
        if known.is_some_and(|known| known.to == here && known.moves == self.moves.len()) {
            return;
        }
        self.returns = Some(WaysBack {
            to: here,
            moves: self.moves.len(),
            from: self.moves.leading_to(here),
        });
    }

    /// Whether a player that goes from `place` to `to` knows no way back.
    pub(crate) fn is_one_way(&self, place: PlaceId, to: PlaceId) -> bool {
        self.returns
            .as_ref()
            .is_some_and(|returns| returns.from.contains(&place) && !returns.from.contains(&to))
    }

    /// The run over the floor `place` to `to` that has failed the player, by its number among the
    /// moves.
    pub(crate) fn run_over(&self, place: PlaceId, to: Vec3) -> Option<MoveId> {
        self.moves.from(place).find(|&way| {
            let mv = self.moves.get(way);
            mv.is_some_and(|mv| mv.to == place && mv.end == to)
        })
    }

    /// Whether the run to `to` over the floor that a player at `here` is on has failed it and is
    /// kept out of its way now, as what stopped it then is between them (NAV-4.13).
    pub(crate) fn is_kept_from(&self, scene: &Scene<'_>, here: Position, to: Vec3) -> bool {
        let Some(way) = self.run_over(here.place, to) else {
            return false;
        };
        let Some((mv, failed)) = self.moves.get(way).zip(self.failed.moves.get(&way)) else {
            return false;
        };
        let run = Move {
            start: here.at,
            ..*mv
        };
        failed.until > scene.world.time() && failed.still_stops(&run, scene)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use super::*;

    // spec NAV-6.23: a player goes about in the trap that it is in, and into no other from there: not
    // into another where it had no way on, nor into a part of the same where the level killed it
    #[test]
    fn a_player_in_one_trap_leaves_another_alone() {
        let [hall, room, island, pit] = [0, 1, 2, 3].map(|n| PlaceId::numbered(n).unwrap());
        let mut planner = Planner::new(Arc::from([]));
        planner.note_no_way_on(Vec3::ZERO, [pit]);
        planner.note_death();
        planner.note_no_way_on(Vec3::ZERO, [hall, room, island]);
        planner.note_death();
        planner.note_killed_at(island);
        let enters = |to| planner.traps.is_entered(hall, to);
        assert!(!enters(room));
        assert!(enters(island));
        assert!(enters(pit));
        assert!(!planner.traps.is_entered(island, hall));
        // A trap that shares the hall with the first is one with it.
        planner.note_no_way_on(Vec3::ZERO, [hall, pit]);
        planner.note_death();
        assert!(!planner.traps.is_entered(room, pit));
    }

    // spec NAV-6.23: a place without a way on is a trap once the player begins again, unless it went on
    // before, and one where the level killed it at once; the player leaves the items alone of the first only
    #[test]
    fn only_a_place_with_no_way_on_keeps_a_player_from_its_items() {
        let [pit, killing, hall] = [0, 1, 2].map(|n| PlaceId::numbered(n).unwrap());
        let mut planner = Planner::new(Arc::from([]));
        planner.note_no_way_on(Vec3::ZERO, [hall]);
        planner.note_at(Vec3::new(GOES_ON + 1.0, 0.0, 0.0));
        assert!(planner.note_death().is_empty());
        planner.note_no_way_on(Vec3::ZERO, [pit]);
        // A `kill` is run a frame after it is typed.
        planner.note_at(Vec3::new(1.0, 0.0, 0.0));
        planner.note_killed_at(killing);
        assert!(!planner.traps.has(pit) && planner.traps.has(killing));
        assert_eq!(planner.note_death(), BTreeSet::from([pit]));
        assert!(planner.traps.has(pit) && planner.traps.has(killing));
    }
}
