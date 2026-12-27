// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves that a player has made lately, and those that it goes to and fro by or that leave it
//! elsewhere than they go, which count as failures though each was made (NAV-4.8).
//!
//! Implements NAV-4.8.

use std::collections::BTreeMap;

use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::route::failures::{KEPT_OUT, Stopped, TRIES};
use crate::route::known_moves::MoveId;
use crate::route::planner::Planner;

/// How many times in a row, each within [`KEPT_OUT`] of the last, a player makes a move before that
/// counts as a failure: it goes to and fro. Quake III's `AVOIDREACH_TRIES`.
const IN_A_ROW: u32 = 4;

/// How often in a row a move was made, and when last.
#[derive(Clone, Copy, Debug)]
struct Repeats {
    times: u32,
    last: f64,
}

/// The moves that a player has made.
#[derive(Clone, Debug, Default)]
pub(crate) struct Made {
    /// Those that it has made lately.
    lately: BTreeMap<MoveId, Repeats>,
    /// How often each move that it made has left it elsewhere than the move goes to, since it last
    /// came there by that move.
    strayed: BTreeMap<MoveId, u32>,
    /// The one that it made last, until it plans the next.
    pub(crate) last: Option<MoveId>,
}

impl Made {
    /// The player is at rest at `place` after a move, or goes on from there: the move has not
    /// failed it when that is where it goes to, and the player has not slid on (NAV-4.8).
    pub(crate) fn note_arrival(
        &mut self,
        planner: &mut Planner,
        place: Option<PlaceId>,
        at: Vec3,
        now: f64,
    ) {
        let Some(way) = self.last.take() else {
            return;
        };
        if planner.moves.get(way).map(|mv| mv.to) == place {
            planner.failed.note_made(way, now);
            self.strayed.remove(&way);
            return;
        }
        let times = self.strayed.entry(way).or_insert(0);
        *times = times.saturating_add(1);
        if *times >= TRIES
            && let Some(mv) = planner.moves.get(way)
        {
            planner.failed.note_strayed(way);
            planner.failed.note_failed(
                (way, mv.to),
                now,
                Stopped {
                    at,
                    ..Stopped::default()
                },
            );
        }
    }

    /// Notes that the player makes the move `way` from `now`, which has failed when the player goes
    /// to and fro by it (NAV-4.8).
    pub(crate) fn note_set_out(&mut self, planner: &mut Planner, way: MoveId, now: f64, at: Vec3) {
        self.lately.retain(|_, mv| now - mv.last < KEPT_OUT);
        let mv = self.lately.entry(way).or_insert(Repeats {
            times: 0,
            last: now,
        });
        mv.times = mv.times.saturating_add(1);
        mv.last = now;
        if mv.times > IN_A_ROW {
            self.lately.remove(&way);
            if let Some(mv) = planner.moves.get(way) {
                planner.failed.note_failed(
                    (way, mv.to),
                    now,
                    Stopped {
                        at,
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
    use crate::moves::{Lands, Move, Travel};

    /// A walk from one place to the next.
    fn walk() -> Move {
        Move {
            from: PlaceId::numbered(1).unwrap(),
            to: PlaceId::numbered(2).unwrap(),
            travel: Travel::Walk,
            start: Vec3::ZERO,
            end: Vec3::ZERO,
            edge: 0.0,
            lands: Lands::AtEnd,
        }
    }

    // spec NAV-4.8: a move made more than four times, each within six seconds of the last, has
    // failed
    #[test]
    fn a_move_made_over_and_over_has_failed() {
        for (apart, is_out) in [(5.0, true), (7.0, false)] {
            let mut planner = Planner::new(Arc::from([walk()]));
            let mut made = Made::default();
            let mut now = 1.0;
            for times in 1..=5 {
                now += apart;
                made.note_set_out(&mut planner, MoveId::numbered(0), now, Vec3::ZERO);
                // To come there each time does not undo it.
                made.last = Some(MoveId::numbered(0));
                made.note_arrival(&mut planner, Some(walk().to), Vec3::ZERO, now + 0.5);
                assert_eq!(
                    planner.failed.is_kept_out(MoveId::numbered(0), now),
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
        let mv = walk();
        let mut planner = Planner::new(Arc::from([mv]));
        let mut made = Made::default();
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
            made.last = Some(MoveId::numbered(0));
            made.note_arrival(&mut planner, PlaceId::numbered(comes_to), Vec3::ZERO, now);
            assert_eq!(
                planner.failed.is_kept_out(MoveId::numbered(0), now),
                is_out,
                "{now}"
            );
        }
    }
}
