// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves that have failed a player, and what stopped it (NAV-4.3). Quake III keeps a player off
//! a move that failed it for a while (`BotAddToAvoidReach`).
//!
//! Implements NAV-4.3, NAV-4.9, NAV-4.10 and NAV-4.14.

use std::collections::{BTreeMap, BTreeSet};

use qs_sim::EdictNumber;
use qs_units::{Bounds, Vec3};

use crate::areas::PlaceId;
use crate::moving::scene::{Obstruction, Scene};
use crate::reachability::Reachability;
use crate::route::known_reachabilities::{KnownReachabilities, ReachabilityId};

/// How long, in seconds, a move that failed is kept out of a route, doubled each time it fails
/// again (NAV-4.3). Quake III's `AVOIDREACH_TIME` is 6.
pub(crate) const AVOID_TIME: f64 = 6.0;
/// How many times a move fails before it is given up. Quake III avoids one from its fifth try in a
/// row on (`AVOIDREACH_TRIES`).
pub(crate) const MAX_TRIES: u32 = 3;
/// How far round the point where a run over a floor was stopped by nothing that is known the player
/// is taken to be stopped again.
const BLOCKED_AREA: Vec3 = Vec3::splat(32.0);
/// What each move to a place that has failed since the player was there adds to the cost of going
/// there, in milliseconds.
const FAILURE_COST: u32 = 3000;
/// The same for a move that the player has given up before and has in its routes again, so much
/// that it does it when it has nowhere else to go.
const GIVEN_UP_COST: u32 = 60_000;

/// A move that has failed the player, and until when it keeps out of it. Quake III has
/// `avoidreach`, `avoidreachtimes` and `avoidreachtries` for this in its `bot_movestate_t`
/// (`be_ai_move.c`).
#[derive(Clone, Debug)]
pub(crate) struct AvoidedReachability {
    /// Where the move goes to.
    to: PlaceId,
    /// Until when it is kept out of a route.
    pub(crate) avoid_until: f64,
    tries: u32,
    /// How often it has failed for what may go away by itself (NAV-4.14).
    temporary_failures: u32,
    /// How often it has been given up, and how many more times the player takes its moves up
    /// without it.
    times_given_up: u32,
    retries_to_skip: u32,
    /// When it failed last.
    last_failure_time: f64,
    /// How the player was stopped the last time.
    stopped: Stopped,
}

/// Where a player was stopped in a move.
#[derive(Clone, Debug, Default)]
pub(crate) struct Stopped {
    /// The place that it set out from.
    pub(crate) from: Option<PlaceId>,
    pub(crate) position: Vec3,
    /// The entities that did it, by their edicts.
    pub(crate) obstructions: Vec<(EdictNumber, Obstruction)>,
}

impl AvoidedReachability {
    /// Whether `entity` kept the player from making the move the last time.
    pub(crate) fn was_blocked_by(&self, entity: EdictNumber) -> bool {
        self.stopped
            .obstructions
            .iter()
            .any(|&(by, _)| by == entity)
    }

    /// Whether it is in no route until the player takes its moves up again.
    const fn is_given_up(&self) -> bool {
        self.avoid_until.is_infinite()
    }

    /// Whether what stopped the player then is in the way of `run` in `scene` (NAV-4.13).
    pub(crate) fn still_blocks(&self, run: &Reachability, scene: &Scene<'_>) -> bool {
        // What it was stopped by that it does not know of is there still.
        let Stopped {
            position: at,
            obstructions: by,
            ..
        } = &self.stopped;
        if by.is_empty() {
            return run.passes_through(Bounds::new(*at - BLOCKED_AREA, *at + BLOCKED_AREA));
        }
        by.iter().any(|&(entity, _)| {
            let bounds = scene.bounds_of(entity);
            bounds.is_some_and(|bounds| run.passes_through(bounds))
        })
    }
}

