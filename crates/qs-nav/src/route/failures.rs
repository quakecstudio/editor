// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves that have failed a player, and what stopped it (NAV-4.3). Quake III keeps a player off
//! a move that failed it for a while (`BotAddToAvoidReach`).
//!
//! Implements NAV-4.3, NAV-4.9, NAV-4.10 and NAV-4.14.

use std::collections::{BTreeMap, BTreeSet};

use qs_sim::EdictNumber;
use qs_units::{Bounds, Vec3};

use crate::areas::PlaceId;
use crate::moves::Move;
use crate::moving::scene::{Hindrance, Scene};
use crate::route::known_moves::{KnownMoves, MoveId};

/// How long, in seconds, a move that failed is kept out of a route, doubled each time it fails
/// again (NAV-4.3). Quake III's `AVOIDREACH_TIME` is 6.
pub(crate) const KEPT_OUT: f64 = 6.0;
/// How many times a move fails before it is given up. Quake III avoids one from its fifth try in a
/// row on (`AVOIDREACH_TRIES`).
pub(crate) const TRIES: u32 = 3;
/// How far round the point where a run over a floor was stopped by nothing that is known the player
/// is taken to be stopped again.
const AROUND: Vec3 = Vec3::splat(32.0);
/// What each move to a place that has failed since the player was there adds to the cost of going
/// there, in milliseconds.
const FAILED_COST: u32 = 3000;
/// The same for a move that the player has given up before and has in its routes again, so much
/// that it does it when it has nowhere else to go.
const GIVEN_UP_COST: u32 = 60_000;

/// A move that failed a player.
#[derive(Clone, Debug)]
pub(crate) struct Failed {
    /// Where the move goes to.
    to: PlaceId,
    /// Until when it is kept out of a route.
    pub(crate) until: f64,
    times: u32,
    /// How often it has failed for what may go away by itself (NAV-4.14).
    passing: u32,
    /// How often it has been given up, and how many more times the player takes its moves up
    /// without it.
    given_up: u32,
    sits_out: u32,
    /// When it failed last.
    last: f64,
    /// How the player was stopped the last time.
    stop: Stopped,
}

/// Where a player was stopped in a move.
#[derive(Clone, Debug, Default)]
pub(crate) struct Stopped {
    /// The place that it set out from.
    pub(crate) from: Option<PlaceId>,
    pub(crate) at: Vec3,
    /// The things that did it, by their edicts.
    pub(crate) by: Vec<(EdictNumber, Hindrance)>,
}

impl Failed {
    /// Whether `thing` kept the player from making the move the last time.
    pub(crate) fn is_by(&self, thing: EdictNumber) -> bool {
        self.stop.by.iter().any(|&(by, _)| by == thing)
    }

    /// Whether it is in no route until the player takes its moves up again.
    const fn is_given_up(&self) -> bool {
        self.until.is_infinite()
    }

    /// Whether what stopped the player then is in the way of `run` in `scene` (NAV-4.13).
    pub(crate) fn still_stops(&self, run: &Move, scene: &Scene<'_>) -> bool {
        // What it was stopped by that it does not know of is there still.
        let Stopped { at, by, .. } = &self.stop;
        if by.is_empty() {
            return run.is_through(Bounds::new(*at - AROUND, *at + AROUND));
        }
        by.iter().any(|&(thing, _)| {
            let bounds = scene.bounds_of(thing);
            bounds.is_some_and(|bounds| run.is_through(bounds))
        })
    }
}

/// Where a thing stopped a player, and when.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Blocked {
    pub(crate) at: Vec3,
    /// The place that the player set out from.
    pub(crate) from: Option<PlaceId>,
    pub(crate) when: f64,
    pub(crate) how: Hindrance,
}

/// The moves that have failed a player, by their places among those it goes by.
#[derive(Clone, Debug, Default)]
pub(crate) struct Failures {
    pub(crate) moves: BTreeMap<MoveId, Failed>,
    /// How often moves to each place have failed since the player came to it last (NAV-4.9).
    pub(crate) to: BTreeMap<PlaceId, u32>,
    /// The moves that the player has made at some time.
    made: BTreeSet<MoveId>,
}

