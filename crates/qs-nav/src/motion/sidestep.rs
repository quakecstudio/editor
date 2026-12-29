// SPDX-License-Identifier: GPL-3.0-or-later

//! Going round something that is in the way on a floor (NAV-3.10): a crate, a monster, another
//! player. Quake III's bot goes sideward when it is blocked, and then the other way
//! (`BotAIBlocked`). Like that bot, the player does not go over an edge or into lava for it
//! (`BotWalkInDirection`).
//!
//! Implements NAV-3.

use qs_sim::{STEP_HEIGHT, UserCmd};
use qs_units::Vec3;

use crate::motion::player::Player;
use crate::motion::travel::RUN_COMMAND_SPEED;
use crate::moving::scene::Scene;

/// A player slower than this in the direction it runs is blocked.
const BLOCKED_SPEED: f32 = 40.0;
/// A player gains speed when it is faster than in the last frame by more than this.
const SPEED_GAIN: f32 = 1.0;
/// A player goes to the side once it is blocked for more frames in a row than this.
const BLOCKED_FRAMES: u8 = 8;
/// How many frames the player goes to the side for: about 90 units at Quake's 320 a second.
const SIDESTEP_FRAMES: u8 = 20;
/// How much floor there must be to the side, past where the player would come to a stop: what it
/// runs in two frames at Quake's 320 a second, rounded down.
const SIDE_CLEARANCE: f32 = 8.0;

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
    /// Whether the player has turned from a drop since it last ran straight on.
    has_turned_from_drop: bool,
}

impl Sidestep {
    /// Of a player that nothing has blocked yet.
    pub(crate) const NEW: Self = Self {
        side: Side::Right,
        blocked_frames: 0,
        speed: 0.0,
        sidestep_frames: 0,
        has_turned_from_drop: false,
    };

    /// Whether the player is going to the side now.
    pub(crate) const fn is_held_up(self) -> bool {
        self.sidestep_frames > 0
    }

    /// The command of a player that runs along `way` in the game of `scene`.
    pub(crate) fn command(&mut self, scene: &Scene<'_>, me: &Player, way: Vec3) -> UserCmd {
        self.go_round(
            me,
            way,
            || scene.has_motion_near(me.position),
            |at| scene.is_over_a_drop(me.position, at, STEP_HEIGHT),
        )
    }

    /// The command of a player that runs along `way`. While `is_let_by` is true the player does not
    /// go to the side but waits, as for a door that opens. `is_drop` says whether a player that
    /// runs to a point comes over a drop or lava.
    fn go_round(
        &mut self,
        me: &Player,
        way: Vec3,
        is_let_by: impl FnOnce() -> bool,
        is_drop: impl Fn(Vec3) -> bool,
    ) -> UserCmd {
        self.keep_off_drops(me, way, is_drop);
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
            } else {
                self.has_turned_from_drop = false;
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

    /// Has a player that goes to a side with a drop go to the other side. At a second drop, or with
    /// one on both sides, it goes straight on again (NAV-3.12).
    fn keep_off_drops(&mut self, me: &Player, way: Vec3, is_drop: impl Fn(Vec3) -> bool) {
        let has_drop = |side: Side| {
            let (aside, _) = side.of(way).normalize();
            is_drop(me.stopping_position() + aside * SIDE_CLEARANCE)
        };
        if self.sidestep_frames == 0 || !me.on_ground || !has_drop(self.side) {
            return;
        }
        self.side = self.side.other();
        self.sidestep_frames = if self.has_turned_from_drop || has_drop(self.side) {
            0
        } else {
            SIDESTEP_FRAMES
        };
        self.has_turned_from_drop = true;
    }
}

#[cfg(test)]
mod tests {
    use qs_sim::Motion;

    use super::*;
    use crate::motion::player::EACH_FRAME;
    use crate::moving::vitals::Vitals;

    /// The ways that a player on the ground at each of `speeds` along east is turned to, in
    /// degrees.
    fn turned(speeds: impl IntoIterator<Item = f32>) -> Vec<f32> {
        turned_beside(|_| false, speeds)
    }

    /// The same, where `is_drop` says which points have no floor.
    fn turned_beside(
        is_drop: impl Fn(Vec3) -> bool,
        speeds: impl IntoIterator<Item = f32>,
    ) -> Vec<f32> {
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
            vitals: Vitals::UNHURT,
        };
        let east = Vec3::new(64.0, 0.0, 0.0);
        let ways = speeds
            .into_iter()
            .map(|speed| round.go_round(&of(speed), east, || false, &is_drop));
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

    // spec NAV-3.12: a player that is held up on a ledge goes to the side that has floor, and with
    // none on either side goes on straight
    #[test]
    fn a_player_does_not_go_round_over_a_drop() {
        let is_right = |at: Vec3| at.y() < -4.0;
        let is_left = |at: Vec3| at.y() > 4.0;
        let ahead = [0.0; 9];
        let on_ledge = |is_drop: &dyn Fn(Vec3) -> bool| turned_beside(is_drop, [0.0; 18]);
        assert_eq!(on_ledge(&is_right), [ahead, [90.0; 9]].concat());
        assert_eq!(on_ledge(&is_left), [ahead, [-90.0; 9]].concat());
        assert_eq!(on_ledge(&|at| is_right(at) || is_left(at)), [0.0; 18]);
        // Held up on the other side too, it does not go back to the drop, but straight on.
        let held = turned_beside(is_right, [0.0; 27]);
        assert_eq!(held, [ahead, [90.0; 9], ahead].concat());
    }

    // spec NAV-3.12: on a beam with a drop on either side the player does not run to and fro, but
    // goes straight on at the second drop
    #[test]
    fn a_player_on_a_beam_tries_the_way_ahead_again() {
        const RUN: f32 = 320.0;
        const BEAM: f32 = 40.0;
        let mut round = Sidestep::NEW;
        let mut me = Player {
            position: Vec3::ZERO,
            velocity: Vec3::ZERO,
            on_ground: true,
            platform: None,
            platform_position: None,
            is_swimming: false,
            motion: Motion::DECLARED,
            command: EACH_FRAME,
            vitals: Vitals::UNHURT,
        };
        let east = Vec3::new(64.0, 0.0, 0.0);
        let mut turns = Vec::new();
        for _ in 0_u8..60 {
            let command = round.go_round(&me, east, || false, |at| at.y().abs() > BEAM);
            let turn = command.angles[1];
            if turns.last() != Some(&turn) {
                turns.push(turn);
            }
            // The thing ahead stops it, and nothing does to the sides.
            let aside = if turn == 0.0 { 0.0 } else { RUN.copysign(turn) };
            me.velocity = Vec3::new(0.0, aside, 0.0);
            me.position += me.velocity * (1.0 / 72.0);
        }
        assert_eq!(turns.get(..4), Some(&[0.0, -90.0, 90.0, 0.0][..]));
    }
}
