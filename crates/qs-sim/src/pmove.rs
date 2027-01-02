// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/pmove.c, PM_ClipVelocity, PM_FlyMove, PM_GroundMove, PM_Friction, PM_Accelerate, PM_AirAccelerate, PM_WaterMove, PM_AirMove, PM_CatagorizePosition, JumpButton, CheckWaterJump, NudgePosition, SpectatorMove, PlayerMove
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pmove.c, PM_AddTouchedEnt, PM_PlayerTracePortals, PM_SlideMove, PM_StepSlideMove, PM_Friction, PM_Accelerate, PM_AirAccelerate, PM_WaterMove, PM_FlyMove, PM_LadderMove, PM_AirMove, PM_CategorizePosition, PM_CheckJump, PM_CheckWaterJump, PM_NudgePosition, PM_SpectatorMove, PM_PlayerMove

//! The move of a player by its command alone, with no QuakeC (`docs/spec/quakeworld.md`, QW-10): a
//! QuakeWorld server makes it, and the client predicts the same move.
//!
//! FTEQW moves every game's players by it, with additions of its own: another way down, ladders,
//! walls to walk on and portals (FTEBI-21.47 to 21.56). Where the two engines differ in what they
//! both do, [`MoveRules`] says whose way it is.

mod physents;
mod settings;

use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::{Axis, Bounds, Vec3};

use crate::collision::{CONTENTS_EMPTY, CONTENTS_SOLID, HULL1, Trace};
use crate::physics::{BLOCKED_FLOOR, BLOCKED_WALL};
use crate::player::angle_vectors;
use crate::player::motion::JUMP_SPEED;

pub(crate) use physents::MAX_PHYSENTS;
pub use physents::{
    Crossing, Fit, PhysEnt, PhysEnts, PmoveGlobals, PointContents, Shape, Surroundings,
};
pub(crate) use settings::to_eighth;
pub use settings::{Coordinates, EdgeLook, Kind, MoveRules, MoveSettings, MoveVars, WallJump};

/// `player_mins`, the player's box below its origin (QW-10.1).
pub const PLAYER_MINS: Vec3 = HULL1.mins();
/// `player_maxs`, the player's box above its origin (QW-10.1).
pub const PLAYER_MAXS: Vec3 = HULL1.maxs();
/// `BUTTON_JUMP`, the command's jump button (QW-10.7).
pub(crate) const BUTTON_JUMP: u8 = 2;
/// `STOP_EPSILON`: a clipped velocity component nearer 0 than this stops (QW-10.4).
const STOP_EPSILON: f64 = 0.1;
/// `MAX_CLIP_PLANES`, the planes one slide goes along (QW-10.4).
const MAX_CLIP_PLANES: usize = 5;
/// `numbumps = 4;`, the traces one slide makes (QW-10.4).
const NUM_BUMPS: usize = 4;
/// `BLOCKED_OTHER`: a slope too steep to stand on stopped the slide (FTEBI-21.50).
const BLOCKED_OTHER: i32 = 4;
/// A plane that faces up less than this is too steep to stand on (QW-10.6).
const FLOOR_NORMAL: f64 = 0.7;
/// `if (pmove.velocity[2] > 180)`: moving up faster than this is off the ground (QW-10.6).
const LEAVING_GROUND: f32 = 180.0;
/// `if (wishspd > 30)`, the most an air move accelerates toward (QW-10.8).
const AIR_WISH: f32 = 30.0;
/// `wishspeed *= 0.7;`, a swimmer's share of the wished speed (QW-10.9).
const WATER_SPEED: f64 = 0.7;
/// `stop[2] = start[2] - 34;`, how far below the leading edge friction looks for ground
/// (QW-10.10).
const EDGE_DROP: f32 = 34.0;
/// `vel[0]/speed*16`, how far ahead friction looks for an edge (QW-10.10).
const EDGE_AHEAD: f32 = 16.0;
/// `drop = control*movevars.friction*frametime*6;`, on a ladder (FTEBI-21.52).
const LADDER_FRICTION: f32 = 6.0;
/// `friction = movevars.friction*1.5;`, a spectator's extra friction (QW-10.12).
const SPECTATOR_FRICTION: f64 = 1.5;
/// `if (pmove.velocity[2] < -180)`: falling faster than this stays in the water (QW-10.11).
const WATER_JUMP_FALL: f32 = -180.0;
/// `VectorMA (pmove.origin, 24, flatforward, spot);`, how far ahead a player looks for what it can
/// climb (QW-10.11, FTEBI-21.55).
const CLIMB_AHEAD: f32 = 24.0;
/// The heights above the origin a water jump tests for a wall, then for air (QW-10.11).
const WATER_JUMP_RISE: [f32; 2] = [8.0, 24.0];
/// `spot[2] += 2;`, where FTEQW looks for the wall again (FTEBI-21.53).
const WATER_JUMP_AGAIN: f32 = 2.0;
/// A water jump's forward speed, upward speed and the time it lasts (QW-10.11).
const WATER_JUMP: [f32; 3] = [50.0, 310.0, 2.0];
/// How far a player's origin and its eyes are above its feet (QW-10.6, FTEBI-21.55).
const ORIGIN_HEIGHT: f32 = 24.0;
const EYES_HEIGHT: f32 = 24.0 + 22.0;
/// `static int sign[3] = {0, -1, 1};` by `1.0/8`, the nudges tried in order (QW-10.3).
const NUDGES: [f32; 3] = [0.0, -1.0 / 8.0, 1.0 / 8.0];
/// `nudged[z] + (2/8.0)`, the further ones (FTEBI-21.48).
const NUDGE_FURTHER: f32 = 2.0 / 8.0;
/// `pmove.cmd.msec * 0.001`, a millisecond in seconds (QW-10.1).
const MSEC: f64 = 0.001;
/// `(player_mins[2] + player_maxs[2])*0.5`: the middle of the player's box (QW-10.6). It is also what
/// a number has added before its part after the point is cut, to go to the nearest.
pub(crate) const HALF: f64 = 0.5;
/// The water level with the waist under, from which the player swims (QW-10.6).
const WATERLEVEL_WAIST: u8 = 2;
/// The water level with the eyes under (QW-10.6).
const WATERLEVEL_EYES: u8 = 3;
/// `!pmove.cmd.forwardmove && !pmove.cmd.sidemove && !pmove.cmd.upmove` (QW-10.9).
const NO_MOVE: [i16; 3] = [0; 3];
/// The straight way down.
pub(crate) const DOWN: Vec3 = Vec3::new(0.0, 0.0, -1.0);
/// `Length(pmove.velocity)>200`, the slowest that a player jumps off a wall (FTEBI-21.50).
const WALL_JUMP_SPEED: f32 = 200.0;
/// `DotProduct(pmove.velocity,pmove.velocity) > 1000*1000`: a player this fast in the air steps as
/// one on the ground does (FTEBI-21.54).
const WIND_SPEED: f32 = 1000.0;
/// `scale = 1 - 0.01*(pmove.origin[2] - original[2]);`, what a step in the air costs of the speed
/// (FTEBI-21.51).
const STEP_COST: f64 = 0.01;
/// `wishvel[2] >= 100`, a wish to climb this fast is ten times as fast (FTEBI-21.53).
const CLIMB_SPEED: f32 = 100.0;
const CLIMB_SCALE: f32 = 10.0;
/// A look straight down or up, which is taken as one a little off it (FTEBI-21.54).
const STRAIGHT: f32 = 90.0;
const OFF_STRAIGHT: f64 = 0.99;
/// `VectorMA(pmove.origin, -48, up, point);`, how far a player that walks on walls looks for one
/// (FTEBI-21.55).
const WALL_REACH: f32 = 48.0;
/// `DotProduct(pmove.velocity, groundplane.normal) < -0.1`: into the ground (FTEBI-21.53).
const INTO_GROUND: f64 = -0.1;
/// How fast a fall is whose landing turns it along the ground (FTEBI-21.55).
const HARD_FALL: f32 = -300.0;
/// `if (pmove.jump_msec > 50)`: how long after a jump another may follow while the button is held
/// (FTEBI-21.53).
const JUMP_TIME: i32 = 50;