/// Where an entity stopped a player, and when.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Blockage {
    pub(crate) position: Vec3,
    /// The place that the player set out from.
    pub(crate) from: Option<PlaceId>,
    pub(crate) time: f64,
    pub(crate) obstruction: Obstruction,
}

/// The moves that have failed a player, by their places among those it goes by.
#[derive(Clone, Debug, Default)]
pub(crate) struct AvoidedReachabilities {
    pub(crate) avoided: BTreeMap<ReachabilityId, AvoidedReachability>,
    /// How often moves to each place have failed since the player came to it last (NAV-4.9).
    pub(crate) failures_by_place: BTreeMap<PlaceId, u32>,
    /// The moves that the player has made at some time.
    completed: BTreeSet<ReachabilityId>,
}

impl AvoidedReachabilities {
    /// The move `way` among `moves` has failed at `now`: the player was stopped at `at`, in
    /// `scene`. The others through what stands across it have failed with it (NAV-4.10).
    pub(crate) fn note_stopped(
        &mut self,
        reachabilities: &KnownReachabilities,
        scene: &Scene<'_>,
        (way, at): (ReachabilityId, Vec3),
        now: f64,
    ) {
        let Some(reach) = reachabilities.get(way) else {
            return;
        };
        let from = Some(reach.from);
        let by = scene.obstructions(at, reach.to);
        let waited = self
            .avoided
            .get(&way)
            .map_or(0, |failed| failed.temporary_failures);
        if waited < MAX_TRIES && scene.is_temporary_obstruction(at) {
            self.avoid_temporarily(
                (way, reach.to),
                now,
                Stopped {
                    from,
                    position: at,
                    obstructions: by,
                },
            );
            return;
        }
        for &(entity, how) in &by {
            let across = (how == Obstruction::InTheWay)
                .then(|| scene.bounds_at_rest(entity))
                .flatten()
                .filter(|&bounds| reach.passes_through(bounds));
            let Some(bounds) = across else {
                continue;
            };
            for (other, through) in reachabilities.numbered() {
                if other != way && through.passes_through(bounds) {
                    let by = vec![(entity, how)];
                    self.avoid(
                        (other, through.to),
                        now,
                        Stopped {
                            from,
                            position: at,
                            obstructions: by,
                        },
                    );
                }
            }
        }
        self.note_failed(
            (way, reach.to),
            now,
            Stopped {
                from,
                position: at,
                obstructions: by,
            },
        );
    }

    /// Whether something that moves kept the player from making the move `way` the last time.
    pub(crate) fn was_blocked_by_entity(&self, way: ReachabilityId) -> bool {
        let failed = self.avoided.get(&way);
        failed.is_some_and(|failed| !failed.stopped.obstructions.is_empty())
    }

    /// The move `way` to `to` has failed: it is kept out of routes, and the place put off
    /// (NAV-4.9).
    pub(crate) fn note_failed(
        &mut self,
        (way, to): (ReachabilityId, PlaceId),
        now: f64,
        stop: Stopped,
    ) {
        if !self.completed.contains(&way) {
            let times = self.failures_by_place.entry(to).or_insert(0);
            *times = times.saturating_add(1);
        }
        self.avoid((way, to), now, stop);
    }

    /// The player has made the move `way` by `now`: it has not failed, and may be made again
    /// (NAV-4.8, NAV-4.14). One that is kept out of routes by then has failed as the player set
    /// out, as it goes to and fro by it.
    pub(crate) fn note_completed(&mut self, way: ReachabilityId, now: f64) {
        if self.is_avoided(way, now) {
            return;
        }
        self.avoided.remove(&way);
        self.completed.insert(way);
    }

    /// The move `way` has led elsewhere time and again: that it was made once no longer counts
    /// (NAV-4.8).
    pub(crate) fn note_strayed(&mut self, way: ReachabilityId) {
        self.completed.remove(&way);
    }