impl Failures {
    /// The move `way` among `moves` has failed at `now`: the player was stopped at `at`, in
    /// `scene`. The others through what stands across it have failed with it (NAV-4.10).
    pub(crate) fn note_stopped(
        &mut self,
        moves: &KnownMoves,
        scene: &Scene<'_>,
        (way, at): (MoveId, Vec3),
        now: f64,
    ) {
        let Some(mv) = moves.get(way) else {
            return;
        };
        let from = Some(mv.from);
        let by = scene.hindrances(at, mv.to);
        let waited = self.moves.get(&way).map_or(0, |failed| failed.passing);
        if waited < TRIES && scene.passes_by(at) {
            self.waits((way, mv.to), now, Stopped { from, at, by });
            return;
        }
        for &(thing, how) in &by {
            let across = (how == Hindrance::InTheWay)
                .then(|| scene.bounds_at_rest(thing))
                .flatten()
                .filter(|&bounds| mv.is_through(bounds));
            let Some(bounds) = across else {
                continue;
            };
            for (other, through) in moves.numbered() {
                if other != way && through.is_through(bounds) {
                    let by = vec![(thing, how)];
                    self.keep((other, through.to), now, Stopped { from, at, by });
                }
            }
        }
        self.note_failed((way, mv.to), now, Stopped { from, at, by });
    }

    /// Whether something that moves kept the player from making the move `way` the last time.
    pub(crate) fn is_by_a_thing(&self, way: MoveId) -> bool {
        let failed = self.moves.get(&way);
        failed.is_some_and(|failed| !failed.stop.by.is_empty())
    }

    /// The move `way` to `to` has failed: it is kept out of routes, and the place put off
    /// (NAV-4.9).
    pub(crate) fn note_failed(&mut self, (way, to): (MoveId, PlaceId), now: f64, stop: Stopped) {
        if !self.made.contains(&way) {
            let times = self.to.entry(to).or_insert(0);
            *times = times.saturating_add(1);
        }
        self.keep((way, to), now, stop);
    }

    /// The player has made the move `way` by `now`: it has not failed, and may be made again
    /// (NAV-4.8, NAV-4.14). One that is kept out of routes by then has failed as the player set
    /// out, as it goes to and fro by it.
    pub(crate) fn note_made(&mut self, way: MoveId, now: f64) {
        if self.is_kept_out(way, now) {
            return;
        }
        self.moves.remove(&way);
        self.made.insert(way);
    }

    /// The move `way` has led elsewhere time and again: that it was made once no longer counts
    /// (NAV-4.8).
    pub(crate) fn note_strayed(&mut self, way: MoveId) {
        self.made.remove(&way);
    }

    /// Keeps the move `way` to `to` out of routes for a while from `now`, longer each time, as what
    /// stopped the player may go away by itself (NAV-4.14).
    fn waits(&mut self, (way, to): (MoveId, PlaceId), now: f64, stop: Stopped) {
        let failed = self.failed(way, to, now);
        failed.until = now + KEPT_OUT * f64::from(failed.passing.min(TRIES)).exp2();
        failed.passing = failed.passing.saturating_add(1);
        (failed.last, failed.stop) = (now, stop);
        if failed.passing > TRIES {
            self.made.remove(&way);
        }
    }

    /// Keeps the move `way`, in which the player was stopped as `stop` says, out of routes for a
    /// while from `now`, or gives it up (NAV-4.3). `to` is where it goes to.
    fn keep(&mut self, (way, to): (MoveId, PlaceId), now: f64, stop: Stopped) {
        if self.made.contains(&way) {
            self.waits((way, to), now, stop);
            return;
        }
        let is_put_off = self.to.get(&to).is_some_and(|&times| times > TRIES);
        let failed = self.failed(way, to, now);
        (failed.last, failed.stop) = (now, stop);
        failed.until = if failed.times.saturating_add(1) < TRIES && !is_put_off {
            now + KEPT_OUT * f64::from(failed.times).exp2()
        } else {
            failed.sits_out = 2_u32.saturating_pow(failed.given_up).saturating_sub(1);
            failed.given_up = failed.given_up.saturating_add(1);
            f64::INFINITY
        };
        failed.times = failed.times.saturating_add(1);
    }