/// `usercmd_t`, a client's command as the server reads it (QW-11.1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MoveCmd {
    /// `msec`, the time the command moves for.
    pub msec: u8,
    /// `angles`, the view.
    pub angles: [f32; 3],
    /// `forwardmove`, `sidemove` and `upmove`.
    pub moves: [i16; 3],
    /// `buttons`.
    pub buttons: u8,
    /// `impulse`.
    pub impulse: u8,
}

impl MoveCmd {
    /// `forwardmove`, `sidemove` or `upmove` as the float id's arithmetic promotes it to.
    fn axis(self, n: usize) -> f32 {
        self.moves.get(n).map_or(0.0, |&m| f32::from(m))
    }

    /// Where its first two moves go for a player that looks `forward`.
    fn level_wish(self, forward: Vec3, right: Vec3) -> Vec3 {
        forward * self.axis(0) + right * self.axis(1)
    }

    fn rise(self) -> f32 {
        self.axis(2)
    }

    const fn holds_jump(self) -> bool {
        self.buttons & BUTTON_JUMP != 0
    }
}

/// What a player ran into, and the velocity it did so at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    /// `touchindex`: its place among the physents.
    pub physent: usize,
    /// `touchvel`.
    pub velocity: Vec3,
}

/// A wish to go one way at a speed.
#[derive(Clone, Copy)]
struct Wish {
    way: Vec3,
    speed: f32,
}

impl Wish {
    /// The wish to go at `velocity`, no faster than `most`: "clamp to server defined max speed".
    fn of(velocity: Vec3, most: f32) -> Self {
        let (way, speed) = velocity.normalize();
        Self {
            way,
            speed: if speed > most { most } else { speed },
        }
    }
}

/// Whether a step is made from the ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Footing {
    Ground,
    Air,
}

/// What a player did at the planes it met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slid {
    /// It goes on along them.
    Along,
    Stopped,
    /// It jumped or bounced off one.
    Bounced,
}

/// `playermove_t` and pmove.c's globals (QW-10): one player's move.
#[derive(Debug)]
pub struct PlayerMove<S> {
    /// `physents`, the world first.
    pub around: S,
    /// `movevars`.
    pub vars: MoveVars,
    /// `cmd`.
    pub cmd: MoveCmd,
    /// `dead` and `spectator`, or `pm_type`.
    pub kind: Kind,
    /// `player_mins` and `player_maxs`.
    pub size: Bounds,
    /// `origin`, the player's box's centre as the player hull sees it.
    pub origin: Vec3,
    /// `angles`.
    pub angles: [f32; 3],
    /// `velocity`.
    pub velocity: Vec3,
    /// `gravitydir`: the player's way down.
    pub down: Vec3,
    /// `safeorigin`: the last place known to be free (FTEBI-21.48).
    pub safe: Option<Vec3>,
    /// `oldbuttons`, whose [`BUTTON_JUMP`] is FTEQW's `jump_held`.
    pub oldbuttons: u8,
    /// `jump_msec`: how long ago the last jump was, 0 when that no longer matters.
    pub jump_msec: i32,
    /// `waterjumptime`.
    pub waterjumptime: f32,
    /// What the move touched, in order.
    pub touches: Vec<Touch>,
    /// `onground`, the physent stood on.
    pub onground: Option<usize>,
    /// `waterlevel`, 0 to 3.
    pub waterlevel: u8,
    /// `watertype`.
    pub watertype: i32,
    /// `onladder`.
    pub on_ladder: bool,
    /// How fast a player swims up in what it is in.
    swim_up: f32,
    /// `groundplane.normal`.
    ground_normal: Vec3,
    frametime: f32,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
}

impl<S: Surroundings> PlayerMove<S> {
    /// A move past what is `around`, its ground and water as `globals` left them.
    pub fn new(around: S, globals: &PmoveGlobals) -> Self {
        Self {
            around,
            vars: MoveVars::default(),
            cmd: MoveCmd::default(),
            kind: Kind::Normal,
            size: HULL1,
            origin: Vec3::ZERO,
            angles: Vec3::ZERO.get(),
            velocity: Vec3::ZERO,
            down: DOWN,
            safe: None,
            oldbuttons: 0,
            jump_msec: 0,
            waterjumptime: 0.0,
            touches: Vec::new(),
            onground: globals.onground,
            waterlevel: globals.waterlevel,
            watertype: globals.watertype,
            on_ladder: false,
            swim_up: 0.0,
            ground_normal: Vec3::ZERO,
            frametime: 0.0,
            forward: Vec3::ZERO,
            right: Vec3::ZERO,
            up: Vec3::ZERO,
        }
    }

