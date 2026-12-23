// SPDX-License-Identifier: GPL-3.0-or-later

//! Going round what stands in the way on a floor (NAV-3.10): a crate, a monster, another player.
//! Quake III's bot goes sideward when it is blocked, and the other way when it cannot
//! (`BotAIBlocked`).
//!
//! Implements NAV-3.

use qs_sim::UserCmd;
use qs_units::Vec3;

use crate::making::Mover;

/// The speed a player asks for, more than any game lets it run at.
const RUN: f32 = 400.0;
/// Under this speed along its way a player is held up.
const HELD_UP: f32 = 40.0;
/// How many frames in a row it is held up for before it goes to the side.
const BLOCKED: u8 = 8;
/// How many frames it then goes to the side for: about 90 units at Quake's 320 a second.
const ASIDE: u8 = 20;

/// The side that a player goes round a thing on.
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Round {
    side: Side,
    /// How many frames in a row it has been held up.
    blocked: u8,
    /// How many frames it still goes to the side.
    aside: u8,
}

impl Round {
    /// Held up by nothing yet.
    pub(crate) const NEW: Self = Self {
        side: Side::Right,
        blocked: 0,
        aside: 0,
    };

    /// The command of a player that runs along `way`. What `is_let_by` says is waited for: a thing
    /// beside it that moves, as a door that opens.
    pub(crate) fn command(
        &mut self,
        me: &Mover,
        way: Vec3,
        is_let_by: impl FnOnce() -> bool,
    ) -> UserCmd {
        let is_aside = self.aside > 0;
        let runs = if is_aside { self.side.of(way) } else { way };
        let (ahead, _) = runs.with_z(0.0).normalize();
        if me.is_in_the_air() || me.velocity.dot(ahead) >= HELD_UP || is_let_by() {
            self.blocked = 0;
        } else {
            self.blocked = self.blocked.saturating_add(1);
        }
        self.aside = self.aside.saturating_sub(1);
        if self.blocked > BLOCKED {
            if is_aside {
                self.side = self.side.other();
            }
            self.blocked = 0;
            self.aside = ASIDE;
        }
        UserCmd {
            angles: [0.0, runs.y().atan2(runs.x()).to_degrees(), 0.0],
            forward: RUN,
            ..UserCmd::default()
        }
    }
}
