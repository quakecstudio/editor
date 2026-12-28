// SPDX-License-Identifier: GPL-3.0-or-later

//! Going round something that is in the way on a floor (NAV-3.10): a crate, a monster, another
//! player. Quake III's bot goes sideward when it is blocked, and then the other way
//! (`BotAIBlocked`).
//!
//! Implements NAV-3.

use qs_sim::UserCmd;
use qs_units::Vec3;

use crate::motion::player::Player;
use crate::motion::travel::RUN_COMMAND_SPEED;

/// A player slower than this in the direction it runs is blocked.
const BLOCKED_SPEED: f32 = 40.0;
/// A player gains speed when it is faster than in the last frame by more than this.
const SPEED_GAIN: f32 = 1.0;
/// A player goes to the side once it is blocked for more frames in a row than this.
const BLOCKED_FRAMES: u8 = 8;
/// How many frames the player goes to the side for: about 90 units at Quake's 320 a second.
const SIDESTEP_FRAMES: u8 = 20;

/// The side that a player goes round something on.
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

    /// The direction to this side, for a player that runs along `way`.
    fn of(self, way: Vec3) -> Vec3 {
        match self {
            Self::Right => Vec3::new(way.y(), -way.x(), 0.0),
            Self::Left => Vec3::new(-way.y(), way.x(), 0.0),
        }
    }
}

/// How a player that runs over a floor goes round what blocks it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sidestep {
    side: Side,
    /// How many frames in a row the player has been blocked.
    blocked_frames: u8,
    /// How fast the player was in the direction it ran, in the last frame.
    speed: f32,
    /// How many more frames the player goes to the side for.
    sidestep_frames: u8,
}

impl Sidestep {
    /// Of a player that nothing has blocked yet.
    pub(crate) const NEW: Self = Self {
        side: Side::Right,
        blocked_frames: 0,
        speed: 0.0,
        sidestep_frames: 0,
    };

    /// Whether the player is going to the side now.
    pub(crate) const fn is_held_up(self) -> bool {
        self.sidestep_frames > 0
    }

    /// The command of a player that runs along `way`. While `is_let_by` is true the player does not
    /// go to the side but waits, as for a door that opens.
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
        // A player that turns round is slow for a while too, but it gains speed.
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
