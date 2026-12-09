// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/pmove.c, PM_ClipVelocity, PM_FlyMove, PM_GroundMove, PM_Friction, PM_Accelerate, PM_AirAccelerate, PM_WaterMove, PM_AirMove, PM_CatagorizePosition, JumpButton, CheckWaterJump, NudgePosition, SpectatorMove, PlayerMove
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/pmovetst.c, PM_HullForBox, PM_PointContents, PM_TestPlayerPosition, PM_PlayerMove

//! QuakeWorld's player move (`docs/spec/quakeworld.md`, QW-10): the server moves a client's
//! player by its command alone, through the world and the solid entities near it, with no
//! QuakeC, as the client predicts the same move.

use qc_builtins::math::vector_normalize;
use qc_vm::convert::double_to_float;

use crate::ZERO;
use crate::client::angle_vectors;
use crate::clients::Role;
use crate::collision::{
    BoxHull, BrushModel, CONTENTS_EMPTY, CONTENTS_SOLID, CONTENTS_WATER, Collision, CollisionError,
    HULL1, Hull, Trace, TracePlane, recursive_hull_check,
};

/// `player_mins`, the player's box below its origin (QW-10.1).
pub const PLAYER_MINS: [f32; 3] = HULL1.0;
/// `player_maxs`, the player's box above its origin (QW-10.1).
pub const PLAYER_MAXS: [f32; 3] = HULL1.1;
/// `MAX_PHYSENTS`, the most entities one move clips against, the world among them (QW-10.2).
pub(crate) const MAX_PHYSENTS: usize = 32;
/// `BUTTON_JUMP`, the command's jump button (QW-10.7).
pub(crate) const BUTTON_JUMP: u8 = 2;
/// `STEPSIZE`, the height a ground move steps up (QW-10.5).
const STEPSIZE: f32 = 18.0;
/// `STOP_EPSILON`: a clipped velocity component nearer 0 than this stops (QW-10.4).
const STOP_EPSILON: f64 = 0.1;
/// `MAX_CLIP_PLANES`, the planes one fly move slides along (QW-10.4).
const MAX_CLIP_PLANES: usize = 5;
/// `numbumps = 4;`, the traces one fly move makes (QW-10.4).
const NUM_BUMPS: usize = 4;
/// A plane whose normal's z is below this is too steep to stand on (QW-10.6).
const FLOOR_NORMAL: f64 = 0.7;
/// `if (pmove.velocity[2] > 180)`: moving up faster than this is off the ground (QW-10.6).
const LEAVING_GROUND: f32 = 180.0;
/// `CONTENTS_SLIME` (QW-10.7).
const CONTENTS_SLIME: i32 = -4;
/// The upward speeds of a swim in water, slime and lava (QW-10.7).
const SWIM_UP: [f32; 3] = [100.0, 80.0, 50.0];
/// `pmove.velocity[2] += 270;`, a jump (QW-10.7).
const JUMP_SPEED: f32 = 270.0;
/// `if (wishspd > 30)`, the most an air move accelerates toward (QW-10.8).
const AIR_WISH: f32 = 30.0;
/// `wishvel[2] -= 60;`, the drift down of a swimmer giving no move (QW-10.9).
const WATER_DRIFT: f32 = 60.0;
/// `wishspeed *= 0.7;`, a swimmer's share of the wished speed (QW-10.9).
const WATER_SPEED: f64 = 0.7;
/// `stop[2] = start[2] - 34;`, how far below the leading edge friction looks for ground
/// (QW-10.10).
const EDGE_DROP: f32 = 34.0;
/// `vel[0]/speed*16`, how far ahead friction looks for an edge (QW-10.10).
const EDGE_AHEAD: f32 = 16.0;
/// `friction = movevars.friction*1.5;`, a spectator's extra friction (QW-10.12).
const SPECTATOR_FRICTION: f64 = 1.5;
/// `if (pmove.velocity[2] < -180)`: falling faster than this stays in the water (QW-10.11).
const WATER_JUMP_FALL: f32 = -180.0;
/// `VectorMA (pmove.origin, 24, flatforward, spot);`, how far ahead a water jump looks
/// (QW-10.11).
const WATER_JUMP_AHEAD: f32 = 24.0;
/// The heights above the origin a water jump tests for a wall, then for air (QW-10.11).
const WATER_JUMP_RISE: [f32; 2] = [8.0, 24.0];
/// A water jump's forward speed, upward speed and the time it lasts (QW-10.11).
const WATER_JUMP: [f32; 3] = [50.0, 310.0, 2.0];
/// `point[2] = pmove.origin[2] + 22;`, the height at which a player is under water (QW-10.6).
const EYE_DEPTH: f32 = 22.0;
/// `static int sign[3] = {0, -1, 1};`, the nudges tried in order (QW-10.3).
const NUDGE_SIGNS: [f64; 3] = [0.0, -1.0, 1.0];
/// `1.0/8`, one nudge (QW-10.3).
const NUDGE: f64 = 1.0 / 8.0;
/// `pmove.cmd.msec * 0.001`, a millisecond in seconds (QW-10.1).
const MSEC: f64 = 0.001;

