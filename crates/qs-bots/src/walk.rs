// SPDX-License-Identifier: GPL-3.0-or-later

//! A route walked place by place (BOT-4.1, BOT-4.4): the places come to, the stride toward the
//! next and whether the walker is stuck. A bot's mind walks its route with it, and an agent's
//! `go_to` the player's (AGPLAY-4).
//!
//! Implements BOT-4.4, and BOT-4.1's check for a walker that has not moved.

use qs_sim::Body;

use crate::aim::angles_to;
use crate::mind::{FL_ONGROUND, apart, distance, has_flag, standing};

/// How long a walker has to move [`STUCK_DISTANCE`] before it is stuck (BOT-4.1).
const STUCK_TIME: f64 = 2.0;
/// How far a walker moves in [`STUCK_TIME`] not to be stuck (BOT-4.1).
const STUCK_DISTANCE: f32 = 32.0;
/// How near across, and how far below or a step above, a place is come to (BOT-4.4).
pub(crate) const REACHED_ACROSS: f32 = 24.0;
pub(crate) const REACHED_HEIGHT: f32 = 48.0;
/// The highest step a player walks up (`STEPSIZE`, PHYS-6).
pub(crate) const STEP: f32 = 18.0;
/// The highest ledge a jump reaches, and how near across a walker jumps for one (BOT-4.4).
const JUMP_HEIGHT: f32 = 48.0;
const JUMP_NEAR: f32 = 64.0;
/// A move of the graph longer than a pace or two across is a leap across a gap (BOT-4.4).
const GAP: f32 = 40.0;
/// `waterlevel` 2, waist deep, from which a walker swims up (BOT-4.4).
const WAIST_DEEP: f32 = 2.0;

/// Whether a stride jumps (BOT-4.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leap {
    /// It runs.
    Run,
    /// It jumps: up a ledge or across a gap.
    Jump,
}

/// Whether a stride swims up (BOT-4.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swim {
    /// It does not.
    Level,
    /// Waist deep with the next place above, it swims up.
    Up,
}

/// A walker's move toward the next place of its route (BOT-4.4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stride {
    /// On a lift going up, under the next place, it waits.
    Wait,
    /// It runs toward a point, jumping or swimming up as the way there asks.
    Run {
        /// The next place of the route.
        toward: [f32; 3],
        /// The yaw, in degrees, from the walker's origin to it, which a player faces to run
        /// at it straight ahead.
        yaw: f32,
        /// Whether it jumps.
        leap: Leap,
        /// Whether it swims up.
        swim: Swim,
    },
}

/// How a walker's moving went since it was last checked (BOT-4.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// It is not yet time to check, or it moved far enough.
    Moving,
    /// It moved less than [`STUCK_DISTANCE`] in [`STUCK_TIME`].
    Stuck,
}

/// What the walker's last stride held of the jump (BOT-4.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    /// The jump is let go.
    Nothing,
    /// The jump is held for this place of the route, from the ground.
    JumpFor(usize),
    /// The jump is held for this place of the route, and the walker has left the ground.
    FlownFor(usize),
    /// The jump is held for a place of a route walked before.
    JumpBefore,
}

/// A route and the place of it walked to next, with where and when the walker was last checked
/// for moving (BOT-4.4, BOT-4.6), and what it holds of the jump (BOT-4.7).
#[derive(Clone, Debug)]
pub struct Walk {
    route: Vec<[f32; 3]>,
    next: usize,
    /// When and where it was last checked; `None` before its first check, which only notes
    /// them.
    moved: Option<(f64, [f32; 3])>,
    held: Held,
}

impl Default for Walk {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Walk {
    /// A walk of `route` from its first place.
    #[must_use]
    pub const fn new(route: Vec<[f32; 3]>) -> Self {
        Self {
            route,
            next: 0,
            moved: None,
            held: Held::Nothing,
        }
    }

    /// The route walked from its first place from now on, as a walk chosen afresh.
    pub fn follow(&mut self, route: Vec<[f32; 3]>) {
        self.route = route;
        self.next = 0;
        self.held = match self.held {
            Held::Nothing => Held::Nothing,
            Held::JumpFor(_) | Held::FlownFor(_) | Held::JumpBefore => Held::JumpBefore,
        };
    }

