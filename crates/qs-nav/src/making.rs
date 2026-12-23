// SPDX-License-Identifier: GPL-3.0-or-later

//! How a move is made (NAV-3), and whether it can be: the same routine makes a move for a bot and
//! tries it in a copy of the game. Quake III tries a jump so before it keeps it
//! (`AAS_PredictClientMovement`), with movement code of its own; here it is the game's.
//!
//! Implements NAV-3.

#[cfg(test)]
mod tests;

use qc_progs::Progs;
use qs_sim::{ClientId, Motion, PLAYER_FEET, QcValue, STEP_HEIGHT, UserCmd, World};
use qs_units::Vec3;

use crate::moves::{Move, Travel};

/// `FL_ONGROUND`.
const FL_ONGROUND: f32 = 512.0;
/// The speed a player asks for, more than any game lets it run at.
const RUN: f32 = 400.0;
/// The button a jump holds.
const JUMP: u8 = 2;
/// The frames of a second of a trial.
const FRAMES_A_SECOND: f32 = 72.0;
/// The most frames of a trial besides those a jump is in the air: over two seconds.
const FRAMES: u16 = 160;
/// Under this many frames, a trial has run one.
const FIRST_FRAME: f32 = 1.5;
/// How many frames in a row a player may stand still before the trial has failed.
const STILL_FRAMES: u16 = 40;
/// How far a player moves in a frame, at least, not to be still.
const STILL: f32 = 0.2;
/// How far a player goes in a frame at most, unless something sends it.
const SENT: f32 = 60.0;
/// How near its end across, and how near in height, a player has made a move.
const ARRIVED: f32 = 12.0;
/// The same for a leap, which lands at a run.
const LANDED: f32 = 24.0;
/// How near its end across a player lets go, at its height.
const THERE: f32 = 3.0;
/// How far past its end a player in the air may be carried before it runs back.
const PAST: f32 = 8.0;

/// What a move is made from: how the player is moving now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mover {
    /// Where it is, [`PLAYER_FEET`] over its feet whatever its game (NAV-3.1).
    pub at: Vec3,
    /// How fast it moves.
    pub velocity: Vec3,
    /// Whether it stands on something.
    pub on_ground: bool,
    /// The numbers the level moves it by.
    pub motion: Motion,
}

impl Mover {
    /// Client `id` of `world`, `None` when it has no player.
    #[must_use]
    pub fn of(world: &World, progs: &Progs<'_>, id: ClientId) -> Option<Self> {
        let vector = |name| match world.edict_field(progs, id.edict(), name) {
            Some(QcValue::Vector(value)) => Some(Vec3::from_array(value)),
            Some(_) | None => None,
        };
        let flags = match world.edict_field(progs, id.edict(), "flags") {
            Some(QcValue::Float(flags)) => flags,
            Some(_) | None => return None,
        };
        let raised = vector("mins")?.z() + PLAYER_FEET;
        let origin = vector("origin")?;
        Some(Self {
            at: origin.with_z(origin.z() + raised),
            velocity: vector("velocity")?,
            on_ground: (flags / FL_ONGROUND).rem_euclid(2.0) >= 1.0,
            motion: world.motion(),
        })
    }

    /// How long it takes to fall from here to `height`, 0 when it is never there.
    fn falls_for(&self, height: f32) -> f32 {
        let gravity = self.motion.gravity;
        let up = self.velocity.z();
        let peak = up * up + 2.0 * gravity * (self.at.z() - height);
        if gravity <= 0.0 || peak < 0.0 {
            0.0
        } else {
            (up + peak.sqrt()) / gravity
        }
    }
}

/// A move being made (NAV-3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Making {
    made: Move,
    /// Whether the last command held the jump, which the game wants let go before the next.
    holds_jump: bool,
    /// Whether a leap has left the ground.
    leapt: bool,
}

impl Making {
    /// `made`, from its start.
    #[must_use]
    pub const fn new(made: Move) -> Self {
        Self {
            made,
            holds_jump: false,
            leapt: false,
        }
    }

    /// The move being made.
    #[must_use]
    pub const fn made(&self) -> &Move {
        &self.made
    }

    /// The command of the next frame, for the player as `me` has it (NAV-3.2 to NAV-3.4).
    pub fn command(&mut self, me: &Mover) -> UserCmd {
        let end = self.made.end;
        let way = (end - me.at).with_z(0.0);
        let far = way.length();
        let level = (me.at.z() - end.z()).abs() < STEP_HEIGHT;
        let mut forward = if far < THERE && level { 0.0 } else { RUN };
        if !me.on_ground && me.at.z() > end.z() - STEP_HEIGHT && far > 0.0 {
            // How fast it closes on the end, over how long it falls to it.
            let carried = me.velocity.dot(way) / far * me.falls_for(end.z());
            if carried > far + PAST {
                forward = -RUN;
            }
        }
        let jumps = me.on_ground
            && !self.holds_jump
            && match self.made.travel {
                Travel::Walk | Travel::Fall => false,
                Travel::Jump => !level,
                Travel::Leap => !self.leapt && self.along(me.at) >= self.made.edge,
            };
        self.leapt |= jumps;
        self.holds_jump = jumps;
        UserCmd {
            angles: [0.0, way.y().atan2(way.x()).to_degrees(), 0.0],
            forward,
            buttons: if jumps { JUMP } else { 0 },
            ..UserCmd::default()
        }
    }