/// `(player_mins[2] + player_maxs[2])*0.5`: the middle of the player's box (QW-10.6).
const HALF: f64 = 0.5;
/// The water level with the waist under, from which the player swims (QW-10.6).
const WATERLEVEL_WAIST: u8 = 2;
/// The water level with the eyes under (QW-10.6).
const WATERLEVEL_EYES: u8 = 3;
/// `!pmove.cmd.forwardmove && !pmove.cmd.sidemove && !pmove.cmd.upmove` (QW-10.9).
const NO_MOVE: [i16; 3] = [0; 3];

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
}

/// `movevars_t` (QW-10.1): the level's movement settings, with the client's gravity scale and
/// top speed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MoveVars {
    /// `gravity`, `sv_gravity`.
    pub gravity: f32,
    /// `stopspeed`, `sv_stopspeed`.
    pub stopspeed: f32,
    /// `maxspeed`: `sv_maxspeed`, and in a move the client's own.
    pub maxspeed: f32,
    /// `spectatormaxspeed`, `sv_spectatormaxspeed`.
    pub spectatormaxspeed: f32,
    /// `accelerate`, `sv_accelerate`.
    pub accelerate: f32,
    /// `airaccelerate`, `sv_airaccelerate`, which no move reads.
    pub airaccelerate: f32,
    /// `wateraccelerate`, `sv_wateraccelerate`.
    pub wateraccelerate: f32,
    /// `friction`, `sv_friction`.
    pub friction: f32,
    /// `waterfriction`, `sv_waterfriction`.
    pub waterfriction: f32,
    /// `entgravity`: 1, and in a move the client's own.
    pub entgravity: f32,
}

/// What pmove.c's globals keep from one move to the next, as no level clears them: each
/// physent place's box and edict (QW-11.3), and `onground`, `waterlevel` and `watertype`, which
/// a spectator's move leaves as they were (QW-10.13).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PmoveGlobals {
    /// Each place's `mins` and `maxs`, written only by a box: a solid BSP entity whose model
    /// index names no brush model, `pe->model = sv.models[(int)(check->v.modelindex)];` with
    /// that entry `NULL`, is clipped as the box a box entity last left in its place, all zero
    /// until one has.
    boxes: [([f32; 3], [f32; 3]); MAX_PHYSENTS],
    /// Each place's `info`, its edict.
    infos: [usize; MAX_PHYSENTS],
    /// `onground`.
    onground: Option<usize>,
    /// `waterlevel`.
    waterlevel: u8,
    /// `watertype`.
    watertype: i32,
}

impl Default for PmoveGlobals {
    /// `int onground; int waterlevel; int watertype;`, zero before any move: on physent 0, the
    /// world, out of water, a `watertype` of 0.
    fn default() -> Self {
        Self {
            boxes: [(ZERO, ZERO); MAX_PHYSENTS],
            infos: [0; MAX_PHYSENTS],
            onground: Some(0),
            waterlevel: 0,
            watertype: 0,
        }
    }
}

impl PmoveGlobals {
    /// `onground` as the last move left it: the physent stood on, `None` for `-1`.
    #[must_use]
    pub const fn onground(&self) -> Option<usize> {
        self.onground
    }

    /// The box the next physent after `physents` holds: its `mins` and `maxs`.
    pub(crate) fn next_box(&self, physents: &[PhysEnt]) -> Shape {
        let (mins, maxs) = self.boxes.get(physents.len()).copied().unwrap_or_default();
        Shape::Box { mins, maxs }
    }

    /// The globals `pm` leaves: each of its physents' edict and box's bounds, the other places
    /// unchanged, and its ground and water.
    #[must_use]
    pub fn after(mut self, pm: &PlayerMove<'_>) -> Self {
        for ((bounds, info), pe) in self.boxes.iter_mut().zip(&mut self.infos).zip(&pm.physents) {
            if let Shape::Box { mins, maxs } = pe.shape {
                *bounds = (mins, maxs);
            }
            *info = pe.info;
        }
        self.onground = pm.onground;
        self.waterlevel = pm.waterlevel;
        self.watertype = pm.watertype;
        self
    }

