// SPDX-License-Identifier: GPL-3.0-or-later

//! The entity that carries a player, as a lift does, and when the player is to get off it though it
//! moves or is stuck (NAV-5.8, NAV-5.9).
//!
//! Implements NAV-5.8 and NAV-5.9.

use qs_units::Vec3;

use crate::motion::player::Player;
use crate::moving::rests::REST_TOLERANCE;

/// How long the entity that carries a player is stuck before the player gets off it, and before
/// that has no way on from there, in seconds (NAV-5.9).
const GET_OFF_TIMEOUT: f64 = 2.0;

const GIVE_UP_TIMEOUT: f64 = 20.0;

/// What a player does on an entity that carries it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RideDecision {
    Stay,
    /// It leaves the entity though that moves.
    GetOff,
    /// It has no way on from there.
    GiveUp,
}

/// What a player knows of the lift or the train that carries it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Platform {
    /// Whether one carries it, and how many times one has set off with it since the player last
    /// made a move.
    is_riding: bool,
    departures: u8,
    /// Where it was when it moved last, and when that was.
    stopped_at: Option<(Vec3, f64)>,
}

impl Platform {
    /// What the player does on it at `now`, when it makes no move.
    pub(crate) fn note(&mut self, me: &Player, now: f64) -> RideDecision {
        if me.platform.is_some() && !self.is_riding {
            self.departures = self.departures.saturating_add(1);
        }
        self.is_riding = me.platform.is_some();
        let stuck = self.stopped_duration(me, now);
        if stuck > GIVE_UP_TIMEOUT {
            RideDecision::GiveUp
        } else if self.departures > 1 || stuck > GET_OFF_TIMEOUT {
            RideDecision::GetOff
        } else {
            RideDecision::Stay
        }
    }

    /// The player makes a move.
    pub(crate) const fn note_move(&mut self) {
        self.departures = 0;
    }

    /// The player is no more on it.
    pub(crate) const fn note_left(&mut self) {
        self.is_riding = false;
        self.departures = 0;
    }

    /// How long the entity that carries the player has not moved by `now`, in seconds, as something
    /// is in its way (NAV-5.9). 0 when none carries it.
    fn stopped_duration(&mut self, me: &Player, now: f64) -> f64 {
        let Some(at) = me.platform_position else {
            self.stopped_at = None;
            return 0.0;
        };
        let (_, since) = self
            .stopped_at
            .filter(|(was, _)| (*was - at).length() < REST_TOLERANCE)
            .unwrap_or((at, now));
        self.stopped_at = Some((at, since));
        now - since
    }
}
