// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves that a player has made lately, and those that it goes to and fro by or that leave it
//! elsewhere than they go, which count as failures though each was made (NAV-4.8).
//!
//! Implements NAV-4.8.

use std::collections::BTreeMap;

use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::route::avoided::{AVOID_TIME, MAX_TRIES, Stopped};
use crate::route::known_reachabilities::ReachabilityId;
use crate::route::planner::Planner;

/// How many times in a row, each within [`AVOID_TIME`] of the last, a player makes a move before
/// that counts as a failure: it goes to and fro. Quake III's `AVOIDREACH_TRIES`.
const MAX_REPEATS: u32 = 4;

/// How often in a row a move was made, and when last.
#[derive(Clone, Copy, Debug)]
struct Repeats {
    count: u32,
    last_time: f64,
}

/// The moves that a player has made.
#[derive(Clone, Debug, Default)]
pub(crate) struct RecentTravels {
    /// Those that it has made lately.
    repeats: BTreeMap<ReachabilityId, Repeats>,
    /// How often each move that it made has left it elsewhere than the move goes to, since it last
    /// came there by that move.
    times_strayed: BTreeMap<ReachabilityId, u32>,
    /// The one that it made last, until it plans the next.
    pub(crate) last: Option<ReachabilityId>,
}

impl RecentTravels {
    /// The player is at rest at `place` after a move, or goes on from there: the move has not
    /// failed it when that is where it goes to, and the player has not slid on (NAV-4.8).
    pub(crate) fn note_arrival(
        &mut self,
        planner: &mut Planner,
        place: Option<PlaceId>,
        at: Vec3,
        now: f64,
    ) {
        let Some(id) = self.last.take() else {
            return;
        };
        if planner.reachabilities.get(id).map(|reach| reach.to) == place {
            planner.avoided.note_completed(id, now);
            self.times_strayed.remove(&id);
            return;
        }
        let times = self.times_strayed.entry(id).or_insert(0);
        *times = times.saturating_add(1);
        if *times >= MAX_TRIES
            && let Some(reach) = planner.reachabilities.get(id)
        {
            planner.avoided.note_strayed(id);
            planner.avoided.note_failed(
                id,
                reach.to,
                now,
                Stopped {
                    position: at,
                    ..Stopped::default()
                },
            );
        }
    }

    /// Notes that the player makes the move `id` from `now`, which has failed when the player goes
    /// to and fro by it (NAV-4.8).
    pub(crate) fn note_set_out(
        &mut self,
        planner: &mut Planner,
        id: ReachabilityId,
        now: f64,
        at: Vec3,
    ) {
        self.repeats
            .retain(|_, reach| now - reach.last_time < AVOID_TIME);
        let reach = self.repeats.entry(id).or_insert(Repeats {
            count: 0,
            last_time: now,
        });
        reach.count = reach.count.saturating_add(1);
        reach.last_time = now;
        if reach.count > MAX_REPEATS {
            self.repeats.remove(&id);
            if let Some(reach) = planner.reachabilities.get(id) {
                planner.avoided.note_failed(
                    id,
                    reach.to,
                    now,
                    Stopped {
                        position: at,
                        ..Stopped::default()
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use std::sync::Arc;

    use super::*;
    use crate::reachability::{Landing, Reachability, TravelType};

    /// A walk from one place to the next.
    fn walk() -> Reachability {
        Reachability {
            from: PlaceId::numbered(1).unwrap(),
            to: PlaceId::numbered(2).unwrap(),
            travel_type: TravelType::Walk,
            start: Vec3::ZERO,
            end: Vec3::ZERO,
            takeoff: 0.0,
            landing: Landing::Destination,
        }
    }

    // spec NAV-4.8: a move made more than four times, each within six seconds of the last, has
    // failed
    #[test]
    fn a_move_made_over_and_over_has_failed() {
        for (apart, is_out) in [(5.0, true), (7.0, false)] {
            let mut planner = Planner::new(Arc::from([walk()]));
            let mut made = RecentTravels::default();
            let mut now = 1.0;
            for times in 1..=5 {
                now += apart;
                made.note_set_out(&mut planner, ReachabilityId::numbered(0), now, Vec3::ZERO);
                // To come there each time does not undo it.
                made.last = Some(ReachabilityId::numbered(0));
                made.note_arrival(&mut planner, Some(walk().to), Vec3::ZERO, now + 0.5);
                assert_eq!(
                    planner.avoided.is_avoided(ReachabilityId::numbered(0), now),
                    is_out && times == 5
                );
            }
        }
    }

    // spec NAV-4.8: a move that leaves the player elsewhere than it goes to three times in a row
    // has failed, however long it is between them; one that the player comes to the end of begins
    // anew
    #[test]
    fn a_move_that_leaves_the_player_elsewhere_has_failed() {
        let reach = walk();
        let mut planner = Planner::new(Arc::from([reach]));
        let mut made = RecentTravels::default();
        let mut now = 1.0;
        for (comes_to, is_out) in [
            (1, false),
            (1, false),
            (2, false),
            (1, false),
            (1, false),
            (1, true),
        ] {
            now += 100.0;
            made.last = Some(ReachabilityId::numbered(0));
            made.note_arrival(&mut planner, PlaceId::numbered(comes_to), Vec3::ZERO, now);
            assert_eq!(
                planner.avoided.is_avoided(ReachabilityId::numbered(0), now),
                is_out,
                "{now}"
            );
        }
    }
}