    /// `PlayerMove` (QW-10.1): the command's move, leaving the origin, angles and velocity
    /// moved, the ground and water found where it ends, and what it touched.
    ///
    /// # Errors
    ///
    /// The surroundings' own.
    pub fn player_move(&mut self) -> Result<(), S::Error> {
        self.frametime = double_to_float(f64::from(self.cmd.msec) * MSEC);
        self.touches.clear();
        if self.kind == Kind::Still {
            (self.forward, self.right, self.up) = angle_vectors(self.angles);
            return self.categorize_position();
        }
        match self.vars.rules {
            MoveRules::QuakeWorld => {}
            MoveRules::Fteqw => self.angles = self.cmd.angles,
        }
        (self.forward, self.right, self.up) = angle_vectors(self.angles);
        if matches!(self.kind, Kind::Spectator | Kind::OldSpectator) {
            self.spectator_move();
            match self.vars.rules {
                MoveRules::QuakeWorld => {}
                MoveRules::Fteqw => self.onground = None,
            }
            return Ok(());
        }
        self.nudge_position()?;
        // "take angles directly from command"
        self.angles = self.cmd.angles;
        self.categorize_position()?;
        if self.vars.settings.auto_bunny && self.onground.is_none() {
            self.oldbuttons &= !BUTTON_JUMP;
        }
        if self.waterlevel == WATERLEVEL_WAIST && self.kind != Kind::Fly {
            self.check_water_jump()?;
        }
        self.time_jumps();
        if !self.vars.settings.bunny_friction {
            self.check_jump();
        }
        self.friction()?;
        if self.waterlevel >= WATERLEVEL_WAIST {
            self.water_move()?;
        } else if self.kind.flies() {
            self.free_move()?;
        } else if self.on_ladder {
            self.ladder_move()?;
        } else {
            self.air_move()?;
        }
        if self.vars.settings.bunny_friction {
            self.check_jump();
        }
        self.categorize_position()?;
        match self.vars.rules {
            MoveRules::QuakeWorld => {}
            MoveRules::Fteqw => {
                if self.onground.is_some() && self.rises() < HARD_FALL {
                    self.turn_along_ground();
                }
            }
        }
        Ok(())
    }

    /// The times since the player jumped, out of the water or from the ground.
    fn time_jumps(&mut self) {
        if self.rises() < 0.0 {
            self.waterjumptime = 0.0;
        }
        match self.vars.rules {
            // `JumpButton` has the rest of it.
            MoveRules::QuakeWorld => {}
            MoveRules::Fteqw => {
                if self.kind == Kind::Dead {
                    self.waterjumptime = 0.0;
                }
                self.time_water_jump();
            }
        }
        if self.jump_msec != 0 {
            let since = self.jump_msec.saturating_add(i32::from(self.cmd.msec));
            self.jump_msec = if since > JUMP_TIME { 0 } else { since };
        }
    }

    fn time_water_jump(&mut self) {
        if self.waterjumptime != 0.0 {
            self.waterjumptime -= self.frametime;
            if self.waterjumptime < 0.0 {
                self.waterjumptime = 0.0;
            }
        }
    }

    /// How fast the player goes up, by its own way down.
    fn rises(&self) -> f32 {
        -self.down.dot(self.velocity)
    }

    /// `v` made to go at `speed` along the player's way down. FTEQW's `VectorMA` works it out part
    /// by part, each from the parts before it as they have become.
    fn falling_at(&self, mut v: Vec3, speed: f32) -> Vec3 {
        match self.vars.rules {
            MoveRules::QuakeWorld => v.with_z(0.0 - speed),
            MoveRules::Fteqw => {
                for axis in Axis::ALL {
                    v[axis] += (speed - v.dot(self.down)) * self.down[axis];
                }
                v
            }
        }
    }

    /// Makes the player go down at `speed`.
    fn fall_at(&mut self, speed: f32) {
        self.velocity = self.falling_at(self.velocity, speed);
    }

    /// Whether a plane can be stood on, by how far it faces up.
    fn is_floor(&self, normal: Vec3) -> bool {
        f64::from(-self.down.dot(normal)) >= FLOOR_NORMAL
    }

    /// Turns a player that goes into the ground it is on along it, unless being on the ground
    /// lasts (FTEBI-21.53).
    fn turn_along_ground(&mut self) {
        let into = f64::from(self.velocity.dot(self.ground_normal)) < INTO_GROUND;
        if into && !self.vars.settings.keeps_ground {
            self.velocity = clip_velocity(self.velocity, self.ground_normal, 1.0);
        }
    }

    /// `PM_AddTouchedEnt`.
    fn touch(&mut self, ent: Option<usize>) {
        let Some(physent) = ent else {
            return;
        };
        if self.touches.last().map(|last| last.physent) != Some(physent) {
            self.touches.push(Touch {
                physent,
                velocity: self.velocity,
            });
        }
    }

    /// The player's own box moved.
    fn trace(&self, start: Vec3, end: Vec3) -> Result<Trace, S::Error> {
        self.around.trace((start, end), self.size)
    }

    /// `PM_TestPlayerPosition`, which also remembers where the player is when `place` is free.
    fn fits(&mut self, place: Vec3) -> Result<bool, S::Error> {
        let fit = self.around.fit(place, self.size)?;
        if fit == Fit::Free {
            self.safe = Some(self.origin);
        }
        Ok(fit != Fit::Blocked)
    }

    /// `PM_PlayerTracePortals` (FTEBI-21.49): the player's move, on through a portal when it meets
    /// one, and how far along the first move the portal was.
    fn trace_through(&mut self, start: Vec3, end: Vec3) -> Result<(Trace, Option<f32>), S::Error> {
        let met = self.trace(start, end)?;
        let Some(ent) = met.ent else {
            return Ok((met, None));
        };
        let crossing = Crossing {
            from: met.endpos,
            rest: end - met.endpos,
            velocity: self.velocity,
            angles: self.angles,
            down: self.down,
        };
        let Some(beyond) = self.around.cross(ent, crossing, self.size)? else {
            return Ok((met, None));
        };
        let mut exit = self.trace(beyond.from, beyond.from + beyond.rest)?;
        exit.endpos = exit.endpos.map(to_eighth);
        if !self.fits(exit.endpos)? {
            return Ok((met, None));
        }
        self.angles = beyond.angles;
        self.velocity = beyond.velocity;
        Ok((exit, (met.fraction != 0.0).then_some(met.fraction)))
    }