    /// Keeps the move `way` to `to` out of routes for a while from `now`, longer each time, as what
    /// stopped the player may go away by itself (NAV-4.14).
    fn avoid_temporarily(&mut self, (way, to): (ReachabilityId, PlaceId), now: f64, stop: Stopped) {
        let failed = self.avoided_entry(way, to, now);
        failed.avoid_until =
            now + AVOID_TIME * f64::from(failed.temporary_failures.min(MAX_TRIES)).exp2();
        failed.temporary_failures = failed.temporary_failures.saturating_add(1);
        (failed.last_failure_time, failed.stopped) = (now, stop);
        if failed.temporary_failures > MAX_TRIES {
            self.completed.remove(&way);
        }
    }

    /// Keeps the move `way`, in which the player was stopped as `stop` says, out of routes for a
    /// while from `now`, or gives it up (NAV-4.3). `to` is where it goes to.
    fn avoid(&mut self, (way, to): (ReachabilityId, PlaceId), now: f64, stop: Stopped) {
        if self.completed.contains(&way) {
            self.avoid_temporarily((way, to), now, stop);
            return;
        }
        let is_put_off = self
            .failures_by_place
            .get(&to)
            .is_some_and(|&times| times > MAX_TRIES);
        let failed = self.avoided_entry(way, to, now);
        (failed.last_failure_time, failed.stopped) = (now, stop);
        failed.avoid_until = if failed.tries.saturating_add(1) < MAX_TRIES && !is_put_off {
            now + AVOID_TIME * f64::from(failed.tries).exp2()
        } else {
            failed.retries_to_skip = 2_u32
                .saturating_pow(failed.times_given_up)
                .saturating_sub(1);
            failed.times_given_up = failed.times_given_up.saturating_add(1);
            f64::INFINITY
        };
        failed.tries = failed.tries.saturating_add(1);
    }

    /// What is known of how the move `way` to `to` failed, which it does at `now` when that is
    /// nothing.
    fn avoided_entry(
        &mut self,
        way: ReachabilityId,
        to: PlaceId,
        now: f64,
    ) -> &mut AvoidedReachability {
        self.avoided
            .entry(way)
            .or_insert_with(|| AvoidedReachability {
                to,
                avoid_until: now,
                tries: 0,
                temporary_failures: 0,
                times_given_up: 0,
                retries_to_skip: 0,
                last_failure_time: now,
                stopped: Stopped::default(),
            })
    }

    /// Has the moves that were given up in routes again; false when there is none. One that has
    /// been given up before sits out one of these, then three, then seven, unless no other is left
    /// (NAV-4.3).
    pub(crate) fn retry_given_up(&mut self) -> bool {
        let given_up = || self.avoided.values().filter(|failed| failed.is_given_up());
        let Some(first) = given_up().map(|failed| failed.retries_to_skip).min() else {
            return false;
        };
        for failed in self
            .avoided
            .values_mut()
            .filter(|failed| failed.is_given_up())
        {
            if failed.retries_to_skip == first {
                failed.avoid_until = failed.last_failure_time;
            } else {
                failed.retries_to_skip = failed.retries_to_skip.saturating_sub(first.max(1));
            }
        }
        true
    }

    /// Whether a player with nothing else to do waits at `now` for a move that is kept out of
    /// routes. It does so for no longer than `KEPT_OUT` after the move failed (NAV-6.7).
    pub(crate) fn has_temporarily_avoided(&mut self, now: f64) -> bool {
        let mut any = false;
        for failed in self.avoided.values_mut() {
            if failed.avoid_until > now && !failed.is_given_up() {
                any = true;
                failed.avoid_until = failed
                    .avoid_until
                    .min(failed.last_failure_time + AVOID_TIME);
            }
        }
        any
    }

    /// Has the moves that `entity` stopped before `opened`, and that are not given up, in routes
    /// again.
    pub(crate) fn note_entity_started(&mut self, entity: EdictNumber, opened: f64) {
        self.stop_avoiding(
            |failed| {
                !failed.is_given_up()
                    && failed.last_failure_time < opened
                    && failed.was_blocked_by(entity)
            },
            opened,
        );
    }

