// SPDX-License-Identifier: GPL-3.0-or-later

//! Going round what stands in the way on a floor (NAV-3.10): a crate, a monster, another player.
//! Quake III's bot goes sideward when it is blocked, and the other way when it cannot
//! (`BotAIBlocked`).
//!
//! Implements NAV-3.

use qs_sim::UserCmd;
use qs_units::Vec3;

use crate::motion::player::Player;
use crate::motion::travel::RUN_COMMAND_SPEED;

/// Under this speed along its way a player is held up.
const BLOCKED_SPEED: f32 = 40.0;
/// How much faster than in the last frame it is when it gains speed.
const SPEED_GAIN: f32 = 1.0;
/// How many frames in a row it is held up for before it goes to the side.
const BLOCKED_FRAMES: u8 = 8;
/// How many frames it then goes to the side for: about 90 units at Quake's 320 a second.
const SIDESTEP_FRAMES: u8 = 20;

/// The side that a player goes round an entity on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Right,
    Left,
}

impl Side {
    const fn other(self) -> Self {
        match self {
            Self::Right => Self::Left,
            Self::Left => Self::Right,
        }
    }

    /// The way to this side of a player that goes along `way`.
    fn of(self, way: Vec3) -> Vec3 {
        match self {
            Self::Right => Vec3::new(way.y(), -way.x(), 0.0),
            Self::Left => Vec3::new(-way.y(), way.x(), 0.0),
        }
    }
}

/// A player's running over a floor, round what holds it up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sidestep {
    side: Side,
    /// How many frames in a row it has been held up.
    blocked_frames: u8,
    /// How fast it went along its way the last frame.
    speed: f32,
    /// How many frames it still goes to the side.
    sidestep_frames: u8,
}

impl Sidestep {
    /// Held up by nothing yet.
    pub(crate) const NEW: Self = Self {
        side: Side::Right,
        blocked_frames: 0,
        speed: 0.0,
        sidestep_frames: 0,
    };

    /// Whether the player goes to the side of something that holds it up.
    pub(crate) const fn is_held_up(self) -> bool {
        self.sidestep_frames > 0
    }

    /// The command of a player that runs along `way`. What `is_let_by` says is waited for: an
    /// entity beside it that moves, as a door that opens.
    pub(crate) fn command(
        &mut self,
        me: &Player,
        way: Vec3,
        is_let_by: impl FnOnce() -> bool,
    ) -> UserCmd {
        let is_aside = self.sidestep_frames > 0;
        let runs = if is_aside { self.side.of(way) } else { way };
        let (ahead, _) = runs.with_z(0.0).normalize();
        let speed = me.velocity.dot(ahead);
        // One that turns round is slow for as long, but gains speed.
        let gains = speed > self.speed + SPEED_GAIN;
        self.speed = speed;
        if me.is_in_the_air() || speed >= BLOCKED_SPEED || gains || is_let_by() {
            self.blocked_frames = 0;
        } else {
            self.blocked_frames = self.blocked_frames.saturating_add(1);
        }
        self.sidestep_frames = self.sidestep_frames.saturating_sub(1);
        if self.blocked_frames > BLOCKED_FRAMES {
            if is_aside {
                self.side = self.side.other();
            }
            self.blocked_frames = 0;
            self.sidestep_frames = SIDESTEP_FRAMES;
        }
        UserCmd {
            angles: [0.0, runs.y().atan2(runs.x()).to_degrees(), 0.0],
            forward: RUN_COMMAND_SPEED,
            ..UserCmd::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use qs_sim::Motion;

    use super::*;
    use crate::motion::player::EACH_FRAME;

    /// The ways that a player on the ground at each of `speeds` along east is turned to, in
    /// degrees.
    fn turned(speeds: impl IntoIterator<Item = f32>) -> Vec<f32> {
        let mut round = Sidestep::NEW;
        let of = |speed| Player {
            position: Vec3::ZERO,
            velocity: Vec3::new(speed, 0.0, 0.0),
            on_ground: true,
            platform: None,
            platform_position: None,
            is_swimming: false,
            motion: Motion::DECLARED,
            command: EACH_FRAME,
        };
        let east = Vec3::new(64.0, 0.0, 0.0);
        let ways = speeds
            .into_iter()
            .map(|speed| round.command(&of(speed), east, || false));
        ways.map(|command| command.angles[1]).collect()
    }

    // spec NAV-3.10: a player that turns round is slow along its new way for as long as one that is
    // held up, but gains speed, and goes straight on
    #[test]
    fn a_player_that_turns_round_is_not_held_up() {
        let turns = (0_u8..20).map(|frame| f32::from(frame).mul_add(30.0, -400.0));
        assert_eq!(turned(turns), [0.0; 20]);
        // Against a wall it goes to its right, and held up there too, to its left.
        let mut held = [0.0; 20];
        held[9..18].fill(-90.0);
        held[18..].fill(90.0);
        assert_eq!(turned([0.0; 20]), held);
    }
}