    /// The ground's edict, `EDICT_NUM(pmove.physents[onground].info)`, read from the place
    /// `onground` names, which a spectator's move leaves from an earlier one, or `None` off
    /// the ground.
    pub(crate) fn ground(&self) -> Option<usize> {
        self.onground.and_then(|n| self.infos.get(n).copied())
    }
}

/// What a physent is: a brush model clipped by its hull 1, or a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// `pe->model`: a brush model.
    Brush(BrushModel),
    /// `pe->mins` and `pe->maxs`: a box.
    Box {
        /// Its bounds below the origin.
        mins: [f32; 3],
        /// Its bounds above the origin.
        maxs: [f32; 3],
    },
}

/// `physent_t`, an entity a move clips against (QW-10.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhysEnt {
    /// `origin`.
    pub origin: [f32; 3],
    /// `model`, or `mins` and `maxs`.
    pub shape: Shape,
    /// `info`, the edict it is.
    pub info: usize,
}

/// Whether the player is dead, `pmove.dead` (QW-10.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Life {
    /// Health above 0.
    Alive,
    /// Health 0 or below.
    Dead,
}

/// `playermove_t` and pmove.c's globals (QW-10): one player's move.
#[derive(Debug)]
pub struct PlayerMove<'a> {
    collision: &'a Collision,
    /// `physents`, the world first.
    pub physents: Vec<PhysEnt>,
    /// `movevars`.
    pub vars: MoveVars,
    /// `cmd`.
    pub cmd: MoveCmd,
    /// `origin`, the player's box's centre as the player hull sees it.
    pub origin: [f32; 3],
    /// `angles`.
    pub angles: [f32; 3],
    /// `velocity`.
    pub velocity: [f32; 3],
    /// `oldbuttons`.
    pub oldbuttons: u8,
    /// `waterjumptime`.
    pub waterjumptime: f32,
    /// `dead`.
    pub life: Life,
    /// `spectator`.
    pub role: Role,
    /// `touchindex`, the physents the move touched, in order.
    pub touches: Vec<usize>,
    /// `onground`, the physent stood on.
    pub onground: Option<usize>,
    /// `waterlevel`, 0 to 3.
    pub waterlevel: u8,
    /// `watertype`.
    pub watertype: i32,
    frametime: f32,
    forward: [f32; 3],
    right: [f32; 3],
}

impl<'a> PlayerMove<'a> {
    /// A move through `collision`'s world, physent 0, with nothing else in it, its ground and
    /// water as `globals` left them.
    pub fn new(collision: &'a Collision, world: BrushModel, globals: &PmoveGlobals) -> Self {
        Self {
            collision,
            physents: vec![PhysEnt {
                origin: ZERO,
                shape: Shape::Brush(world),
                info: 0,
            }],
            vars: MoveVars::default(),
            cmd: MoveCmd::default(),
            origin: ZERO,
            angles: ZERO,
            velocity: ZERO,
            oldbuttons: 0,
            waterjumptime: 0.0,
            life: Life::Alive,
            role: Role::Player,
            touches: Vec::new(),
            onground: globals.onground,
            waterlevel: globals.waterlevel,
            watertype: globals.watertype,
            frametime: 0.0,
            forward: ZERO,
            right: ZERO,
        }
    }

    /// `PlayerMove` (QW-10.1): the command's move, leaving the origin, angles and velocity
    /// moved, the ground and water found where it ends, and the physents it touched.
    ///
    /// # Errors
    ///
    /// [`CollisionError::BadNode`] at a clipnode outside a hull, with `PM_` in its name.
    pub fn player_move(&mut self) -> Result<(), CollisionError> {
        self.frametime = double_to_float(f64::from(self.cmd.msec) * MSEC);
        self.touches.clear();
        (self.forward, self.right, _) = angle_vectors(self.angles);
        if self.role == Role::Spectator {
            self.spectator_move();
            return Ok(());
        }
        self.nudge_position()?;
        // "take angles directly from command"
        self.angles = self.cmd.angles;
        self.categorize_position()?;
        if self.waterlevel == WATERLEVEL_WAIST {
            self.check_water_jump()?;
        }
        if self.velocity[2] < 0.0 {
            self.waterjumptime = 0.0;
        }
        if self.cmd.buttons & BUTTON_JUMP == 0 {
            self.oldbuttons &= !BUTTON_JUMP;
        } else {
            self.jump_button();
        }
        self.friction()?;
        if self.waterlevel >= WATERLEVEL_WAIST {
            self.water_move()?;
        } else {
            self.air_move()?;
        }
        self.categorize_position()
    }

