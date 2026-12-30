// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves that failed a player, and what stopped the player (NAV-4.3). Quake III keeps a bot off
//! a move that failed for a while too (`BotAddToAvoidReach`).
//!
//! Implements NAV-4.3, NAV-4.9, NAV-4.10, NAV-4.14, NAV-4.22, NAV-4.31 and NAV-6.26.

use std::collections::{BTreeMap, BTreeSet};

use qs_sim::EdictNumber;
use qs_units::{Bounds, Vec3};

use crate::areas::PlaceId;
use crate::moving::scene::{Obstruction, Scene};
use crate::reachability::Reachability;
use crate::route::known_reachabilities::{KnownReachabilities, ReachabilityId};

/// How long a move that failed is kept out of routes, in seconds. The time doubles with each
/// failure (NAV-4.3). Quake III's `AVOIDREACH_TIME` is 6 too.
pub(crate) const AVOID_TIME: f64 = 6.0;
/// How many times a move may fail before the player gives it up. Quake III avoids a move from its
/// fifth try in a row on (`AVOIDREACH_TRIES`).
pub(crate) const MAX_TRIES: u32 = 3;
/// A run over a floor may be stopped by something that is not known. The player expects to be
/// stopped again within this distance of that point.
const BLOCKED_AREA: Vec3 = Vec3::splat(32.0);
/// What each failed move to a place adds to the cost of going there, in milliseconds. The failures
/// count until the player gets to the place.
const FAILURE_COST: u32 = 3000;
/// What is added for a move that the player gave up before and tries again. It is so much that the
/// player makes the move only when there is nothing else to do.
const GIVEN_UP_COST: u32 = 60_000;

/// A move that failed the player, and how long it is kept out of routes. Quake III has
/// `avoidreach`, `avoidreachtimes` and `avoidreachtries` for this in its `bot_movestate_t`
/// (`be_ai_move.c`).
#[derive(Clone, Debug)]
pub(crate) struct AvoidedReachability {
    /// The place that the move leads to.
    to: PlaceId,
    /// The time until which the move is kept out of routes. Infinite for a move that is given up.
    pub(crate) avoid_until: f64,
    tries: u32,
    /// How often something stopped the player that may go away without help (NAV-4.14).
    temporary_failures: u32,
    /// How often the player gave the move up. Then, how many more times the player tries its given
    /// up moves again without this one.
    times_given_up: u32,
    retries_to_skip: u32,
    /// When the move last failed.
    last_failure_time: f64,
    /// What stopped the player the last time.
    stopped: Stopped,
}

/// Where a player was stopped, and by what.
#[derive(Clone, Debug, Default)]
pub(crate) struct Stopped {
    /// The place that the move started from.
    pub(crate) from: Option<PlaceId>,
    pub(crate) position: Vec3,
    /// The entities that stopped the player, and how.
    pub(crate) obstructions: Vec<(EdictNumber, Obstruction)>,
    /// Whether someone who is alive stands there in the game itself (NAV-4.22, NAV-4.31).
    pub(crate) is_by_someone: bool,
}

impl AvoidedReachability {
    /// Whether `entity` stopped the player the last time.
    pub(crate) fn was_blocked_by(&self, entity: EdictNumber) -> bool {
        self.stopped
            .obstructions
            .iter()
            .any(|&(by, _)| by == entity)
    }

    /// Whether the move is out of routes until the player tries its given up moves again.
    const fn is_given_up(&self) -> bool {
        self.avoid_until.is_infinite()
    }