    /// How far along the move `at` is from its start.
    fn along(&self, at: Vec3) -> f32 {
        let (way, _) = (self.made.end - self.made.start).with_z(0.0).normalize();
        (at - self.made.start).with_z(0.0).dot(way)
    }

    /// Whether the player has made the move (NAV-3.5).
    #[must_use]
    pub fn is_made(&self, me: &Mover) -> bool {
        let off = me.at - self.made.end;
        let near = match self.made.travel {
            Travel::Walk | Travel::Jump | Travel::Fall => ARRIVED,
            Travel::Leap => LANDED,
        };
        me.on_ground && off.with_z(0.0).length() < near && off.z().abs() < near
    }
}

/// What a trial of a move came to (NAV-3.6).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trial {
    /// The player made it, in so many seconds.
    Made(f32),
    /// The player ended here instead.
    Missed(Vec3),
    /// Something sent the player here, as a teleporter does.
    Sent(Vec3),
    /// The level ended.
    LevelEnd,
    /// The game did not put the player at the start, or stopped.
    Untried,
}

impl Move {
    /// Tries it with client `id` in a copy of `world`, which it leaves as it was (NAV-3.6).
    #[must_use]
    pub fn tried(&self, world: &World, progs: &Progs<'_>, id: ClientId) -> Trial {
        let mut copy = world.clone();
        let Some(before) = Mover::of(&copy, progs, id) else {
            return Trial::Untried;
        };
        if !self.place(&mut copy, progs, id, &before) {
            return Trial::Untried;
        }
        let mut making = Making::new(*self);
        let aloft = before.motion.jump_time() * FRAMES_A_SECOND;
        let most = f32::from(FRAMES) + aloft;
        let frametime = f64::from(1.0 / FRAMES_A_SECOND);
        let (mut frames, mut still) = (0.0_f32, 0_u16);
        let mut last = self.start;
        while frames < most {
            let Some(me) = Mover::of(&copy, progs, id) else {
                return Trial::Untried;
            };
            copy.set_command(id, making.command(&me));
            if copy.frame(progs, frametime).is_err() {
                return Trial::Untried;
            }
            frames += 1.0;
            let Some(now) = Mover::of(&copy, progs, id) else {
                return Trial::Untried;
            };
            let moved = now.at - me.at;
            last = now.at;
            if has_ended(&mut copy, progs, id) {
                return Trial::LevelEnd;
            }
            if moved.with_z(0.0).length() > SENT {
                // One put in solid, as in a shut door, is back where it was before (PHYS-8.7).
                return if frames < FIRST_FRAME {
                    Trial::Untried
                } else {
                    Trial::Sent(now.at)
                };
            }
            if making.is_made(&now) {
                return Trial::Made(frames / FRAMES_A_SECOND);
            }
            still = if moved.length() < STILL {
                still.saturating_add(1)
            } else {
                0
            };
            if still > STILL_FRAMES {
                break;
            }
        }
        Trial::Missed(last)
    }

    /// Puts the player at its start, at rest or, for a leap, at the run it needs; false when the
    /// game does not take it.
    fn place(&self, world: &mut World, progs: &Progs<'_>, id: ClientId, before: &Mover) -> bool {
        let Some(QcValue::Vector([_, _, height])) = world.edict_field(progs, id.edict(), "origin")
        else {
            return false;
        };
        let raised = before.at.z() - height;
        let origin = self.start.with_z(self.start.z() - raised);
        let velocity = match self.travel {
            Travel::Walk | Travel::Jump | Travel::Fall => Vec3::ZERO,
            Travel::Leap => {
                let (way, _) = (self.end - self.start).with_z(0.0).normalize();
                way * before.motion.run_speed(RUN)
            }
        };
        [("origin", origin), ("velocity", velocity)]
            .into_iter()
            .all(|(field, value)| {
                let value = QcValue::Vector(value.get());
                world
                    .set_field_value(progs, id.edict(), field, &value)
                    .is_ok()
            })
    }
}

/// Whether the level has ended for client `id`: another is to load, or the intermission holds the
/// player, as id's `execute_changelevel` does ("`other.movetype = MOVETYPE_NONE;`", "`other.solid =
/// SOLID_NOT;`").
fn has_ended(world: &mut World, progs: &Progs<'_>, id: ClientId) -> bool {
    let is_zero = |name| matches!(world.edict_field(progs, id.edict(), name), Some(QcValue::Float(value)) if value.abs() < 1.0);
    (is_zero("movetype") && is_zero("solid")) || world.take_host_command().is_some()
}