    /// `PM_FlyMove` (QW-10.4): up to four traces along the velocity, sliding along each plane
    /// hit, stopping dead in a corner it cannot slide out of.
    fn fly_move(&mut self) -> Result<(), CollisionError> {
        let original = self.velocity;
        let primal = self.velocity;
        let mut planes: Vec<[f32; 3]> = Vec::with_capacity(MAX_CLIP_PLANES);
        let mut time_left = self.frametime;
        for _ in 0..NUM_BUMPS {
            let end = add(self.origin, scale(self.velocity, time_left));
            let trace = self.player_trace(self.origin, end)?;
            if trace.startsolid || trace.allsolid {
                // "entity is trapped in another solid"
                self.velocity = ZERO;
                return Ok(());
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
            self.touches.extend(trace.ent);
            time_left -= time_left * trace.fraction;
            if planes.len() >= MAX_CLIP_PLANES {
                // "this shouldn't really happen"
                self.velocity = ZERO;
                break;
            }
            planes.push(trace.plane.normal);
            let mut along = false;
            for (i, plane) in planes.iter().enumerate() {
                self.velocity = clip_velocity(original, *plane);
                let parallel = planes
                    .iter()
                    .enumerate()
                    .all(|(j, other)| j == i || dot(self.velocity, *other) >= 0.0);
                if parallel {
                    along = true;
                    break;
                }
            }
            if !along {
                // "go along the crease"
                let [Some(&a), Some(&b), None] = [planes.first(), planes.get(1), planes.get(2)]
                else {
                    self.velocity = ZERO;
                    break;
                };
                let dir = cross(a, b);
                let d = dot(dir, self.velocity);
                self.velocity = scale(dir, d);
            }
            // "if original velocity is against the original velocity, stop dead"
            if dot(self.velocity, primal) <= 0.0 {
                self.velocity = ZERO;
                break;
            }
        }
        if self.waterjumptime != 0.0 {
            self.velocity = primal;
        }
        Ok(())
    }

    /// `PM_GroundMove` (QW-10.5): straight to the next spot when nothing is in the way, else
    /// the farther along the ground of a slide and a slide stepped up a stair.
    fn ground_move(&mut self) -> Result<(), CollisionError> {
        self.velocity[2] = 0.0;
        let [vx, vy, vz] = self.velocity;
        if vx == 0.0 && vy == 0.0 && vz == 0.0 {
            return Ok(());
        }
        let [x, y, z] = self.origin;
        let dest = [
            x + self.velocity[0] * self.frametime,
            y + self.velocity[1] * self.frametime,
            z,
        ];
        let trace = self.player_trace(self.origin, dest)?;
        #[expect(clippy::float_cmp, reason = "spec QW-10.5: id tests fraction == 1")]
        let whole = trace.fraction == 1.0;
        if whole {
            self.origin = trace.endpos;
            return Ok(());
        }
        let original = self.origin;
        let originalvel = self.velocity;
        self.fly_move()?;
        let down = self.origin;
        let downvel = self.velocity;
        self.origin = original;
        self.velocity = originalvel;
        // "move up a stair height"
        let mut dest = self.origin;
        dest[2] += STEPSIZE;
        let trace = self.player_trace(self.origin, dest)?;
        if !trace.startsolid && !trace.allsolid {
            self.origin = trace.endpos;
        }
        self.fly_move()?;
        // "press down the stepheight"
        let mut dest = self.origin;
        dest[2] -= STEPSIZE;
        let trace = self.player_trace(self.origin, dest)?;
        if f64::from(trace.plane.normal[2]) < FLOOR_NORMAL {
            self.origin = down;
            self.velocity = downvel;
            return Ok(());
        }
        if !trace.startsolid && !trace.allsolid {
            self.origin = trace.endpos;
        }
        let up = self.origin;
        let flat = |p: [f32; 3]| {
            let (dx, dy) = (p[0] - original[0], p[1] - original[1]);
            dx * dx + dy * dy
        };
        if flat(down) > flat(up) {
            self.origin = down;
            self.velocity = downvel;
        } else {
            // "copy z value from slide move"
            self.velocity[2] = downvel[2];
        }
        Ok(())
    }

    /// `PM_Friction` (QW-10.10): water friction in deep water, else ground friction on the
    /// ground, doubled at a drop-off ahead.
    fn friction(&mut self) -> Result<(), CollisionError> {
        if self.waterjumptime != 0.0 {
            return Ok(());
        }
        let speed = length(self.velocity);
        if speed < 1.0 {
            self.velocity[0] = 0.0;
            self.velocity[1] = 0.0;
            return Ok(());
        }
        let mut friction = self.vars.friction;
        if self.onground.is_some() {
            // "if the leading edge is over a dropoff, increase friction"
            let x = self.origin[0] + self.velocity[0] / speed * EDGE_AHEAD;
            let y = self.origin[1] + self.velocity[1] / speed * EDGE_AHEAD;
            let start = [x, y, self.origin[2] + PLAYER_MINS[2]];
            let stop = [x, y, start[2] - EDGE_DROP];
            let trace = self.player_trace(start, stop)?;
            #[expect(clippy::float_cmp, reason = "spec QW-10.10: id tests fraction == 1")]
            let edge = trace.fraction == 1.0;
            if edge {
                friction *= 2.0;
            }
        }
        let mut drop = 0.0;
        if self.waterlevel >= WATERLEVEL_WAIST {
            drop += speed * self.vars.waterfriction * f32::from(self.waterlevel) * self.frametime;
        } else if self.onground.is_some() {
            let control = if speed < self.vars.stopspeed {
                self.vars.stopspeed
            } else {
                speed
            };
            drop += control * friction * self.frametime;
        }
        let mut newspeed = speed - drop;
        if newspeed < 0.0 {
            newspeed = 0.0;
        }
        newspeed /= speed;
        self.velocity = scale(self.velocity, newspeed);
        Ok(())
    }

    /// `PM_Accelerate` (QW-10.8): toward `wishspeed` along `wishdir`, by `accel` of it a
    /// second; nothing for the dead or in a water jump.
    fn accelerate(&mut self, wishdir: [f32; 3], wishspeed: f32, accel: f32) {
        if self.life == Life::Dead || self.waterjumptime != 0.0 {
            return;
        }
        let currentspeed = dot(self.velocity, wishdir);
        let addspeed = wishspeed - currentspeed;
        if addspeed <= 0.0 {
            return;
        }
        let mut accelspeed = accel * self.frametime * wishspeed;
        if accelspeed > addspeed {
            accelspeed = addspeed;
        }
        self.velocity = add(self.velocity, scale(wishdir, accelspeed));
    }

    /// `PM_AirAccelerate` (QW-10.8): as [`Self::accelerate`] toward at most 30, by `accel` of
    /// the whole wished speed.
    fn air_accelerate(&mut self, wishdir: [f32; 3], wishspeed: f32, accel: f32) {
        if self.life == Life::Dead || self.waterjumptime != 0.0 {
            return;
        }
        let wishspd = if wishspeed > AIR_WISH {
            AIR_WISH
        } else {
            wishspeed
        };
        let currentspeed = dot(self.velocity, wishdir);
        let addspeed = wishspd - currentspeed;
        if addspeed <= 0.0 {
            return;
        }
        let mut accelspeed = accel * wishspeed * self.frametime;
        if accelspeed > addspeed {
            accelspeed = addspeed;
        }
        self.velocity = add(self.velocity, scale(wishdir, accelspeed));
    }

    /// `PM_WaterMove` (QW-10.9): a swim toward the command, drifting down with none, then up a
    /// step when the spot above the next one is clear, else a fly move.
    fn water_move(&mut self) -> Result<(), CollisionError> {
        let (fmove, smove, upmove) = (self.cmd.axis(0), self.cmd.axis(1), self.cmd.axis(2));
        let mut wishvel = add(scale(self.forward, fmove), scale(self.right, smove));
        if self.cmd.moves == NO_MOVE {
            // "drift towards bottom"
            wishvel[2] -= WATER_DRIFT;
        } else {
            wishvel[2] += upmove;
        }
        let (wishdir, mut wishspeed) = normalize(wishvel);
        if wishspeed > self.vars.maxspeed {
            wishspeed = self.vars.maxspeed;
        }
        wishspeed = double_to_float(f64::from(wishspeed) * WATER_SPEED);
        self.accelerate(wishdir, wishspeed, self.vars.wateraccelerate);
        // "assume it is a stair or a slope, so press down from stepheight above"
        let dest = add(self.origin, scale(self.velocity, self.frametime));
        let mut start = dest;
        start[2] += STEPSIZE + 1.0;
        let trace = self.player_trace(start, dest)?;
        if !trace.startsolid && !trace.allsolid {
            // "walked up the step"
            self.origin = trace.endpos;
            return Ok(());
        }
        self.fly_move()
    }

    /// `PM_AirMove` (QW-10.8): a level move toward the command, with gravity, along the ground
    /// when on it and a fly move off it.
    fn air_move(&mut self) -> Result<(), CollisionError> {
        let (fmove, smove) = (self.cmd.axis(0), self.cmd.axis(1));
        self.forward[2] = 0.0;
        self.right[2] = 0.0;
        self.forward = normalize(self.forward).0;
        self.right = normalize(self.right).0;
        let mut wishvel = add(scale(self.forward, fmove), scale(self.right, smove));
        wishvel[2] = 0.0;
        let (wishdir, mut wishspeed) = normalize(wishvel);
        // "clamp to server defined max speed"
        if wishspeed > self.vars.maxspeed {
            wishspeed = self.vars.maxspeed;
        }
        let gravity = self.vars.entgravity * self.vars.gravity * self.frametime;
        if self.onground.is_some() {
            self.velocity[2] = 0.0;
            self.accelerate(wishdir, wishspeed, self.vars.accelerate);
            self.velocity[2] -= gravity;
            self.ground_move()
        } else {
            // "not on ground, so little effect on velocity"
            self.air_accelerate(wishdir, wishspeed, self.vars.accelerate);
            self.velocity[2] -= gravity;
            self.fly_move()
        }
    }

    /// `PM_CatagorizePosition` (QW-10.6): the ground a unit below, unless moving up fast, and
    /// how deep in liquid the player stands.
    fn categorize_position(&mut self) -> Result<(), CollisionError> {
        let [x, y, z] = self.origin;
        if self.velocity[2] > LEAVING_GROUND {
            self.onground = None;
        } else {
            let tr = self.player_trace(self.origin, [x, y, z - 1.0])?;
            self.onground = if f64::from(tr.plane.normal[2]) < FLOOR_NORMAL {
                // "too steep"
                None
            } else {
                tr.ent
            };
            if self.onground.is_some() {
                self.waterjumptime = 0.0;
                if !tr.startsolid && !tr.allsolid {
                    self.origin = tr.endpos;
                }
            }
            // "standing on an entity other than the world"
            if let Some(ent) = tr.ent.filter(|&ent| ent > 0) {
                self.touches.push(ent);
            }
        }
        self.waterlevel = 0;
        self.watertype = CONTENTS_EMPTY;
        let feet = self.origin[2] + PLAYER_MINS[2] + 1.0;
        let cont = self.point_contents([x, y, feet])?;
        if cont <= CONTENTS_WATER {
            self.watertype = cont;
            self.waterlevel = 1;
            let waist = double_to_float(
                f64::from(self.origin[2]) + f64::from(PLAYER_MINS[2] + PLAYER_MAXS[2]) * HALF,
            );
            if self.point_contents([x, y, waist])? <= CONTENTS_WATER {
                self.waterlevel = WATERLEVEL_WAIST;
                let eyes = self.origin[2] + EYE_DEPTH;
                if self.point_contents([x, y, eyes])? <= CONTENTS_WATER {
                    self.waterlevel = WATERLEVEL_EYES;
                }
            }
        }
        Ok(())
    }

    /// `JumpButton` (QW-10.7): a jump from the ground once a press, a swim up in deep liquid,
    /// and a water jump's time running down.
    fn jump_button(&mut self) {
        if self.life == Life::Dead {
            // "don't jump again until released"
            self.oldbuttons |= BUTTON_JUMP;
            return;
        }
        if self.waterjumptime != 0.0 {
            self.waterjumptime -= self.frametime;
            if self.waterjumptime < 0.0 {
                self.waterjumptime = 0.0;
            }
            return;
        }
        if self.waterlevel >= WATERLEVEL_WAIST {
            // "swimming, not jumping"
            self.onground = None;
            let [water, slime, lava] = SWIM_UP;
            self.velocity[2] = match self.watertype {
                CONTENTS_WATER => water,
                CONTENTS_SLIME => slime,
                _ => lava,
            };
            return;
        }
        if self.onground.is_none() || self.oldbuttons & BUTTON_JUMP != 0 {
            // "in air, so no effect", "don't pogo stick"
            return;
        }
        self.onground = None;
        self.velocity[2] += JUMP_SPEED;
        self.oldbuttons |= BUTTON_JUMP;
    }

    /// `CheckWaterJump` (QW-10.11): out of the water onto a ledge, a wall ahead at the waist
    /// and air above it.
    fn check_water_jump(&mut self) -> Result<(), CollisionError> {
        if self.waterjumptime != 0.0 || self.velocity[2] < WATER_JUMP_FALL {
            // "don't hop out if we just jumped in"
            return Ok(());
        }
        let flatforward = normalize([self.forward[0], self.forward[1], 0.0]).0;
        let mut spot = add(self.origin, scale(flatforward, WATER_JUMP_AHEAD));
        let [wall, air] = WATER_JUMP_RISE;
        spot[2] += wall;
        if self.point_contents(spot)? != CONTENTS_SOLID {
            return Ok(());
        }
        spot[2] += air;
        if self.point_contents(spot)? != CONTENTS_EMPTY {
            return Ok(());
        }
        // "jump out of water"
        let [ahead, up, time] = WATER_JUMP;
        self.velocity = scale(flatforward, ahead);
        self.velocity[2] = up;
        self.waterjumptime = time;
        self.oldbuttons |= BUTTON_JUMP;
        Ok(())
    }

    /// `NudgePosition` (QW-10.3): the first of the origin and its 26 neighbours an eighth of a
    /// unit away, z slowest, where the player is not in solid; the origin when none is.
    fn nudge_position(&mut self) -> Result<(), CollisionError> {
        let base = self.origin;
        let nudged = |at: f32, sign: f64| double_to_float(f64::from(at) + sign * NUDGE);
        for z in NUDGE_SIGNS {
            for x in NUDGE_SIGNS {
                for y in NUDGE_SIGNS {
                    self.origin = [nudged(base[0], x), nudged(base[1], y), nudged(base[2], z)];
                    if self.test_player_position(self.origin)? {
                        return Ok(());
                    }
                }
            }
        }
        self.origin = base;
        Ok(())
    }

    /// `SpectatorMove` (QW-10.12): friction half again the ground's, an acceleration toward
    /// the command in three dimensions, and the move through everything.
    fn spectator_move(&mut self) {
        let speed = length(self.velocity);
        if speed < 1.0 {
            self.velocity = ZERO;
        } else {
            let friction = double_to_float(f64::from(self.vars.friction) * SPECTATOR_FRICTION);
            let control = if speed < self.vars.stopspeed {
                self.vars.stopspeed
            } else {
                speed
            };
            let drop = control * friction * self.frametime;
            let mut newspeed = speed - drop;
            if newspeed < 0.0 {
                newspeed = 0.0;
            }
            newspeed /= speed;
            self.velocity = scale(self.velocity, newspeed);
        }
        let (fmove, smove, upmove) = (self.cmd.axis(0), self.cmd.axis(1), self.cmd.axis(2));
        self.forward = normalize(self.forward).0;
        self.right = normalize(self.right).0;
        let mut wishvel = add(scale(self.forward, fmove), scale(self.right, smove));
        wishvel[2] += upmove;
        let (wishdir, mut wishspeed) = normalize(wishvel);
        if wishspeed > self.vars.spectatormaxspeed {
            wishspeed = self.vars.spectatormaxspeed;
        }
        let currentspeed = dot(self.velocity, wishdir);
        let addspeed = wishspeed - currentspeed;
        if addspeed > 0.0 {
            let mut accelspeed = self.vars.accelerate * self.frametime * wishspeed;
            if accelspeed > addspeed {
                accelspeed = addspeed;
            }
            self.velocity = add(self.velocity, scale(wishdir, accelspeed));
            self.origin = add(self.origin, scale(self.velocity, self.frametime));
        }
    }

    /// The hull physent `pe` is clipped by and the box hull it may need: a brush model's hull
    /// 1, or `PM_HullForBox` of its box grown by the player's.
    fn hull_of(&self, pe: &PhysEnt) -> Result<PhysHull<'a>, CollisionError> {
        match pe.shape {
            Shape::Brush(model) => {
                let set = self
                    .collision
                    .sets()
                    .get(model.set)
                    .ok_or(CollisionError::PushWithoutBsp)?;
                Ok(PhysHull::Brush(set.hull(1, &model.heads)))
            }
            Shape::Box { mins, maxs } => Ok(PhysHull::Box(BoxHull::new(
                sub(mins, PLAYER_MAXS),
                sub(maxs, PLAYER_MINS),
            ))),
        }
    }