    /// Has the moves that `entity` stopped in routes again, those given up too, as the player
    /// itself has set it off at `opened`. One that goes to and fro by itself would have them back
    /// for ever.
    pub(crate) fn note_entity_activated(&mut self, entity: EdictNumber, opened: f64) {
        self.stop_avoiding(
            |failed| failed.last_failure_time < opened && failed.was_blocked_by(entity),
            opened,
        );
    }

    /// Has the moves that `is_let_in` says in routes again from `opened` on.
    fn stop_avoiding(&mut self, is_let_in: impl Fn(&AvoidedReachability) -> bool, opened: f64) {
        for failed in self.avoided.values_mut() {
            if is_let_in(failed) {
                failed.avoid_until = failed.avoid_until.min(opened);
                self.failures_by_place.remove(&failed.to);
            }
        }
    }

    /// Has all the moves that `entity` stopped in routes again.
    pub(crate) fn note_movable(&mut self, entity: EdictNumber) {
        for (_, failed) in self
            .avoided
            .extract_if(.., |_, failed| failed.was_blocked_by(entity))
        {
            self.failures_by_place.remove(&failed.to);
        }
    }

    /// The entities that stopped the player in the moves that are kept out at `now` but not given
    /// up, by their edicts, with the last time that each did.
    pub(crate) fn stopped_by(&self, now: f64) -> BTreeMap<EdictNumber, Blockage> {
        let failed = self.avoided.values();
        let mut stops: Vec<(EdictNumber, Blockage)> = failed
            .filter(|failed| failed.avoid_until > now && !failed.is_given_up())
            .flat_map(|failed| {
                let Stopped {
                    from,
                    position: at,
                    obstructions: by,
                } = &failed.stopped;
                by.iter().map(|&(entity, how)| {
                    let stop = Blockage {
                        position: *at,
                        from: *from,
                        time: failed.last_failure_time,
                        obstruction: how,
                    };
                    (entity, stop)
                })
            })
            .collect();
        // The latest of each comes last, and is the one kept.
        stops.sort_by(|a, b| a.1.time.total_cmp(&b.1.time));
        stops.into_iter().collect()
    }

    /// What the failed moves to `place` add to the cost of the move `way` there (NAV-4.9), and more
    /// when it was itself given up before (NAV-4.3), in milliseconds.
    pub(crate) fn failure_cost(&self, way: ReachabilityId, place: PlaceId) -> u32 {
        let failed = self.failures_by_place.get(&place).copied().unwrap_or(0);
        let given_up = match self.avoided.get(&way) {
            Some(failed) if failed.times_given_up > 0 => GIVEN_UP_COST,
            Some(_) | None => 0,
        };
        failed.saturating_mul(FAILURE_COST).saturating_add(given_up)
    }

    /// Whether the move `way` is kept out of routes at `now`.
    pub(crate) fn is_avoided(&self, way: ReachabilityId, now: f64) -> bool {
        self.avoided
            .get(&way)
            .is_some_and(|failed| failed.avoid_until > now)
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
        let mut failures = AvoidedReachabilities::default();
        for (way, cost) in [(3, 3000), (4, 6000), (4, 9000)] {
            failures.note_failed(
                (ReachabilityId::numbered(way), there),
                1.0,
                Stopped::default(),
            );
            assert_eq!(
                failures.failure_cost(ReachabilityId::numbered(way), there),
                cost
            );
        }
        assert_eq!(failures.failure_cost(ReachabilityId::numbered(5), other), 0);
        failures.retry_given_up();
        assert_eq!(
            failures.failure_cost(ReachabilityId::numbered(3), there),
            9000
        );
    }