    /// `PM_FlyMove`, FTEQW's `PM_SlideMove` (QW-10.4, FTEBI-21.50): up to four traces along the
    /// velocity, sliding along each plane hit, stopping dead in a corner it cannot slide out of.
    /// What stopped it.
    fn slide(&mut self) -> Result<i32, S::Error> {
        let mut original = self.velocity;
        let mut planes: Vec<Vec3> = Vec::with_capacity(MAX_CLIP_PLANES);
        let mut time_left = self.frametime;
        let mut blocked = 0;
        for _ in 0..NUM_BUMPS {
            let end = self.origin.scaled_add(time_left, self.velocity);
            let (trace, portal) = self.trace_through(self.origin, end)?;
            if let Some(along) = portal {
                time_left -= time_left * along;
                original = self.velocity;
                planes.clear();
            }
            if trace.startsolid || trace.allsolid {
                // "entity is trapped in another solid"
                self.velocity = Vec3::ZERO;
                return Ok(BLOCKED_FLOOR | BLOCKED_WALL);
            }
            if trace.fraction > 0.0 {
                // "actually covered some distance"
                self.origin = trace.endpos;
                planes.clear();
            }
            #[expect(clippy::float_cmp, reason = "spec QW-10.4: id tests fraction == 1")]
            let whole = trace.fraction == 1.0;
            if whole {
                break;
            }
            self.touch(trace.ent);
            let normal = trace.plane.normal;
            blocked |= if f64::from(normal.z()) >= FLOOR_NORMAL {
                BLOCKED_FLOOR
            } else if normal.z() == 0.0 {
                BLOCKED_WALL
            } else {
                BLOCKED_OTHER
            };
            time_left -= time_left * trace.fraction;
            if planes.len() >= MAX_CLIP_PLANES {
                // "this shouldn't really happen"
                self.velocity = Vec3::ZERO;
                break;
            }
            planes.push(normal);
            match self.slide_along(&planes, original) {
                Slid::Along if self.velocity.dot(original) > 0.0 => {}
                // "if original velocity is against the original velocity, stop dead"
                Slid::Along | Slid::Stopped => {
                    self.velocity = Vec3::ZERO;
                    break;
                }
                Slid::Bounced => return Ok(blocked),
            }
        }
        if self.waterjumptime != 0.0 {
            self.velocity = original;
        }
        Ok(blocked)
    }

    /// Makes the velocity one that goes along each of `planes`, which it met going at `original`.
    fn slide_along(&mut self, planes: &[Vec3], original: Vec3) -> Slid {
        for (i, plane) in planes.iter().enumerate() {
            if self.jumps_off(*plane, original) {
                return Slid::Bounced;
            }
            self.velocity = clip_velocity(original, *plane, 1.0);
            let others = planes.iter().enumerate().filter(|(j, _)| *j != i);
            if !others
                .into_iter()
                .any(|(_, other)| self.velocity.dot(*other) < 0.0)
            {
                return Slid::Along;
            }
        }
        // "go along the crease"
        let &[first, second] = planes else {
            return Slid::Stopped;
        };
        let crease = first.cross(second);
        self.velocity = crease * crease.dot(self.velocity);
        Slid::Along
    }

    /// Whether the player jumps or bounces off `plane`, which it met going at `original`
    /// (FTEBI-21.50).
    fn jumps_off(&mut self, plane: Vec3, original: Vec3) -> bool {
        match self.vars.settings.wall_jump {
            WallJump::Slides => false,
            WallJump::Bounces => {
                self.velocity = clip_velocity(original, plane, 2.0);
                true
            }
            WallJump::Jumps => {
                #[expect(clippy::float_cmp, reason = "spec FTEBI-21.50: FTE tests != 1")]
                let is_wall = plane.z() != 1.0;
                let jumps = is_wall
                    && self.velocity.length() > WALL_JUMP_SPEED
                    && self.cmd.holds_jump()
                    && self.oldbuttons & BUTTON_JUMP == 0
                    && self.waterjumptime == 0.0;
                if jumps {
                    self.velocity = clip_velocity(original, plane, 2.0);
                    if self.velocity.z() < JUMP_SPEED {
                        self.velocity[Axis::Z] = JUMP_SPEED;
                    }
                    self.has_jumped();
                }
                jumps
            }
        }
    }

    /// "don't jump again until released"
    fn has_jumped(&mut self) {
        self.oldbuttons |= BUTTON_JUMP;
        self.jump_msec = i32::from(self.cmd.msec);
    }