    /// `PM_PointContents` (QW-10.2): the contents of `p` in the world's hull 0, a current as
    /// itself.
    fn point_contents(&self, p: [f32; 3]) -> Result<i32, CollisionError> {
        let Some(Shape::Brush(world)) = self.physents.first().map(|pe| pe.shape) else {
            return Err(CollisionError::PushWithoutBsp);
        };
        let set = self
            .collision
            .sets()
            .get(world.set)
            .ok_or(CollisionError::PushWithoutBsp)?;
        let hull = set.hull(0, &world.heads);
        hull.point_contents(hull.first, p)
            .map_err(CollisionError::in_player_move)
    }

    /// `PM_TestPlayerPosition` (QW-10.2): whether the player fits at `pos`, in no physent's
    /// solid.
    fn test_player_position(&self, pos: [f32; 3]) -> Result<bool, CollisionError> {
        for pe in &self.physents {
            let hull = self.hull_of(pe)?;
            let hull = hull.hull();
            let test = sub(pos, pe.origin);
            if hull
                .point_contents(hull.first, test)
                .map_err(CollisionError::in_player_move)?
                == CONTENTS_SOLID
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `PM_PlayerMove` (QW-10.2): the player's box from `start` to `end` through every
    /// physent, the trace that went least far, its `ent` the physent's place in the list.
    ///
    /// # Errors
    ///
    /// [`CollisionError::BadNode`] at a clipnode outside a hull, with `PM_` in its name.
    pub fn player_trace(&self, start: [f32; 3], end: [f32; 3]) -> Result<Trace, CollisionError> {
        let mut total = Trace {
            allsolid: false,
            startsolid: false,
            inopen: false,
            inwater: false,
            fraction: 1.0,
            endpos: end,
            plane: TracePlane::default(),
            ent: None,
        };
        for (i, pe) in self.physents.iter().enumerate() {
            let hull = self.hull_of(pe)?;
            let hull = hull.hull();
            let offset = pe.origin;
            let mut trace = Trace::new(end);
            recursive_hull_check(
                &hull,
                hull.first,
                (sub(start, offset), sub(end, offset)),
                &mut trace,
            )
            .map_err(CollisionError::in_player_move)?;
            if trace.allsolid {
                trace.startsolid = true;
            }
            if trace.startsolid {
                trace.fraction = 0.0;
            }
            // "did we clip the move?"
            if trace.fraction < total.fraction {
                trace.endpos = add(trace.endpos, offset);
                total = Trace {
                    ent: Some(i),
                    ..trace
                };
            }
        }
        Ok(total)
    }
}

/// A physent's hull: a brush model's, borrowed, or a box's, made for the test.
enum PhysHull<'a> {
    Brush(Hull<'a>),
    Box(BoxHull),
}

impl PhysHull<'_> {
    fn hull(&self) -> Hull<'_> {
        match self {
            Self::Brush(hull) => *hull,
            Self::Box(hull) => hull.hull(),
        }
    }
}

