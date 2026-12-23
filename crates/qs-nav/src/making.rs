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

use crate::areas::PlaceId;
use crate::movers::{Scene, is_moving};
use crate::moves::{Move, Travel};

/// `FL_ONGROUND`.
const FL_ONGROUND: f32 = 512.0;
/// The `waterlevel` from which a player swims (PHYS-8.4).
const WAIST_DEEP: f32 = 2.0;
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
/// The most frames of a trial that the player waits in, for a thing to come, to take it along or to let
/// it by: ten seconds.
const WAITS: f32 = 720.0;
/// How far a player moves in a frame, at least, not to be still.
const STILL: f32 = 0.2;
/// How far a player goes in a frame at most, unless something sends it.
const SENT: f32 = 60.0;
/// How near a move's start across a player is at it.
const AT_START: f32 = 8.0;
/// The slowest a player is taken to run, to time a move by.
const SLOWEST: f32 = 100.0;
/// How near its end's height a swimmer is at it.
const LEVEL: f32 = 2.0;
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
    /// Whether what it stands on moves.
    pub carried: bool,
    /// Whether it swims: waist deep in a liquid or deeper.
    pub swims: bool,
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
        let depth = match world.edict_field(progs, id.edict(), "waterlevel") {
            Some(QcValue::Float(depth)) => depth,
            Some(_) | None => 0.0,
        };
        let on_ground = (flags / FL_ONGROUND).rem_euclid(2.0) >= 1.0;
        let stands_on = match world.edict_field(progs, id.edict(), "groundentity") {
            Some(QcValue::Entity(under)) => under,
            Some(_) | None => 0,
        };
        let raised = vector("mins")?.z() + PLAYER_FEET;
        let origin = vector("origin")?;
        Some(Self {
            at: origin.with_z(origin.z() + raised),
            velocity: vector("velocity")?,
            on_ground,
            carried: on_ground && stands_on > 0 && is_moving(world, progs, stands_on),
            swims: depth >= WAIST_DEEP,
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
    /// Whether the player still goes to the move's start.
    stage: Stage,
}

/// How far a move being made is (NAV-3.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The player goes over the floor to the move's start.
    ToStart,
    /// It makes the move.
    Making,
}

impl Making {
    /// `made`, from its start.
    #[must_use]
    pub const fn new(made: Move) -> Self {
        Self {
            made,
            holds_jump: false,
            leapt: false,
            stage: Stage::Making,
        }
    }

    /// `made`, from anywhere on the floor that it starts on: the player goes to its start first
    /// (NAV-3.7).
    #[must_use]
    pub const fn from_floor(made: Move) -> Self {
        Self {
            stage: Stage::ToStart,
            ..Self::new(made)
        }
    }

    /// The move being made.
    #[must_use]
    pub const fn made(&self) -> &Move {
        &self.made
    }

    /// Whether the player stands and waits now (NAV-5.5): for the thing that it goes on to to come, or
    /// for the one it stands on to take it along.
    fn waits(&self, scene: &Scene<'_>, me: &Mover) -> bool {
        let at_start = (self.made.start - me.at).with_z(0.0).length() <= AT_START;
        match (self.stage, self.made.travel) {
            (_, Travel::Ride) => at_start || !scene.is_there(self.made.from),
            (Stage::ToStart, _) => {
                !scene.is_there(self.made.from) || (at_start && !scene.is_there(self.made.to))
            }
            (Stage::Making, _) => false,
        }
    }

    /// The command of the next frame, for the player as `me` has it in `scene` (NAV-3.2 to NAV-3.4).
    pub fn command(&mut self, scene: &Scene<'_>, me: &Mover) -> UserCmd {
        if self.waits(scene, me) {
            self.holds_jump = false;
            return UserCmd::default();
        }
        self.steer(me)
    }

    /// The command of a player that does not wait.
    fn steer(&mut self, me: &Mover) -> UserCmd {
        if self.stage == Stage::ToStart && !me.swims {
            let way = (self.made.start - me.at).with_z(0.0);
            if way.length() > AT_START {
                self.holds_jump = false;
                return UserCmd {
                    angles: [0.0, way.y().atan2(way.x()).to_degrees(), 0.0],
                    forward: RUN,
                    ..UserCmd::default()
                };
            }
        }
        self.stage = Stage::Making;
        let end = self.made.end;
        let way = (end - me.at).with_z(0.0);
        let far = way.length();
        let level = (me.at.z() - end.z()).abs() < STEP_HEIGHT;
        let mut forward = RUN;
        if !me.on_ground && !me.swims && me.at.z() > end.z() - STEP_HEIGHT && far > 0.0 {
            // How fast it closes on the end, over how long it falls to it.
            let carried = me.velocity.dot(way) / far * me.falls_for(end.z());
            if carried > far + PAST {
                forward = -RUN;
            }
        }
        let jumps = me.on_ground
            && !self.holds_jump
            && match self.made.travel {
                Travel::Walk | Travel::Fall | Travel::Swim | Travel::ClimbOut | Travel::Ride => {
                    false
                }
                Travel::Jump => !level,
                Travel::Leap => !self.leapt && self.along(me.at) >= self.made.edge,
            };
        self.leapt |= jumps;
        self.holds_jump = jumps;
        // In a liquid it swims up or down to its end's height, and out of it up over the rim.
        let climbs = self.made.travel == Travel::ClimbOut;
        let up = if !me.swims && !climbs {
            0.0
        } else if climbs || me.at.z() < end.z() - LEVEL {
            RUN
        } else if me.at.z() > end.z() + LEVEL {
            -RUN
        } else {
            0.0
        };
        UserCmd {
            angles: [0.0, way.y().atan2(way.x()).to_degrees(), 0.0],
            forward,
            up,
            buttons: if jumps || up > 0.0 { JUMP } else { 0 },
            ..UserCmd::default()
        }
    }