    // spec NAV-4.14: a move that the player has made is kept out for 6 seconds, then 12, 24 and 48,
    // and does not put off the place it goes to; from then on it fails as one that was never made
    #[test]
    fn a_move_that_was_made_is_given_up_later() {
        let there = PlaceId::numbered(1).unwrap();
        let way = ReachabilityId::numbered(3);
        let mut failures = AvoidedReachabilities::default();
        failures.note_completed(way, 0.0);
        for out in [6.0, 12.0, 24.0, 48.0] {
            failures.note_failed((way, there), 1.0, Stopped::default());
            assert!(failures.is_avoided(way, out) && !failures.is_avoided(way, 1.0 + out));
        }
        assert_eq!(failures.failure_cost(way, there), 0);
        for _ in 0..MAX_TRIES {
            assert!(!failures.is_avoided(way, 100.0));
            failures.note_failed((way, there), 1.0, Stopped::default());
        }
        assert!(failures.is_avoided(way, 1000.0));
    }

    // spec NAV-4.3: a move that the player had given up costs a minute more than another to the
    // same place
    #[test]
    fn a_move_given_up_before_comes_last() {
        let there = PlaceId::numbered(1).unwrap();
        let [given_up, other] = [3, 4].map(ReachabilityId::numbered);
        let mut failures = AvoidedReachabilities::default();
        for _ in 0..MAX_TRIES {
            failures.note_failed((given_up, there), 1.0, Stopped::default());
        }
        assert!(failures.retry_given_up() && !failures.is_avoided(given_up, 2.0));
        let more = failures.failure_cost(given_up, there) - failures.failure_cost(other, there);
        assert_eq!(more, 60_000);
    }

    // spec NAV-4.3: a move that is given up again sits out one taking up of moves, and then three;
    // with no other left it sits out none
    #[test]
    fn a_move_given_up_again_sits_out_longer_each_time() {
        let [first, second] = [3, 4].map(ReachabilityId::numbered);
        let [there, other] = [1, 2].map(|n| PlaceId::numbered(n).unwrap());
        let fail = |failures: &mut AvoidedReachabilities, way, to| {
            failures.note_failed((way, to), 1.0, Stopped::default());
        };
        let mut failures = AvoidedReachabilities::default();
        assert!(!failures.retry_given_up());
        for _ in 0..=MAX_TRIES {
            fail(&mut failures, first, there);
        }
        for _ in 0..MAX_TRIES {
            fail(&mut failures, second, other);
        }
        assert!(failures.retry_given_up());
        assert!(failures.is_avoided(first, 2.0) && !failures.is_avoided(second, 2.0));
        assert!(failures.retry_given_up());
        assert!(!failures.is_avoided(first, 2.0));
        fail(&mut failures, first, there);
        assert!(failures.is_avoided(first, 1000.0));
        assert!(failures.retry_given_up());
        assert!(!failures.is_avoided(first, 2.0));
    }

    // spec NAV-4.3: once three moves to a place have failed, another there is given up as it fails
    // first
    #[test]
    fn a_move_to_a_place_that_others_failed_to_reach_is_given_up_at_once() {
        let there = PlaceId::numbered(1).unwrap();
        let mut failures = AvoidedReachabilities::default();
        for way in [3, 4, 5, 6] {
            failures.note_failed(
                (ReachabilityId::numbered(way), there),
                1.0,
                Stopped::default(),
            );
        }
        assert!(!failures.is_avoided(ReachabilityId::numbered(5), 1.0 + AVOID_TIME));
        assert!(failures.is_avoided(ReachabilityId::numbered(6), 1000.0));
    }