    /// Whether what stopped the player is in the way of `run` now (NAV-4.13).
    pub(crate) fn still_blocks(&self, run: &Reachability, scene: &Scene<'_>) -> bool {
        // Something that is not known to move is still where it was.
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

/// Where an entity stopped a player, when and how.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Blockage {
    pub(crate) position: Vec3,
    /// The place that the move started from.
    pub(crate) from: Option<PlaceId>,
    pub(crate) time: f64,
    pub(crate) obstruction: Obstruction,
}

/// The moves that failed a player, by their numbers.
#[derive(Clone, Debug, Default)]
pub(crate) struct AvoidedReachabilities {
    pub(crate) avoided: BTreeMap<ReachabilityId, AvoidedReachability>,
    /// How many moves to each place have failed since the player was last there (NAV-4.9).
    pub(crate) failures_by_place: BTreeMap<PlaceId, u32>,
    /// The moves that the player has made at least once.
    completed: BTreeSet<ReachabilityId>,
}

impl AvoidedReachabilities {
    /// Notes that the move `id` failed because the player was stopped at `at`, in `scene`: the game
    /// as it is, or the one that a trial left. `game` is the game as it is. Every other move that
    /// passes through the entity in the way fails with it (NAV-4.10).
    pub(crate) fn note_stopped(
        &mut self,
        reachabilities: &KnownReachabilities,
        scene: &Scene<'_>,
        id: ReachabilityId,
        at: Vec3,
        game: &Scene<'_>,
    ) {
        let now = game.world.time();
        let Some(reach) = reachabilities.get(id) else {
            return;
        };
        let from = Some(reach.from);
        let by = scene.obstructions(at, reach.to);
        // Whoever came there only in a trial is not there to leave, so the move stays out for its time.
        let is_by_someone = scene.has_someone_near(at) && game.has_someone_near(at);
        let waited = self
            .avoided
            .get(&id)
            .map_or(0, |failed| failed.temporary_failures);
        if waited < MAX_TRIES && scene.is_temporary_obstruction(at) {
            self.avoid_temporarily(
                id,
                reach.to,
                now,
                Stopped {
                    from,
                    position: at,
                    obstructions: by,
                    is_by_someone,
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
                if other != id && through.passes_through(bounds) {
                    let by = vec![(entity, how)];
                    self.avoid(
                        other,
                        through.to,
                        now,
                        Stopped {
                            from,
                            position: at,
                            obstructions: by,
                            is_by_someone: false,
                        },
                    );
                }
            }
        }
        self.note_failed(
            id,
            reach.to,
            now,
            Stopped {
                from,
                position: at,
                obstructions: by,
                is_by_someone,
            },
        );
    }

    /// Lets the moves into routes again that someone stopped who is there no more, as `is_there` says
    /// of the point where the player was stopped (NAV-4.22). Those that are given up stay out.
    pub(crate) fn note_someone_left(&mut self, now: f64, is_there: impl Fn(Vec3) -> bool) {
        self.avoided.retain(|_, failed| {
            let is_kept_out = failed.avoid_until > now && !failed.is_given_up();
            !is_kept_out || !failed.stopped.is_by_someone || is_there(failed.stopped.position)
        });
    }

    /// Whether a moving entity stopped the player the last time it tried the move `id`.
    pub(crate) fn was_blocked_by_entity(&self, id: ReachabilityId) -> bool {
        let failed = self.avoided.get(&id);
        failed.is_some_and(|failed| !failed.stopped.obstructions.is_empty())
    }

    /// Notes that the move `id` to the place `to` failed. The move is kept out of routes, and going
    /// to `to` costs more (NAV-4.9).
    pub(crate) fn note_failed(&mut self, id: ReachabilityId, to: PlaceId, now: f64, stop: Stopped) {
        if !self.completed.contains(&id) {
            let times = self.failures_by_place.entry(to).or_insert(0);
            *times = times.saturating_add(1);
        }
        self.avoid(id, to, now, stop);
    }

    /// Notes that the player made the move `id` (NAV-4.8, NAV-4.14). A move that is kept out of
    /// routes at `now` failed as the player set out, because the player went to and fro by it. That
    /// still counts.
    pub(crate) fn note_completed(&mut self, id: ReachabilityId, now: f64) {
        if self.is_avoided(id, now) {
            return;
        }
        self.avoided.remove(&id);
        self.completed.insert(id);
    }

    /// Notes that the move `id` has led elsewhere time and again. It no longer counts as one that
    /// the player has made (NAV-4.8).
    pub(crate) fn note_strayed(&mut self, id: ReachabilityId) {
        self.completed.remove(&id);
    }

    /// Keeps the move `id` out of routes for a while, longer each time. What stopped the player may
    /// go away without help, so the move is not given up (NAV-4.14).
    fn avoid_temporarily(&mut self, id: ReachabilityId, to: PlaceId, now: f64, stop: Stopped) {
        let failed = self.avoided_entry(id, to, now);
        failed.avoid_until =
            now + AVOID_TIME * f64::from(failed.temporary_failures.min(MAX_TRIES)).exp2();
        failed.temporary_failures = failed.temporary_failures.saturating_add(1);
        (failed.last_failure_time, failed.stopped) = (now, stop);
        if failed.temporary_failures > MAX_TRIES {
            self.completed.remove(&id);
        }
    }

    /// Keeps the move `id` to the place `to` out of routes for a while, or gives it up (NAV-4.3).
    fn avoid(&mut self, id: ReachabilityId, to: PlaceId, now: f64, stop: Stopped) {
        if self.completed.contains(&id) {
            self.avoid_temporarily(id, to, now, stop);
            return;
        }
        let is_put_off = self
            .failures_by_place
            .get(&to)
            .is_some_and(|&times| times > MAX_TRIES);
        let failed = self.avoided_entry(id, to, now);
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

    /// The entry of the move `id`, a new one when the move has not failed before.
    fn avoided_entry(
        &mut self,
        id: ReachabilityId,
        to: PlaceId,
        now: f64,
    ) -> &mut AvoidedReachability {
        self.avoided
            .entry(id)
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

    /// Lets the moves that the player gave up into routes again. False when there are none
    /// (NAV-4.3).
    ///
    /// A move given up twice sits out one such time, then three, then seven. When all of them would
    /// sit out, those with the fewest left come back at once.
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

    /// Whether a move is out of routes at `now` that will be let in again by itself. A player with
    /// nothing else to do waits for such a move, but no longer than [`AVOID_TIME`] after the move
    /// failed (NAV-6.7).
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

    /// Lets the moves that `entity` stopped before `opened` into routes again, as the entity set
    /// off then. Moves that are given up stay out.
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

    /// Does the same when the player itself set `entity` off, and lets in the moves that are given
    /// up too. An entity that goes to and fro by itself would let those in for ever.
    pub(crate) fn note_entity_activated(&mut self, entity: EdictNumber, opened: f64) {
        self.stop_avoiding(
            |failed| failed.last_failure_time < opened && failed.was_blocked_by(entity),
            opened,
        );
    }

    /// Lets the moves for which `is_let_in` is true into routes again from `opened` on.
    fn stop_avoiding(&mut self, is_let_in: impl Fn(&AvoidedReachability) -> bool, opened: f64) {
        for failed in self.avoided.values_mut() {
            if is_let_in(failed) {
                failed.avoid_until = failed.avoid_until.min(opened);
                self.failures_by_place.remove(&failed.to);
            }
        }
    }

    /// Forgets that `entity` stopped any move, now that the entity is known to move.
    pub(crate) fn note_movable(&mut self, entity: EdictNumber) {
        for (_, failed) in self
            .avoided
            .extract_if(.., |_, failed| failed.was_blocked_by(entity))
        {
            self.failures_by_place.remove(&failed.to);
        }
    }

    /// The entities that keep moves out of routes at `now`, each with the last time that it stopped
    /// the player. Moves that are given up do not count.
    pub(crate) fn stopped_by(&self, now: f64) -> BTreeMap<EdictNumber, Blockage> {
        let failed = self.avoided.values();
        let mut stops: Vec<(EdictNumber, Blockage)> = failed
            .filter(|failed| failed.avoid_until > now && !failed.is_given_up())
            .flat_map(|failed| {
                let Stopped {
                    from,
                    position: at,
                    obstructions: by,
                    ..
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
        // Sorted by time, so the map keeps the latest of each entity.
        stops.sort_by(|a, b| a.1.time.total_cmp(&b.1.time));
        stops.into_iter().collect()
    }

    /// What the failures add to the cost of the move `id` to `place`, in milliseconds: something
    /// for each move to `place` that failed (NAV-4.9), and more when the player gave this move up
    /// before (NAV-4.3).
    pub(crate) fn failure_cost(&self, id: ReachabilityId, place: PlaceId) -> u32 {
        let failed = self.failures_by_place.get(&place).copied().unwrap_or(0);
        let given_up = match self.avoided.get(&id) {
            Some(failed) if failed.times_given_up > 0 => GIVEN_UP_COST,
            Some(_) | None => 0,
        };
        failed.saturating_mul(FAILURE_COST).saturating_add(given_up)
    }

    /// Whether so many moves to `place` have failed since the player was last there that it gives up
    /// each other move there too (NAV-4.3).
    pub(crate) fn has_given_up_on(&self, place: PlaceId) -> bool {
        let failed = self.failures_by_place.get(&place);
        failed.is_some_and(|&times| times >= MAX_TRIES)
    }

    /// Whether the move `id` is kept out of routes at `now`.
    pub(crate) fn is_avoided(&self, id: ReachabilityId, now: f64) -> bool {
        self.avoided
            .get(&id)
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
        for (id, cost) in [(3, 3000), (4, 6000), (4, 9000)] {
            failures.note_failed(ReachabilityId::numbered(id), there, 1.0, Stopped::default());
            assert_eq!(
                failures.failure_cost(ReachabilityId::numbered(id), there),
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
        let id = ReachabilityId::numbered(3);
        let mut failures = AvoidedReachabilities::default();
        failures.note_completed(id, 0.0);
        for out in [6.0, 12.0, 24.0, 48.0] {
            failures.note_failed(id, there, 1.0, Stopped::default());
            assert!(failures.is_avoided(id, out) && !failures.is_avoided(id, 1.0 + out));
        }
        assert_eq!(failures.failure_cost(id, there), 0);
        for _ in 0..MAX_TRIES {
            assert!(!failures.is_avoided(id, 100.0));
            failures.note_failed(id, there, 1.0, Stopped::default());
        }
        assert!(failures.is_avoided(id, 1000.0));
    }

    // spec NAV-4.3: a move that the player had given up costs a minute more than another to the
    // same place
    #[test]
    fn a_move_given_up_before_comes_last() {
        let there = PlaceId::numbered(1).unwrap();
        let [given_up, other] = [3, 4].map(ReachabilityId::numbered);
        let mut failures = AvoidedReachabilities::default();
        for _ in 0..MAX_TRIES {
            failures.note_failed(given_up, there, 1.0, Stopped::default());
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
        let fail = |failures: &mut AvoidedReachabilities, id, to| {
            failures.note_failed(id, to, 1.0, Stopped::default());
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
        for id in [3, 4, 5, 6] {
            failures.note_failed(ReachabilityId::numbered(id), there, 1.0, Stopped::default());
        }
        assert!(!failures.is_avoided(ReachabilityId::numbered(5), 1.0 + AVOID_TIME));
        assert!(failures.is_avoided(ReachabilityId::numbered(6), 1000.0));
    }

    // spec NAV-6.7: a player with nothing else to do makes a move again 6 seconds after that
    // failed, though it had to wait for 48
    #[test]
    fn a_player_with_nothing_else_to_do_waits_no_longer_than_six_seconds() {
        let there = PlaceId::numbered(1).unwrap();
        let id = ReachabilityId::numbered(3);
        let mut failures = AvoidedReachabilities::default();
        failures.note_completed(id, 0.0);
        for _ in 0..4 {
            failures.note_failed(id, there, 1.0, Stopped::default());
        }
        assert!(failures.is_avoided(id, 40.0));
        assert!(failures.has_temporarily_avoided(2.0));
        assert!(failures.is_avoided(id, 6.5) && !failures.is_avoided(id, 7.0));
    }

    // spec NAV-6.7: a move is waited for while it is kept out for a time, and no more once it is
    // back in routes or is given up
    #[test]
    fn a_move_kept_out_for_a_time_waits_for_one() {
        let mut failures = AvoidedReachabilities::default();
        assert!(!failures.has_temporarily_avoided(1.0));
        failures.note_failed(
            ReachabilityId::numbered(3),
            PlaceId::numbered(1).unwrap(),
            1.0,
            Stopped::default(),
        );
        assert!(failures.has_temporarily_avoided(1.0 + AVOID_TIME / 2.0));
        assert!(!failures.has_temporarily_avoided(1.0 + AVOID_TIME));
        failures.note_failed(
            ReachabilityId::numbered(3),
            PlaceId::numbered(1).unwrap(),
            20.0,
            Stopped::default(),
        );
        failures.note_failed(
            ReachabilityId::numbered(3),
            PlaceId::numbered(1).unwrap(),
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
        failures.note_failed(stopped, there, 1.0, by_an_entity);
        failures.note_failed(fell, there, 1.0, Stopped::default());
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
                ReachabilityId::numbered(3),
                PlaceId::numbered(1).unwrap(),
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