    /// `PM_GroundMove`, FTEQW's `PM_StepSlideMove` (QW-10.5, FTEBI-21.51): the farther along the
    /// ground of a slide and a slide stepped up a stair.
    fn step_slide(&mut self, from: Footing) -> Result<i32, S::Error> {
        let down = self.down;
        let mut height = self.vars.settings.step_height;
        let before = (self.origin, self.velocity);
        let blocked = self.slide()?;
        if blocked == 0 {
            if from == Footing::Ground && self.vars.settings.step_down {
                self.step_down(height)?;
            }
            return Ok(blocked);
        }
        if from == Footing::Air {
            if blocked & BLOCKED_WALL == 0 {
                return Ok(blocked);
            }
            let start = if -down.dot(before.1) < 0.0 {
                self.origin
            } else {
                before.0
            };
            let trace = self.trace(start, start.scaled_add(height, down))?;
            #[expect(
                clippy::float_cmp,
                reason = "spec FTEBI-21.51: FTE tests fraction == 1"
            )]
            let is_open = trace.fraction == 1.0;
            if is_open || !self.is_floor(trace.plane.normal) {
                return Ok(blocked);
            }
            height -= start.z() - trace.endpos.z();
        }
        let slid = (self.origin, self.velocity);
        (self.origin, self.velocity) = before;
        if !self.steps_further(before.0, slid.0, height, from)? {
            (self.origin, self.velocity) = slid;
            return Ok(blocked);
        }
        // "copy z value from slide move"
        self.fall_at(slid.1.dot(down));
        if self.onground.is_none()
            && self.waterlevel < WATERLEVEL_WAIST
            && blocked & BLOCKED_WALL != 0
        {
            let risen = self.origin.z() - before.0.z();
            let scale = double_to_float(1.0 - STEP_COST * f64::from(risen));
            let velocity = self.velocity;
            self.velocity = (velocity * scale).with_z(velocity.z());
        }
        Ok(blocked)
    }

    /// Keeps a player that ran off a step on the ground below it.
    fn step_down(&mut self, height: f32) -> Result<(), S::Error> {
        let start = self.origin;
        let (trace, _) = self.trace_through(start, start.scaled_add(height, self.down))?;
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-21.51: FTE tests fraction != 1"
        )]
        let lands = trace.fraction != 1.0
            && f64::from(-self.down.dot(trace.plane.normal)) > FLOOR_NORMAL
            && !trace.startsolid
            && !trace.allsolid;
        if lands {
            self.origin = trace.endpos;
        }
        Ok(())
    }

    /// The move from `original` made a step of `height` up, and whether it goes further than the
    /// one that ended at `slid`.
    fn steps_further(
        &mut self,
        original: Vec3,
        slid: Vec3,
        height: f32,
        from: Footing,
    ) -> Result<bool, S::Error> {
        let down = self.down;
        // "move up a stair height"
        let (trace, _) = self.trace_through(original, original.scaled_add(-height, down))?;
        if !trace.startsolid && !trace.allsolid {
            self.origin = trace.endpos;
        }
        // FTE looks at where the player was, not at its velocity.
        if from == Footing::Air && -down.dot(original) < 0.0 {
            self.fall_at(0.0);
        }
        self.slide()?;
        // "press down the stepheight"
        let start = self.origin;
        let (trace, _) = self.trace_through(start, start.scaled_add(height, down))?;
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-21.51: FTE tests fraction == 1"
        )]
        let is_open = trace.fraction == 1.0;
        let lands = self.is_floor(trace.plane.normal)
            || match self.vars.rules {
                MoveRules::QuakeWorld => false,
                MoveRules::Fteqw => is_open,
            };
        if !lands {
            return Ok(false);
        }
        if !trace.startsolid && !trace.allsolid {
            self.origin = trace.endpos;
        }
        let gone = |to: Vec3| {
            let level = self.falling_at(to - original, 0.0);
            level.dot(level)
        };
        let (slid, stepped) = (gone(slid), gone(self.origin));
        Ok(match self.vars.rules {
            MoveRules::QuakeWorld => slid <= stepped,
            MoveRules::Fteqw => -down.dot(self.origin) >= -down.dot(original) && slid < stepped,
        })
    }

    /// `PM_Friction` (QW-10.10, FTEBI-21.52): water friction in deep water, else ground friction on
    /// the ground, more at a drop-off ahead.
    fn friction(&mut self) -> Result<(), S::Error> {
        if self.waterjumptime != 0.0 {
            return Ok(());
        }
        let speed = self.velocity.length();
        if speed < 1.0 {
            let z = if self.kind.flies() {
                0.0
            } else {
                self.velocity.z()
            };
            self.velocity = Vec3::new(0.0, 0.0, z);
            return Ok(());
        }
        let vars = self.vars;
        let control = if speed < vars.stopspeed {
            vars.stopspeed
        } else {
            speed
        };
        let drop = if self.waterlevel >= WATERLEVEL_WAIST {
            speed * vars.waterfriction * f32::from(self.waterlevel) * self.frametime
        } else if self.kind.flies() {
            speed * vars.settings.fly_friction * self.frametime
        } else if self.onground.is_some() {
            let mut friction = vars.friction;
            if self.is_at_edge(speed)? {
                friction *= vars.settings.edge_friction;
            }
            control * friction * self.frametime
        } else if self.on_ladder {
            control * vars.friction * self.frametime * LADDER_FRICTION
        } else {
            return Ok(());
        };
        let newspeed = speed - drop;
        let newspeed = if newspeed < 0.0 { 0.0 } else { newspeed };
        self.velocity = self.velocity * (newspeed / speed);
        Ok(())
    }

    /// "if the leading edge is over a dropoff, increase friction"
    fn is_at_edge(&self, speed: f32) -> Result<bool, S::Error> {
        let start = Vec3::new(
            self.origin.x() + self.velocity.x() / speed * EDGE_AHEAD,
            self.origin.y() + self.velocity.y() / speed * EDGE_AHEAD,
            self.origin.z() + self.size.mins().z(),
        );
        let size = match self.vars.settings.edge_look {
            EdgeLook::Box => self.size,
            EdgeLook::Line => Bounds::at(Vec3::ZERO),
        };
        let stop = start.with_z(start.z() - EDGE_DROP);
        let trace = self.around.trace((start, stop), size)?;
        #[expect(clippy::float_cmp, reason = "spec QW-10.10: id tests fraction == 1")]
        let is_open = trace.fraction == 1.0;
        Ok(is_open && !trace.startsolid)
    }

    /// `PM_Accelerate` (QW-10.8): toward the wish, by `accel` of its speed a second; nothing for
    /// the dead or in a water jump.
    fn accelerate(&mut self, wish: Wish, accel: f32) {
        self.speed_up(wish.way, wish.speed, accel * self.frametime * wish.speed);
    }

    /// Adds as much as `most` along `way`, up to `speed`.
    fn speed_up(&mut self, way: Vec3, speed: f32, most: f32) {
        if self.kind == Kind::Dead || self.waterjumptime != 0.0 {
            return;
        }
        let missing = speed - self.velocity.dot(way);
        if missing <= 0.0 {
            return;
        }
        let added = if most > missing { missing } else { most };
        self.velocity = self.velocity.scaled_add(added, way);
    }

    /// `PM_AirAccelerate` (QW-10.8): as [`Self::accelerate`] toward at most 30, by `accelerate` of
    /// the whole wished speed.
    fn air_accelerate(&mut self, wish: Wish) {
        let level = |velocity: Vec3| velocity.with_z(0.0).length();
        let before = level(self.velocity);
        let speed = if wish.speed > AIR_WISH {
            AIR_WISH
        } else {
            wish.speed
        };
        self.speed_up(
            wish.way,
            speed,
            self.vars.accelerate * wish.speed * self.frametime,
        );
        let cap = self.vars.settings.bunny_speed_cap;
        if cap <= 0.0 {
            return;
        }
        let cap = self.vars.maxspeed * cap;
        let now = level(self.velocity);
        if now > before && now > cap {
            let kept = if before < cap { cap } else { before };
            let slowed = self.velocity * (kept / now);
            self.velocity = slowed.with_z(self.velocity.z());
        }
    }

    /// `PM_WaterMove` (QW-10.9): a swim toward the command, drifting down with none.
    fn water_move(&mut self) -> Result<(), S::Error> {
        let is_idle = self.cmd.moves == NO_MOVE && self.kind != Kind::Fly && !self.on_ladder;
        let sinks = if is_idle {
            // "drift towards bottom"
            self.vars.settings.sink_speed
        } else {
            -self.cmd.rise()
        };
        let wish = self.cmd.level_wish(self.forward, self.right);
        let mut wish = Wish::of(wish.scaled_add(sinks, self.down), self.vars.maxspeed);
        wish.speed = double_to_float(f64::from(wish.speed) * WATER_SPEED);
        self.accelerate(wish, self.vars.wateraccelerate);
        match self.vars.rules {
            MoveRules::QuakeWorld => {
                if !self.press_down()? {
                    self.slide()?;
                }
            }
            MoveRules::Fteqw => {
                self.step_slide(Footing::Ground)?;
            }
        }
        Ok(())
    }

    /// "assume it is a stair or a slope, so press down from stepheight above": whether the player
    /// has gone up it.
    fn press_down(&mut self) -> Result<bool, S::Error> {
        let dest = self.origin.scaled_add(self.frametime, self.velocity);
        let start = dest.scaled_add(-(self.vars.settings.step_height + 1.0), self.down);
        let trace = self.trace(start, dest)?;
        let is_clear = !trace.startsolid && !trace.allsolid;
        if is_clear {
            self.origin = trace.endpos;
        }
        Ok(is_clear)
    }

    /// FTEQW's `PM_FlyMove` (FTEBI-21.53).
    fn free_move(&mut self) -> Result<(), S::Error> {
        let level = self.cmd.level_wish(self.forward, self.right);
        let rise = self.cmd.rise();
        let wish = if self.kind == Kind::SixDegrees {
            level.scaled_add(rise, self.up)
        } else {
            level.scaled_add(-rise, self.down)
        };
        self.accelerate(Wish::of(wish, self.vars.maxspeed), self.vars.accelerate);
        self.step_slide(Footing::Ground).map(drop)
    }

    /// `PM_LadderMove` (FTEBI-21.53).
    fn ladder_move(&mut self) -> Result<(), S::Error> {
        let level = self.cmd.level_wish(self.forward, self.right);
        let mut wish = level.scaled_add(self.cmd.rise(), self.up);
        if wish.z() >= CLIMB_SPEED || wish.z() <= -CLIMB_SPEED {
            wish[Axis::Z] *= CLIMB_SCALE;
        }
        if self.cmd.holds_jump() {
            wish = wish.scaled_add(-self.vars.maxspeed, self.down);
        }
        self.accelerate(
            Wish::of(wish, self.vars.maxspeed),
            self.vars.wateraccelerate,
        );
        if self.press_down()? {
            return Ok(());
        }
        self.free_move()
    }

    /// `PM_AirMove` (QW-10.8, FTEBI-21.54): a level move toward the command, with gravity, along
    /// the ground when on it and a slide off it.
    fn air_move(&mut self) -> Result<(), S::Error> {
        match self.vars.rules {
            MoveRules::QuakeWorld => {}
            MoveRules::Fteqw => self.look_off_straight(),
        }
        self.forward = self.falling_at(self.forward, 0.0).normalize().0;
        self.right = self.falling_at(self.right, 0.0).normalize().0;
        let wish = self.cmd.level_wish(self.forward, self.right);
        let wish = Wish::of(self.falling_at(wish, 0.0), self.vars.maxspeed);
        let gravity = self.vars.entgravity * self.vars.gravity * self.frametime;
        if self.onground.is_some() {
            return self.run(wish, gravity);
        }
        // "not on ground, so little effect on velocity"
        self.air_accelerate(wish);
        self.velocity = self.velocity.scaled_add(gravity, self.down);
        let is_blown = match self.vars.rules {
            MoveRules::QuakeWorld => false,
            MoveRules::Fteqw => self.velocity.dot(self.velocity) > WIND_SPEED * WIND_SPEED,
        };
        let blocked = if is_blown {
            self.step_slide(Footing::Ground)?
        } else if self.vars.settings.air_step {
            self.step_slide(Footing::Air)?
        } else {
            self.slide()?
        };
        if self.vars.settings.keeps_ground && blocked & BLOCKED_FLOOR != 0 {
            // Which one it is comes from the look for the ground that ends the move.
            self.onground = Some(0);
        }
        Ok(())
    }

    /// The level move of a player on the ground. id's gravity there ends with the `velocity[2] = 0`
    /// of `PM_GroundMove`, and has no effect.
    fn run(&mut self, wish: Wish, gravity: f32) -> Result<(), S::Error> {
        let settings = self.vars.settings;
        if settings.slide_fix {
            if self.rises() > 0.0 {
                self.fall_at(0.0);
            }
            self.accelerate(wish, self.vars.accelerate);
            self.velocity = self.velocity.scaled_add(gravity, self.down);
        } else {
            self.fall_at(0.0);
            self.accelerate(wish, self.vars.accelerate);
        }
        if !settings.slidy_slopes {
            let level = self.velocity.scaled_add(self.rises(), self.down);
            if level.dot(level) == 0.0 {
                match self.vars.rules {
                    // It is 0 as it is, or -0.
                    MoveRules::QuakeWorld => {}
                    MoveRules::Fteqw => self.velocity = Vec3::ZERO,
                }
                return Ok(());
            }
            if !settings.slide_fix {
                self.fall_at(0.0);
            }
        }
        self.step_slide(Footing::Ground).map(drop)
    }

    /// Takes a look straight up or down as one a little off it, which has a way forward.
    fn look_off_straight(&mut self) {
        let [pitch, yaw, roll] = self.angles;
        #[expect(
            clippy::float_cmp,
            clippy::float_cmp_const,
            reason = "spec FTEBI-21.54: FTE looks for just these"
        )]
        let is_straight = self.down.z() == DOWN.z() && pitch.abs() == STRAIGHT;
        if is_straight {
            let pitch = double_to_float(f64::from(pitch) * OFF_STRAIGHT);
            (self.forward, self.right, self.up) = angle_vectors([pitch, yaw, roll]);
        }
    }

    /// `PM_CatagorizePosition` (QW-10.6, FTEBI-21.55): the ground a unit below, unless moving up
    /// fast, and how deep in liquid the player stands.
    fn categorize_position(&mut self) -> Result<(), S::Error> {
        if self.down.is_zero() {
            self.down = DOWN;
        }
        if self.kind == Kind::WallWalk {
            self.cling()?;
        }
        let mut floor = None;
        if self.rises() > LEAVING_GROUND {
            self.onground = None;
        } else if !self.vars.settings.keeps_ground || self.onground.is_some() {
            floor = self.find_ground()?;
        }
        match self.vars.rules {
            MoveRules::QuakeWorld => self.stand_at(floor),
            MoveRules::Fteqw => {}
        }
        self.find_water()?;
        if self.around.has_ladder(self.origin, self.size)? {
            let ahead = self.forward.with_z(0.0).normalize().0;
            let trace = self.trace(self.origin, self.origin.scaled_add(CLIMB_AHEAD, ahead))?;
            if trace.fraction < 1.0 {
                self.on_ladder = true;
                self.onground = None;
            }
        }
        match self.vars.rules {
            MoveRules::QuakeWorld => {}
            MoveRules::Fteqw => {
                if self.kind != Kind::Fly && self.waterlevel < WATERLEVEL_WAIST {
                    self.stand_at(floor);
                }
            }
        }
        Ok(())
    }

    /// Puts a player that is on the ground at `floor`, "so that we can't jump higher than we're
    /// supposed to".
    fn stand_at(&mut self, floor: Option<Vec3>) {
        if let Some(floor) = floor
            && self.onground.is_some()
            && !self.vars.settings.keeps_ground
        {
            self.origin = floor;
        }
    }

    /// Finds the ground just below the player; where the player is once it stands on it.
    fn find_ground(&mut self) -> Result<Option<Vec3>, S::Error> {
        let start = self.origin;
        let (mut trace, _) = self.trace_through(start, start + self.down)?;
        let is_steep =
            !trace.startsolid && trace.fraction < 1.0 && !self.is_floor(trace.plane.normal);
        match self.vars.rules {
            MoveRules::QuakeWorld => {}
            MoveRules::Fteqw => {
                // "if the trace hit a slope, slide down the slope to see if we can find ground
                // below."
                if is_steep {
                    let bounce = clip_velocity(self.down, trace.plane.normal, 2.0);
                    let end = trace.endpos.scaled_add(1.0 - trace.fraction, bounce);
                    (trace, _) = self.trace_through(trace.endpos, end)?;
                }
            }
        }
        let is_held = trace.startsolid
            && match self.vars.rules {
                MoveRules::QuakeWorld => false,
                MoveRules::Fteqw => true,
            };
        self.onground = None;
        if is_held {
            self.waterjumptime = 0.0;
        } else if self.is_floor(trace.plane.normal) && trace.ent.is_some() {
            self.onground = trace.ent;
            self.waterjumptime = 0.0;
        }
        self.ground_normal = trace.plane.normal;
        // "standing on an entity other than the world"
        self.touch(trace.ent.filter(|&ent| ent > 0));
        Ok((!trace.startsolid && !trace.allsolid).then_some(trace.endpos))
    }

    /// How deep in liquid the player stands: its feet, its waist, then its eyes.
    fn find_water(&mut self) -> Result<(), S::Error> {
        self.waterlevel = 0;
        self.watertype = CONTENTS_EMPTY;
        let (feet, head) = (self.size.mins().z(), self.size.maxs().z());
        let z = self.origin.z();
        let waist = double_to_float(f64::from(z) + f64::from(feet + head) * HALF);
        let depths = [z + feet + 1.0, waist, z + (feet + EYES_HEIGHT)];
        for (level, depth) in (1..=WATERLEVEL_EYES).zip(depths) {
            let found = self.around.point_contents(self.origin.with_z(depth))?;
            let Some(swim_up) = found.swim_up else {
                break;
            };
            if level == 1 {
                self.watertype = found.contents;
                self.swim_up = swim_up;
            }
            self.waterlevel = level;
        }
        Ok(())
    }

    /// Turns the way down of a player that walks on walls to the one it is at (FTEBI-21.55).
    fn cling(&mut self) -> Result<(), S::Error> {
        let origin = self.origin;
        let below = origin.scaled_add(-WALL_REACH, self.up);
        let beyond = below.scaled_add(WALL_REACH, self.forward);
        // What is below and ahead, what is straight below, what is under the edge of a cliff, and
        // what is below and behind.
        let looks = [
            (origin, beyond),
            (origin, below),
            (beyond, beyond.scaled_add(WALL_REACH, self.forward)),
            (origin, below.scaled_add(-WALL_REACH, self.forward)),
        ];
        for line in looks {
            let trace = self.around.trace(line, Bounds::at(Vec3::ZERO))?;
            if trace.fraction < 1.0 {
                self.down = -trace.plane.normal;
                break;
            }
        }
        Ok(())
    }

    /// `JumpButton`, FTEQW's `PM_CheckJump` (QW-10.7, FTEBI-21.53): a jump from the ground once a
    /// press, and a swim up in deep liquid.
    fn check_jump(&mut self) {
        if self.kind == Kind::Fly {
            return;
        }
        let holds_jump = self.cmd.holds_jump();
        let is_dead = self.kind == Kind::Dead
            && match self.vars.rules {
                MoveRules::QuakeWorld => holds_jump,
                MoveRules::Fteqw => true,
            };
        if is_dead {
            // "don't jump again until released"
            self.oldbuttons |= BUTTON_JUMP;
            return;
        }
        if !holds_jump {
            self.oldbuttons &= !BUTTON_JUMP;
            return;
        }
        if self.waterjumptime != 0.0 {
            match self.vars.rules {
                MoveRules::QuakeWorld => self.time_water_jump(),
                // The move has timed it.
                MoveRules::Fteqw => {}
            }
            return;
        }
        if self.waterlevel >= WATERLEVEL_WAIST {
            // "swimming, not jumping"
            self.onground = None;
            self.fall_at(-self.swim_up);
            return;
        }
        let is_held = self.oldbuttons & BUTTON_JUMP != 0 && self.jump_msec == 0;
        if self.onground.is_none() || is_held {
            // "in air, so no effect", "don't pogo stick"
            return;
        }
        match self.vars.rules {
            MoveRules::QuakeWorld => {}
            MoveRules::Fteqw => {
                if self.rises() < 0.0 {
                    self.turn_along_ground();
                }
            }
        }
        self.onground = None;
        self.velocity = self.velocity.scaled_add(-JUMP_SPEED, self.down);
        let share = self.vars.settings.kt_jump;
        if share > 0.0 && self.kind != Kind::WallWalk && self.velocity.z() < JUMP_SPEED {
            self.velocity[Axis::Z] = self.velocity.z() * (1.0 - share) + JUMP_SPEED * share;
        }
        self.has_jumped();
    }

    /// `CheckWaterJump` (QW-10.11, FTEBI-21.53): out of the water onto a ledge, a wall ahead at the
    /// waist and air above it.
    fn check_water_jump(&mut self) -> Result<(), S::Error> {
        let may_jump = match self.vars.rules {
            MoveRules::QuakeWorld => self.waterjumptime == 0.0,
            MoveRules::Fteqw => self.waterjumptime <= 0.0 && self.kind != Kind::Dead,
        };
        if !may_jump || self.velocity.z() < WATER_JUMP_FALL {
            // "don't hop out if we just jumped in"
            return Ok(());
        }
        let flatforward = self.forward.with_z(0.0).normalize().0;
        let [wall, air] = WATER_JUMP_RISE;
        let waist = wall + ORIGIN_HEIGHT + self.size.mins().z();
        let spot = self.origin.with_z(self.origin.z() + waist);
        let can_climb = match self.vars.rules {
            MoveRules::QuakeWorld => {
                let spot = spot.scaled_add(CLIMB_AHEAD, flatforward);
                self.around.point_contents(spot)?.contents == CONTENTS_SOLID
                    && self
                        .around
                        .point_contents(spot.with_z(spot.z() + air))?
                        .contents
                        == CONTENTS_EMPTY
            }
            MoveRules::Fteqw => {
                let is_open = |up: f32| {
                    let start = spot.with_z(spot.z() + up);
                    let end = start.scaled_add(CLIMB_AHEAD, flatforward);
                    let trace = self.around.trace((start, end), Bounds::at(Vec3::ZERO))?;
                    Ok::<_, S::Error>(trace.fraction >= 1.0)
                };
                let wall_at = if is_open(0.0)? { WATER_JUMP_AGAIN } else { 0.0 };
                (wall_at == 0.0 || !is_open(wall_at)?) && is_open(wall_at + air)?
            }
        };
        if can_climb {
            // "jump out of water"
            let [ahead, up, time] = WATER_JUMP;
            self.velocity = (flatforward * ahead).with_z(up);
            self.waterjumptime = time;
            self.oldbuttons |= BUTTON_JUMP;
        }
        Ok(())
    }

    /// `NudgePosition` (QW-10.3, FTEBI-21.48): the first of the origin and its 26 neighbours an
    /// eighth of a unit away, z slowest, where the player is not in solid.
    fn nudge_position(&mut self) -> Result<(), S::Error> {
        let base = self.origin;
        let coordinates = self.vars.settings.coordinates;
        let near = base.map(|part| coordinates.nearest(part));
        let around = |z: f32| {
            let level = NUDGES
                .into_iter()
                .flat_map(|x| NUDGES.map(|y| Vec3::new(x, y, 0.0)));
            level.map(move |by| near + by.with_z(z))
        };
        if self.moves_to(NUDGES.into_iter().flat_map(around))? {
            return Ok(());
        }
        match self.vars.rules {
            MoveRules::QuakeWorld => self.origin = base,
            MoveRules::Fteqw => {
                let further = Axis::ALL.into_iter().flat_map(|axis| {
                    [NUDGE_FURTHER, -NUDGE_FURTHER].map(|by| {
                        let mut place = base;
                        place[axis] = near[axis] + by;
                        place
                    })
                });
                let steps = float_to_int(self.vars.settings.step_height.ceil());
                let higher = (1..steps).map(int_to_float).flat_map(around);
                if self.moves_to(further.chain(higher))? {
                    return Ok(());
                }
                // The test of the safe place makes the last place tried the safe one, so that is
                // where FTE leaves the player, unless a portal has a hole at the safe place.
                let safe = self.safe;
                self.origin = match safe {
                    Some(place) if self.fits(place)? => self.safe.unwrap_or(base),
                    Some(_) | None => base,
                };
            }
        }
        Ok(())
    }

    /// Moves the player to each of `places` until it fits, and whether it does.
    fn moves_to(&mut self, places: impl Iterator<Item = Vec3>) -> Result<bool, S::Error> {
        for place in places {
            self.origin = place;
            if self.fits(place)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// `SpectatorMove` (QW-10.12): friction half again the ground's, an acceleration toward
    /// the command in three dimensions, and the move through everything.
    fn spectator_move(&mut self) {
        let speed = self.velocity.length();
        if speed < 1.0 {
            self.velocity = Vec3::ZERO;
        } else {
            let friction = double_to_float(f64::from(self.vars.friction) * SPECTATOR_FRICTION);
            let control = if speed < self.vars.stopspeed {
                self.vars.stopspeed
            } else {
                speed
            };
            let newspeed = speed - control * friction * self.frametime;
            let newspeed = if newspeed < 0.0 { 0.0 } else { newspeed };
            self.velocity = self.velocity * (newspeed / speed);
        }
        self.forward = self.forward.normalize().0;
        self.right = self.right.normalize().0;
        let wish = self.cmd.level_wish(self.forward, self.right);
        let wish = wish.with_z(wish.z() + self.cmd.rise());
        let wish = Wish::of(wish, self.vars.spectatormaxspeed);
        let missing = wish.speed - self.velocity.dot(wish.way);
        if missing > 0.0 {
            let added = self.vars.accelerate * self.frametime * wish.speed;
            let added = if added > missing { missing } else { added };
            self.velocity = self.velocity.scaled_add(added, wish.way);
        } else if self.kind == Kind::OldSpectator {
            return;
        }
        self.origin = self.origin.scaled_add(self.frametime, self.velocity);
    }
}

/// `PM_ClipVelocity` (QW-10.4): `velocity` with its part into the plane taken off `overbounce`
/// times, each component nearer 0 than [`STOP_EPSILON`] made 0.
fn clip_velocity(velocity: Vec3, normal: Vec3, overbounce: f32) -> Vec3 {
    let backoff = velocity.dot(normal) * overbounce;
    (velocity - normal * backoff).map(|o| {
        if f64::from(o) > -STOP_EPSILON && f64::from(o) < STOP_EPSILON {
            0.0
        } else {
            o
        }
    })
}

#[cfg(test)]
mod tests;
