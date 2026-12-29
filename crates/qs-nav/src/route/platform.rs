// SPDX-License-Identifier: GPL-3.0-or-later

//! A player on an entity that carries it, as a lift does. This decides when the player gets off
//! although the entity moves or is stuck (NAV-5.8, NAV-5.9, NAV-5.15).
//!
//! Implements NAV-5.8, NAV-5.9 and NAV-5.15.

use qs_units::Vec3;

use crate::motion::player::Player;
use crate::moving::rests::REST_TOLERANCE;

/// When the entity has been stuck for this long, the player jumps, in seconds (NAV-5.15).
const JUMP_TIMEOUT: f64 = 0.1;

/// When the entity has been stuck for the first of these times, the player tries to get off. After
/// the second, nothing leads on from there (NAV-5.9). Both are in seconds.
const GET_OFF_TIMEOUT: f64 = 2.0;

const GIVE_UP_TIMEOUT: f64 = 20.0;

/// What a player does on a moving entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RideDecision {
    Stay,
    /// The player jumps, as it may itself be what the entity is stuck on.
    Jump,
    /// The player gets off, although the entity moves.
    GetOff,
    /// Nothing leads on from there.
    GiveUp,
}

/// What a player knows of the lift or the train that carries it.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Platform {
    /// Whether an entity carries the player now. Then, how many times one has set off with the
    /// player since the player last made a move.
    is_riding: bool,
    departures: u8,
    /// The entity's position when it last moved, and when that was.
    stopped_at: Option<(Vec3, f64)>,
}

impl Platform {
    /// What the player does on the entity at `now`. This is called in each frame in which the
    /// player makes no move.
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
        } else if stuck > JUMP_TIMEOUT {
            RideDecision::Jump
        } else {
            RideDecision::Stay
        }
    }

    /// Notes that the player makes a move.
    pub(crate) const fn note_move(&mut self) {
        self.departures = 0;
    }

    /// Notes that the player is no longer on the entity.
    pub(crate) const fn note_left(&mut self) {
        self.is_riding = false;
        self.departures = 0;
    }

    /// How long the entity that carries the player has not moved, in seconds, because something is
    /// in its way (NAV-5.9). 0 when no entity carries the player.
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

#[cfg(test)]
mod tests {
    use qs_sim::{EdictNumber, Motion};

    use super::*;
    use crate::motion::player::EACH_FRAME;
    use crate::moving::vitals::Vitals;

    // spec NAV-5.9, NAV-5.15: a player on a thing that is stuck jumps, then gets off and then gives
    // up; on one that moves it stays
    #[test]
    fn a_player_jumps_on_what_is_stuck_under_it() {
        let ride = |speed: f32, now: f32| {
            let me = |height: f32| Player {
                position: Vec3::ZERO,
                velocity: Vec3::ZERO,
                on_ground: true,
                platform: Some(EdictNumber::new(5)),
                platform_position: Some(Vec3::new(0.0, 0.0, height)),
                is_swimming: false,
                motion: Motion::DECLARED,
                command: EACH_FRAME,
                vitals: Vitals::UNHURT,
            };
            let mut platform = Platform::default();
            platform.note(&me(0.0), 0.0);
            platform.note(&me(speed * now), f64::from(now))
        };
        for (now, decision) in [
            (0.05, RideDecision::Stay),
            (0.2, RideDecision::Jump),
            (2.5, RideDecision::GetOff),
            (21.0, RideDecision::GiveUp),
        ] {
            assert_eq!(ride(0.0, now), decision, "after {now}");
        }
        assert_eq!(ride(-10.0, 0.2), RideDecision::Stay, "it moves");
    }
}