    /// What is known of how the move `way` to `to` failed, which it does at `now` when that is
    /// nothing.
    fn failed(&mut self, way: MoveId, to: PlaceId, now: f64) -> &mut Failed {
        self.moves.entry(way).or_insert_with(|| Failed {
            to,
            until: now,
            times: 0,
            passing: 0,
            given_up: 0,
            sits_out: 0,
            last: now,
            stop: Stopped::default(),
        })
    }

    /// Has the moves that were given up in routes again; false when there is none. One that has
    /// been given up before sits out one of these, then three, then seven, unless no other is left
    /// (NAV-4.3).
    pub(crate) fn take_up(&mut self) -> bool {
        let given_up = || self.moves.values().filter(|failed| failed.is_given_up());
        let Some(first) = given_up().map(|failed| failed.sits_out).min() else {
            return false;
        };
        for failed in self
            .moves
            .values_mut()
            .filter(|failed| failed.is_given_up())
        {
            if failed.sits_out == first {
                failed.until = failed.last;
            } else {
                failed.sits_out = failed.sits_out.saturating_sub(first.max(1));
            }
        }
        true
    }

    /// Whether a player with nothing else to do waits at `now` for a move that is kept out of
    /// routes. It does so for no longer than `KEPT_OUT` after the move failed (NAV-6.7).
    pub(crate) fn waits_for_one(&mut self, now: f64) -> bool {
        let mut any = false;
        for failed in self.moves.values_mut() {
            if failed.until > now && !failed.is_given_up() {
                any = true;
                failed.until = failed.until.min(failed.last + KEPT_OUT);
            }
        }
        any
    }

    /// Has the moves that `thing` stopped before `opened`, and that are not given up, in routes
    /// again.
    pub(crate) fn note_set_off(&mut self, thing: EdictNumber, opened: f64) {
        self.let_in(
            |failed| !failed.is_given_up() && failed.last < opened && failed.is_by(thing),
            opened,
        );
    }

    /// Has the moves that `thing` stopped in routes again, those given up too, as the player itself
    /// has set it off at `opened`. One that goes to and fro by itself would have them back for
    /// ever.
    pub(crate) fn note_moved_by_use(&mut self, thing: EdictNumber, opened: f64) {
        self.let_in(|failed| failed.last < opened && failed.is_by(thing), opened);
    }

    /// Has the moves that `is_let_in` says in routes again from `opened` on.
    fn let_in(&mut self, is_let_in: impl Fn(&Failed) -> bool, opened: f64) {
        for failed in self.moves.values_mut() {
            if is_let_in(failed) {
                failed.until = failed.until.min(opened);
                self.to.remove(&failed.to);
            }
        }
    }

    /// Has all the moves that `thing` stopped in routes again.
    pub(crate) fn note_movable(&mut self, thing: EdictNumber) {
        for (_, failed) in self.moves.extract_if(.., |_, failed| failed.is_by(thing)) {
            self.to.remove(&failed.to);
        }
    }

    /// The things that stopped the player in the moves that are kept out at `now` but not given up,
    /// by their edicts, with the last time that each did.
    pub(crate) fn stopped_by(&self, now: f64) -> BTreeMap<EdictNumber, Blocked> {
        let failed = self.moves.values();
        let mut stops: Vec<(EdictNumber, Blocked)> = failed
            .filter(|failed| failed.until > now && !failed.is_given_up())
            .flat_map(|failed| {
                let Stopped { from, at, by } = &failed.stop;
                by.iter().map(|&(thing, how)| {
                    let stop = Blocked {
                        at: *at,
                        from: *from,
                        when: failed.last,
                        how,
                    };
                    (thing, stop)
                })
            })
            .collect();
        // The latest of each comes last, and is the one kept.
        stops.sort_by(|a, b| a.1.when.total_cmp(&b.1.when));
        stops.into_iter().collect()
    }

    /// What the failed moves to `place` add to the cost of the move `way` there (NAV-4.9), and more
    /// when it was itself given up before (NAV-4.3), in milliseconds.
    pub(crate) fn cost_of_failures(&self, way: MoveId, place: PlaceId) -> u32 {
        let failed = self.to.get(&place).copied().unwrap_or(0);
        let given_up = match self.moves.get(&way) {
            Some(failed) if failed.given_up > 0 => GIVEN_UP_COST,
            Some(_) | None => 0,
        };
        failed.saturating_mul(FAILED_COST).saturating_add(given_up)
    }

