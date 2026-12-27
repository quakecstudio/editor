// SPDX-License-Identifier: GPL-3.0-or-later

//! The thing that carries a player, as a lift does, and when the player is to get off it though it
//! moves or is stuck (NAV-5.8, NAV-5.9).
//!
//! Implements NAV-5.8 and NAV-5.9.

use qs_units::Vec3;

use crate::motion::player::Player;
use crate::moving::rests::AT_REST;

/// How long the thing that carries a player is stuck before the player gets off it, and before that
/// has no way on from there, in seconds (NAV-5.9).
const GETS_OFF_STUCK: f64 = 2.0;

const GIVES_UP_STUCK: f64 = 20.0;

/// What a player that a thing carries does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ride {
    StaysOn,
    /// It leaves the thing though that moves.
    GetsOff,
    /// It has no way on from there.
    GivesUp,
}

/// What a player knows of the thing that carries it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Carrier {
    /// Whether one carries it, and how many times one has set off with it since the player last
    /// made a move.
    is_there: bool,
    set_off: u8,
    /// Where it was when it moved last, and when that was.
    stands: Option<(Vec3, f64)>,
}

impl Carrier {
    /// What the player does on it at `now`, when it makes no move.
    pub(crate) fn note(&mut self, me: &Player, now: f64) -> Ride {
        if me.carried_by.is_some() && !self.is_there {
            self.set_off = self.set_off.saturating_add(1);
        }
        self.is_there = me.carried_by.is_some();
        let stuck = self.stood_for(me, now);
        if stuck > GIVES_UP_STUCK {
            Ride::GivesUp
        } else if self.set_off > 1 || stuck > GETS_OFF_STUCK {
            Ride::GetsOff
        } else {
            Ride::StaysOn
        }
    }

    /// The player makes a move.
    pub(crate) const fn note_move(&mut self) {
        self.set_off = 0;
    }

    /// The player is no more on it.
    pub(crate) const fn note_gone(&mut self) {
        self.is_there = false;
        self.set_off = 0;
    }

    /// How long the thing that carries the player has not moved by `now`, in seconds, as something
    /// is in its way (NAV-5.9). 0 when none carries it.
    fn stood_for(&mut self, me: &Player, now: f64) -> f64 {
        let Some(at) = me.carried_at else {
            self.stands = None;
            return 0.0;
        };
        let (_, since) = self
            .stands
            .filter(|(was, _)| (*was - at).length() < AT_REST)
            .unwrap_or((at, now));
        self.stands = Some((at, since));
        now - since
    }
}