    /// How far along the move `at` is from its start.
    fn along(&self, at: Vec3) -> f32 {
        let (way, _) = (self.made.end - self.made.start).with_z(0.0).normalize();
        (at - self.made.start).with_z(0.0).dot(way)
    }

    /// Whether the player has made the move: it stands on the floor that the move goes to (NAV-3.5).
    #[must_use]
    pub fn is_made(&self, scene: &Scene<'_>, me: &Mover) -> bool {
        (me.on_ground || me.swims) && !me.carried && self.ends_at(scene.place_at(me.at))
    }

    /// Whether a player that has come to rest at `place` has made the move.
    fn ends_at(&self, place: Option<PlaceId>) -> bool {
        (self.stage == Stage::Making || self.made.travel == Travel::Ride)
            && place == Some(self.made.to)
    }

    /// Makes the rest of the move with client `id` in a copy of the game of `scene`, from where the
    /// player is and as it moves now, and leaves that game as it was (NAV-3.7).
    #[must_use]
    pub fn tried(self, scene: &Scene<'_>, id: ClientId) -> Trial {
        self.run(scene, scene.world.clone(), id)
    }

    /// Makes the move in `copy` to its end (NAV-3.6).
    fn run(mut self, scene: &Scene<'_>, mut copy: World, id: ClientId) -> Trial {
        let progs = scene.progs;
        let Some(mut me) = Mover::of(&copy, progs, id) else {
            return Trial::Untried;
        };
        let way = (self.made.start - me.at).with_z(0.0).length() + self.made.across();
        let running = way / me.motion.run_speed(RUN).max(SLOWEST);
        let most = f32::from(FRAMES) + (me.motion.jump_time() + running) * FRAMES_A_SECOND;
        let frametime = f64::from(1.0 / FRAMES_A_SECOND);
        let (mut frames, mut still, mut waited) = (0.0_f32, 0_u16, 0.0_f32);
        while frames < most + waited {
            let now = Scene {
                world: &copy,
                ..*scene
            };
            let waits =
                waited < WAITS && (self.waits(&now, &me) || (still > 0 && now.moves_beside(me.at)));
            let command = self.command(&now, &me);
            copy.set_command(id, command);
            if copy.frame(progs, frametime).is_err() {
                return Trial::Untried;
            }
            frames += 1.0;
            if waits {
                waited += 1.0;
            }
            let Some(now) = Mover::of(&copy, progs, id) else {
                return Trial::Untried;
            };
            let moved = now.at - me.at;
            me = now;
            if has_ended(&mut copy, progs, id) {
                return Trial::LevelEnd;
            }
            if moved.with_z(0.0).length() > SENT {
                // One put in solid, as in a shut door, is back where it was before (PHYS-8.7).
                return if frames < FIRST_FRAME {
                    Trial::Untried
                } else {
                    Trial::Sent(me.at)
                };
            }
            let now = Scene {
                world: &copy,
                ..*scene
            };
            if self.is_made(&now, &me) {
                return Trial::Made(frames / FRAMES_A_SECOND);
            }
            still = if waits {
                still
            } else if moved.length() < STILL {
                still.saturating_add(1)
            } else {
                0
            };
            if still > STILL_FRAMES {
                break;
            }
        }
        Trial::Missed(me.at)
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
    /// Tries it with client `id` in a copy of the game of `scene`, which it leaves as it was (NAV-3.6).
    #[must_use]
    pub fn tried(&self, scene: &Scene<'_>, id: ClientId) -> Trial {
        let progs = scene.progs;
        let mut copy = scene.world.clone();
        let Some(before) = Mover::of(&copy, progs, id) else {
            return Trial::Untried;
        };
        if !self.place(&mut copy, progs, id, &before) {
            return Trial::Untried;
        }
        Making::new(*self).run(scene, copy, id)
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
            Travel::Walk
            | Travel::Jump
            | Travel::Fall
            | Travel::Swim
            | Travel::ClimbOut
            | Travel::Ride => Vec3::ZERO,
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