    /// Whether the move `way` is kept out of routes at `now`.
    pub(crate) fn is_kept_out(&self, way: MoveId, now: f64) -> bool {
        self.moves
            .get(&way)
            .is_some_and(|failed| failed.until > now)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use super::*;

    // spec NAV-4.9: each move to a place that fails makes it dearer to go there, until the player
    // has taken its failed moves up again
    #[test]
    fn a_place_that_moves_fail_to_reach_is_put_off() {
        let [there, other] = [1, 2].map(|n| PlaceId::numbered(n).unwrap());
        let mut failures = Failures::default();
        for (way, cost) in [(3, 3000), (4, 6000), (4, 9000)] {
            failures.note_failed((MoveId::numbered(way), there), 1.0, Stopped::default());
            assert_eq!(
                failures.cost_of_failures(MoveId::numbered(way), there),
                cost
            );
        }
        assert_eq!(failures.cost_of_failures(MoveId::numbered(5), other), 0);
        failures.take_up();
        assert_eq!(failures.cost_of_failures(MoveId::numbered(3), there), 9000);
    }

    // spec NAV-4.14: a move that the player has made is kept out for 6 seconds, then 12, 24 and 48,
    // and does not put off the place it goes to; from then on it fails as one that was never made
    #[test]
    fn a_move_that_was_made_is_given_up_later() {
        let there = PlaceId::numbered(1).unwrap();
        let way = MoveId::numbered(3);
        let mut failures = Failures::default();
        failures.note_made(way, 0.0);
        for out in [6.0, 12.0, 24.0, 48.0] {
            failures.note_failed((way, there), 1.0, Stopped::default());
            assert!(failures.is_kept_out(way, out) && !failures.is_kept_out(way, 1.0 + out));
        }
        assert_eq!(failures.cost_of_failures(way, there), 0);
        for _ in 0..TRIES {
            assert!(!failures.is_kept_out(way, 100.0));
            failures.note_failed((way, there), 1.0, Stopped::default());
        }
        assert!(failures.is_kept_out(way, 1000.0));
    }

    // spec NAV-4.3: a move that the player had given up costs a minute more than another to the
    // same place
    #[test]
    fn a_move_given_up_before_comes_last() {
        let there = PlaceId::numbered(1).unwrap();
        let [given_up, other] = [3, 4].map(MoveId::numbered);
        let mut failures = Failures::default();
        for _ in 0..TRIES {
            failures.note_failed((given_up, there), 1.0, Stopped::default());
        }
        assert!(failures.take_up() && !failures.is_kept_out(given_up, 2.0));
        let more =
            failures.cost_of_failures(given_up, there) - failures.cost_of_failures(other, there);
        assert_eq!(more, 60_000);
    }

    // spec NAV-4.3: a move that is given up again sits out one taking up of moves, and then three;
    // with no other left it sits out none
    #[test]
    fn a_move_given_up_again_sits_out_longer_each_time() {
        let [first, second] = [3, 4].map(MoveId::numbered);
        let [there, other] = [1, 2].map(|n| PlaceId::numbered(n).unwrap());
        let fail = |failures: &mut Failures, way, to| {
            failures.note_failed((way, to), 1.0, Stopped::default());
        };
        let mut failures = Failures::default();
        assert!(!failures.take_up());
        for _ in 0..=TRIES {
            fail(&mut failures, first, there);
        }
        for _ in 0..TRIES {
            fail(&mut failures, second, other);
        }
        assert!(failures.take_up());
        assert!(failures.is_kept_out(first, 2.0) && !failures.is_kept_out(second, 2.0));
        assert!(failures.take_up());
        assert!(!failures.is_kept_out(first, 2.0));
        fail(&mut failures, first, there);
        assert!(failures.is_kept_out(first, 1000.0));
        assert!(failures.take_up());
        assert!(!failures.is_kept_out(first, 2.0));
    }

    // spec NAV-4.3: once three moves to a place have failed, another there is given up as it fails
    // first
    #[test]
    fn a_move_to_a_place_that_others_failed_to_reach_is_given_up_at_once() {
        let there = PlaceId::numbered(1).unwrap();
        let mut failures = Failures::default();
        for way in [3, 4, 5, 6] {
            failures.note_failed((MoveId::numbered(way), there), 1.0, Stopped::default());
        }
        assert!(!failures.is_kept_out(MoveId::numbered(5), 1.0 + KEPT_OUT));
        assert!(failures.is_kept_out(MoveId::numbered(6), 1000.0));
    }

    // spec NAV-6.7: a player with nothing else to do makes a move again 6 seconds after that
    // failed, though it had to wait for 48
    #[test]
    fn a_player_with_nothing_else_to_do_waits_no_longer_than_six_seconds() {
        let there = PlaceId::numbered(1).unwrap();
        let way = MoveId::numbered(3);
        let mut failures = Failures::default();
        failures.note_made(way, 0.0);
        for _ in 0..4 {
            failures.note_failed((way, there), 1.0, Stopped::default());
        }
        assert!(failures.is_kept_out(way, 40.0));
        assert!(failures.waits_for_one(2.0));
        assert!(failures.is_kept_out(way, 6.5) && !failures.is_kept_out(way, 7.0));
    }

    // spec NAV-6.7: a move is waited for while it is kept out for a time, and no more once it is
    // back in routes or is given up
    #[test]
    fn a_move_kept_out_for_a_time_waits_for_one() {
        let mut failures = Failures::default();
        assert!(!failures.waits_for_one(1.0));
        failures.note_failed(
            (MoveId::numbered(3), PlaceId::numbered(1).unwrap()),
            1.0,
            Stopped::default(),
        );
        assert!(failures.waits_for_one(1.0 + KEPT_OUT / 2.0));
        assert!(!failures.waits_for_one(1.0 + KEPT_OUT));
        failures.note_failed(
            (MoveId::numbered(3), PlaceId::numbered(1).unwrap()),
            20.0,
            Stopped::default(),
        );
        failures.note_failed(
            (MoveId::numbered(3), PlaceId::numbered(1).unwrap()),
            40.0,
            Stopped::default(),
        );
        assert!(!failures.waits_for_one(41.0));
    }

    // spec NAV-4.3: a player chooses anew at once when a move failed over nothing that moves, and in the next
    // frame when a thing stopped it
    #[test]
    fn a_move_that_a_thing_stopped_is_told_from_another() {
        let there = PlaceId::numbered(1).unwrap();
        let [stopped, fell] = [3, 4].map(MoveId::numbered);
        let mut failures = Failures::default();
        let by_a_thing = Stopped {
            by: vec![(EdictNumber::new(5), Hindrance::InTheWay)],
            ..Stopped::default()
        };
        failures.note_failed((stopped, there), 1.0, by_a_thing);
        failures.note_failed((fell, there), 1.0, Stopped::default());
        assert!(failures.is_by_a_thing(stopped) && !failures.is_by_a_thing(fell));
    }

    // spec NAV-4.3, NAV-6.13: a move given up is in routes again once what stopped it is found to
    // move, or the player sets it off again, and not when it sets off by itself; when it fails then
    // it is given up at once
    #[test]
    fn a_move_is_taken_up_when_what_stopped_it_moves() {
        let mut failures = Failures::default();
        let fail = |failures: &mut Failures, now| {
            failures.note_failed(
                (MoveId::numbered(3), PlaceId::numbered(1).unwrap()),
                now,
                Stopped {
                    by: vec![(EdictNumber::new(5), Hindrance::InTheWay)],
                    ..Stopped::default()
                },
            );
        };
        for now in [1.0, 20.0, 40.0] {
            fail(&mut failures, now);
        }
        failures.note_moved_by_use(EdictNumber::new(5), 30.0);
        failures.note_moved_by_use(EdictNumber::new(6), 50.0);
        // It set off by itself, as a platform that goes to and fro.
        failures.note_set_off(EdictNumber::new(5), 50.0);
        failures.note_movable(EdictNumber::new(6));
        assert!(failures.is_kept_out(MoveId::numbered(3), 1000.0));
        failures.note_moved_by_use(EdictNumber::new(5), 50.0);
        assert!(!failures.is_kept_out(MoveId::numbered(3), 50.0));
        fail(&mut failures, 51.0);
        assert!(failures.is_kept_out(MoveId::numbered(3), 1000.0));
        failures.note_movable(EdictNumber::new(5));
        assert!(!failures.is_kept_out(MoveId::numbered(3), 51.0));
    }
}