/// `PM_ClipVelocity (in, normal, out, 1)` (QW-10.4): `in` with its part into the plane taken
/// off, each component nearer 0 than [`STOP_EPSILON`] made 0.
fn clip_velocity(velocity: [f32; 3], normal: [f32; 3]) -> [f32; 3] {
    let backoff = dot(velocity, normal);
    let mut out = ZERO;
    for ((o, v), n) in out.iter_mut().zip(velocity).zip(normal) {
        let change = n * backoff;
        *o = v - change;
        if f64::from(*o) > -STOP_EPSILON && f64::from(*o) < STOP_EPSILON {
            *o = 0.0;
        }
    }
    out
}

/// `DotProduct`, in float.
fn dot([a, b, c]: [f32; 3], [x, y, z]: [f32; 3]) -> f32 {
    a * x + b * y + c * z
}

/// `CrossProduct`.
fn cross([a, b, c]: [f32; 3], [x, y, z]: [f32; 3]) -> [f32; 3] {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}

/// `VectorScale`.
fn scale(v: [f32; 3], s: f32) -> [f32; 3] {
    v.map(|c| c * s)
}

/// `VectorAdd`, and `VectorMA` of a scaled vector.
fn add([a, b, c]: [f32; 3], [x, y, z]: [f32; 3]) -> [f32; 3] {
    [a + x, b + y, c + z]
}

/// `VectorSubtract`.
fn sub([a, b, c]: [f32; 3], [x, y, z]: [f32; 3]) -> [f32; 3] {
    [a - x, b - y, c - z]
}

/// `Length`: the float sum of the squares, its square root in double stored to a float.
fn length(v: [f32; 3]) -> f32 {
    double_to_float(f64::from(dot(v, v)).sqrt())
}

/// `VectorNormalize`: the vector scaled to length 1, and its length; a vector of length 0
/// as it is.
fn normalize(v: [f32; 3]) -> ([f32; 3], f32) {
    vector_normalize(v)
}

#[cfg(test)]
mod tests;