    // spec NAV-6.7: a player with nothing else to do makes a move again 6 seconds after that
    // failed, though it had to wait for 48
    #[test]
    fn a_player_with_nothing_else_to_do_waits_no_longer_than_six_seconds() {
        let there = PlaceId::numbered(1).unwrap();
        let way = ReachabilityId::numbered(3);
        let mut failures = AvoidedReachabilities::default();
        failures.note_completed(way, 0.0);
        for _ in 0..4 {
            failures.note_failed((way, there), 1.0, Stopped::default());
        }
        assert!(failures.is_avoided(way, 40.0));
        assert!(failures.has_temporarily_avoided(2.0));
        assert!(failures.is_avoided(way, 6.5) && !failures.is_avoided(way, 7.0));
    }

    // spec NAV-6.7: a move is waited for while it is kept out for a time, and no more once it is
    // back in routes or is given up
    #[test]
    fn a_move_kept_out_for_a_time_waits_for_one() {
        let mut failures = AvoidedReachabilities::default();
        assert!(!failures.has_temporarily_avoided(1.0));
        failures.note_failed(
            (ReachabilityId::numbered(3), PlaceId::numbered(1).unwrap()),
            1.0,
            Stopped::default(),
        );
        assert!(failures.has_temporarily_avoided(1.0 + AVOID_TIME / 2.0));
        assert!(!failures.has_temporarily_avoided(1.0 + AVOID_TIME));
        failures.note_failed(
            (ReachabilityId::numbered(3), PlaceId::numbered(1).unwrap()),
            20.0,
            Stopped::default(),
        );
        failures.note_failed(
            (ReachabilityId::numbered(3), PlaceId::numbered(1).unwrap()),
            40.0,
            Stopped::default(),
        );
        assert!(!failures.has_temporarily_avoided(41.0));
    }

    // spec NAV-4.3: a player chooses anew at once when a move failed over nothing that moves, and
    // in the next frame when an entity stopped it
    #[test]
    fn a_move_that_an_entity_stopped_is_told_from_another() {
        let there = PlaceId::numbered(1).unwrap();
        let [stopped, fell] = [3, 4].map(ReachabilityId::numbered);
        let mut failures = AvoidedReachabilities::default();
        let by_an_entity = Stopped {
            obstructions: vec![(EdictNumber::new(5), Obstruction::InTheWay)],
            ..Stopped::default()
        };
        failures.note_failed((stopped, there), 1.0, by_an_entity);
        failures.note_failed((fell, there), 1.0, Stopped::default());
        assert!(failures.was_blocked_by_entity(stopped) && !failures.was_blocked_by_entity(fell));
    }

    // spec NAV-4.3, NAV-6.13: a move given up is in routes again once what stopped it is found to
    // move, or the player sets it off again, and not when it sets off by itself; when it fails then
    // it is given up at once
    #[test]
    fn a_move_is_taken_up_when_what_stopped_it_moves() {
        let mut failures = AvoidedReachabilities::default();
        let fail = |failures: &mut AvoidedReachabilities, now| {
            failures.note_failed(
                (ReachabilityId::numbered(3), PlaceId::numbered(1).unwrap()),
                now,
                Stopped {
                    obstructions: vec![(EdictNumber::new(5), Obstruction::InTheWay)],
                    ..Stopped::default()
                },
            );
        };
        for now in [1.0, 20.0, 40.0] {
            fail(&mut failures, now);
        }
        failures.note_entity_activated(EdictNumber::new(5), 30.0);
        failures.note_entity_activated(EdictNumber::new(6), 50.0);
        // It set off by itself, as a platform that goes to and fro.
        failures.note_entity_started(EdictNumber::new(5), 50.0);
        failures.note_movable(EdictNumber::new(6));
        assert!(failures.is_avoided(ReachabilityId::numbered(3), 1000.0));
        failures.note_entity_activated(EdictNumber::new(5), 50.0);
        assert!(!failures.is_avoided(ReachabilityId::numbered(3), 50.0));
        fail(&mut failures, 51.0);
        assert!(failures.is_avoided(ReachabilityId::numbered(3), 1000.0));
        failures.note_movable(EdictNumber::new(5));
        assert!(!failures.is_avoided(ReachabilityId::numbered(3), 51.0));
    }
}