    /// The route, every place of it.
    #[must_use]
    pub fn route(&self) -> &[[f32; 3]] {
        &self.route
    }

    /// The place walked to next, `None` once every place was come to.
    #[must_use]
    pub fn next_place(&self) -> Option<[f32; 3]> {
        self.route.get(self.next).copied()
    }

    /// Whether every place of the route was come to, or it has none.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.next >= self.route.len()
    }

    /// Takes the places of the route `me` has come to (BOT-4.4): within [`REACHED_ACROSS`]
    /// across, and no more than a step above where it stands nor [`REACHED_HEIGHT`] below.
    pub fn advance(&mut self, me: &Body) {
        while let Some(point) = self.next_place() {
            let (across, up) = apart(standing(me), point);
            if across <= REACHED_ACROSS && (-REACHED_HEIGHT..=STEP).contains(&up) {
                self.next = self.next.saturating_add(1);
            } else {
                break;
            }
        }
    }

    /// Whether `me` is stuck at `time` (BOT-4.1): checked every [`STUCK_TIME`], it moved less
    /// than [`STUCK_DISTANCE`] since the last check, with a route to walk. The first check only
    /// notes where it stands, so a walker is never measured from a place it never was.
    pub fn progress(&mut self, time: f64, me: &Body) -> Progress {
        let since = self.moved.map_or(0.0, |(when, _)| when);
        if time - since < STUCK_TIME {
            return Progress::Moving;
        }
        let Some((_, at)) = self.moved else {
            // The first check only notes where it starts from.
            self.moved = Some((time, me.origin));
            return Progress::Moving;
        };
        let stuck = distance(at, me.origin) < STUCK_DISTANCE && !self.route.is_empty();
        self.moved = Some((time, me.origin));
        if stuck {
            Progress::Stuck
        } else {
            Progress::Moving
        }
    }

    /// The stride `me` makes toward the next place (BOT-4.4), `None` once every place
    /// was come to: it waits under the place on a lift going up; it jumps for a ledge above a
    /// step within a jump's height and reach, or across a gap the graph leapt, letting the
    /// jump held for another place go first (BOT-4.7); waist deep it swims up to a place above.
    #[must_use]
    pub fn stride(&mut self, me: &Body) -> Option<Stride> {
        let point = self.next_place()?;
        let (across, up) = apart(standing(me), point);
        if up > JUMP_HEIGHT && across <= REACHED_ACROSS {
            return Some(Stride::Wait);
        }
        let ledge = up > STEP && up <= JUMP_HEIGHT && across <= JUMP_NEAR;
        let gap = self
            .next
            .checked_sub(1)
            .and_then(|before| self.route.get(before))
            .is_some_and(|&from| apart(from, point).0 > GAP);
        let leap = if ledge || gap {
            self.press_jump(me)
        } else {
            self.held = Held::Nothing;
            Leap::Run
        };
        let swim = if me.waterlevel >= WAIST_DEEP && up > 0.0 {
            Swim::Up
        } else {
            Swim::Level
        };
        let [_, yaw] = angles_to(me.origin, point);
        Some(Stride::Run {
            toward: point,
            yaw,
            leap,
            swim,
        })
    }

    /// The jump toward the next place (BOT-4.7): pressed on the ground when nothing is held,
    /// and held for that place in the air; let go when it is held for another place, or when
    /// the walker lands again short of the place, so a later stride presses it anew.
    fn press_jump(&mut self, me: &Body) -> Leap {
        let grounded = has_flag(me, FL_ONGROUND);
        match self.held {
            Held::JumpFor(place) if place == self.next => {
                if !grounded {
                    self.held = Held::FlownFor(place);
                }
                Leap::Jump
            }
            Held::FlownFor(place) if place == self.next && !grounded => Leap::Jump,
            Held::Nothing if grounded => {
                self.held = Held::JumpFor(self.next);
                Leap::Jump
            }
            Held::Nothing => Leap::Run,
            Held::JumpFor(_) | Held::FlownFor(_) | Held::JumpBefore => {
                self.held = Held::Nothing;
                Leap::Run
            }
        }
    }
}
