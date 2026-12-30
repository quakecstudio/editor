// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pmove.c, PM_AddTouchedEnt, PM_PortalTransform, PM_PlayerTracePortals, PM_SlideMove, PM_StepSlideMove, PM_Friction, PM_Accelerate, PM_AirAccelerate, PM_WaterMove, PM_FlyMove, PM_LadderMove, PM_AirMove, PM_CategorizePosition, PM_CheckJump, PM_CheckWaterJump, PM_NudgePosition, PM_SpectatorMove, PM_PlayerMove
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_RunCmd

//! How FTEQW moves a player by a command, by QuakeWorld's rules and its own additions to them
//! (FTEBI-21.47 to 21.56).
//!
//! `crate::pmove` is id's own QuakeWorld move. This one also falls any way, climbs ladders, walks
//! on walls and goes through portals.

mod bodies;

use qc_builtins::fte::vectors::{vector_angles, view_angles};
use qc_edict::EdictNumber;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::{Axis, Bounds, DVec3, Vec3};

use super::contents::Contents;
use super::physics::{LevelMoves, slid_off};
use super::player::{Depth, LADDER_REACH};
use crate::physics::{BLOCKED_FLOOR, BLOCKED_WALL};
use crate::player::{EDGE_AHEAD, EDGE_DEPTH, UserCmd, WATER_TO_WAIST, angle_vectors};
use crate::server::ServerCall;
use crate::{HALF, POINT};

pub(super) use bodies::Bodies;
use bodies::{Fit, Met, Portals};

/// `MIN_STEP_NORMAL`: how far up a plane faces that can be stood on.
const MIN_STEP_NORMAL: f64 = 0.7;
/// `BLOCKED_OTHER`: a slope too steep to stand on stopped the move.
const BLOCKED_OTHER: i32 = 4;
/// `movevars_maxairspeed`: the most that a player in the air speeds up to.
const MAX_AIR_SPEED: f32 = 30.0;
/// `movevars_jumpspeed`.
const JUMP_SPEED: f32 = 270.0;
/// `MAX_CLIP_PLANES`.
const MAX_CLIP_PLANES: usize = 5;
/// The moves of one slide.
const BUMPS: usize = 4;
/// The slowest that a player jumps off a wall.
const WALL_JUMP_SPEED: f32 = 200.0;
/// The slowest that a player leaves a portal which turns it over.
const PORTAL_SPEED: f64 = 200.0;
/// Coordinates are kept to eighths beyond a portal.
const EIGHTHS: f64 = 8.0;
/// The same for a player that is sent to clients.
const GRID: f32 = 8.0;
/// A player this fast in the air steps as one on the ground does.
const WIND_SPEED: f32 = 1000.0;
/// What stepping up in the air costs of the speed, for each unit of height.
const STEP_COST: f64 = 0.01;
/// Below this speed a player stands still.
const STILL: f32 = 1.0;
/// How much more a ladder brakes than the ground.
const LADDER_FRICTION: f32 = 6.0;
/// How much of the speed it wishes for a swimmer has.
const SWIM_SHARE: f64 = 0.7;
/// A player on a ladder that wishes to go up or down this fast goes ten times as fast.
const CLIMB_SPEED: f32 = 100.0;
const CLIMB_SCALE: f32 = 10.0;
/// A look straight down or up, which is taken as one a little off it.
const STRAIGHT: f32 = 90.0;
const OFF_STRAIGHT: f64 = 0.99;
/// A player that rises faster than this is not on the ground.
const RISING: f32 = 180.0;
/// How far a player that walks on walls looks for one.
const WALL_REACH: f32 = 48.0;
/// `DEFAULT_VIEWHEIGHT`, and how far the feet are below the origin of a player.
const VIEW_HEIGHT: f32 = 22.0;
const FEET: f32 = 24.0;
/// The speeds up of a swimmer in each liquid that holds the jump button.
const SWIM_UP_WATER: f32 = 100.0;
const SWIM_UP_SLIME: f32 = 80.0;
const SWIM_UP: f32 = 50.0;
/// How fast into the ground a player goes that is made to slide along it.
const INTO_GROUND: f64 = -0.1;
/// How fast a fall is that the landing takes back.
const HARD_FALL: f32 = -300.0;
/// How long after a jump, in milliseconds, another may follow while the button is held.
const JUMP_TIME: i32 = 50;
/// The slowest fall into water that a player does not jump out of again.
const JUMPED_IN: f32 = -180.0;
/// Where a player's waist is above its feet, for a jump out of the water; how much higher a second
/// look is; and how far above both the eyes are.
const WAIST: f32 = 8.0 + 24.0;
const SECOND_LOOK: f32 = 2.0;
const EYES: f32 = 24.0;
/// How a player leaves the water: ahead, up and for how long, in seconds.
const HOP_AHEAD: f32 = 50.0;
const HOP_UP: f32 = 310.0;
const HOP_TIME: f32 = 2.0;
/// How far a player that is stuck is moved: an eighth, and then two.
const NUDGES: [f32; 3] = [0.0, -1.0 / 8.0, 1.0 / 8.0];
const NUDGE_FURTHER: f32 = 2.0 / 8.0;
/// How much more friction a spectator has.
const SPECTATOR_FRICTION: f64 = 1.5;
/// Seconds in a millisecond.
const MILLISECOND: f64 = 0.001;
/// The straight way down.
const DOWN: Vec3 = Vec3::new(0.0, 0.0, -1.0);
/// The bit of the jump button.
const BUTTON_JUMP: u8 = 2;

/// `pmtype_t`: how a player moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Normal,
    /// `PM_OLD_SPECTATOR`: through walls, and not at all while it slows down.
    OldSpectator,
    /// Through walls.
    Spectator,
    /// It does not speed up.
    Dead,
    /// Through the air, and not through walls.
    Fly,
    /// `PM_NONE`.
    Still,
    WallWalk,
    /// `PM_6DOF`: a space ship.
    SixDegrees,
}

impl Kind {
    const fn flies(self) -> bool {
        matches!(self, Self::Fly | Self::SixDegrees)
    }
}

/// What a player that runs into a wall in the air does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum WallJump {
    #[default]
    Slides,
    /// It jumps off when it holds the jump button.
    Jumps,
    /// It bounces, as a ball does.
    Bounces,
}

/// What the ground's edge is looked for with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EdgeLook {
    /// `MOVEFLAG_QWEDGEBOX`: the player's box, as QuakeWorld has it.
    Box,
    Line,
}

/// `movevars_t`: the rules that a server sets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MoveVars {
    pub(super) level: LevelMoves,
    pub(super) coordinates: Coordinates,
    pub(super) top_speed: f32,
    /// `entgravity` times `gravity`: how fast the player falls faster.
    pub(super) pull: f32,
    pub(super) bunny_speed_cap: f32,
    pub(super) kt_jump: f32,
    pub(super) sink_speed: f32,
    pub(super) fly_friction: f32,
    pub(super) edge_friction: f32,
    pub(super) edge_look: EdgeLook,
    pub(super) wall_jump: WallJump,
    pub(super) slide_fix: bool,
    pub(super) air_step: bool,
    /// `pground`: being on the ground lasts until the player leaves it.
    pub(super) keeps_ground: bool,
    pub(super) step_down: bool,
    pub(super) slidy_slopes: bool,
    pub(super) bunny_friction: bool,
    pub(super) auto_bunny: bool,
}

/// What a player ran into, and the velocity it did so at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Touched {
    pub(super) entity: EdictNumber,
    pub(super) is_told: bool,
    pub(super) velocity: Vec3,
}

/// `playermove_t`: a player as a command moves it.
#[derive(Clone, Debug)]
pub(super) struct PlayerMove {
    pub(super) cmd: UserCmd,
    /// How long the command lasts, in milliseconds.
    pub(super) msec: f32,
    pub(super) kind: Kind,
    pub(super) size: Bounds,
    pub(super) origin: Vec3,
    pub(super) velocity: Vec3,
    pub(super) angles: [f32; 3],
    /// `gravitydir`.
    pub(super) down: Vec3,
    /// `safeorigin`: the last place known to be free.
    pub(super) safe: Option<Vec3>,
    pub(super) on_ground: bool,
    pub(super) jump_held: bool,
    /// `jump_msec`: how long ago the last jump was, 0 when that no longer matters.
    pub(super) jump_msec: i32,
    /// `waterjumptime`.
    pub(super) water_jump: f32,
    pub(super) vars: MoveVars,
    pub(super) touched: Vec<Touched>,
    /// `groundent`: the entity stood on.
    pub(super) ground: usize,
    /// `groundplane.normal`.
    pub(super) ground_normal: Vec3,
    pub(super) water_level: f32,
    /// `watertype`.
    pub(super) water: Contents,
    pub(super) on_ladder: bool,
}

impl PlayerMove {
    /// A command of `msec` for a player at rest at the origin.
    pub(super) const fn new(cmd: UserCmd, msec: f32, vars: MoveVars) -> Self {
        Self {
            cmd,
            msec,
            kind: Kind::Normal,
            size: Bounds::at(Vec3::ZERO),
            origin: Vec3::ZERO,
            velocity: Vec3::ZERO,
            angles: cmd.angles,
            down: DOWN,
            safe: None,
            on_ground: false,
            jump_held: false,
            jump_msec: 0,
            water_jump: 0.0,
            vars,
            touched: Vec::new(),
            ground: 0,
            ground_normal: Vec3::ZERO,
            water_level: 0.0,
            water: Contents::EMPTY,
            on_ladder: false,
        }
    }

    /// The angles of the model of a player that does not fall straight down: `share` of the way
    /// from the surface it stands on to where it looks, `view` (FTEBI-21.56).
    pub(super) fn model_angles(&self, view: [f32; 3], share: f64) -> Option<[f32; 3]> {
        if self.down.is_zero() || self.down == DOWN {
            return None;
        }
        let (view, _, _) = angle_vectors(view);
        let up = -self.down;
        let (right, _) = view.cross(up).normalize();
        let ahead = up.cross(right);
        let (from, to) = (DVec3::from(ahead), DVec3::from(view - ahead));
        let ahead = from.scaled_add(share, to).to_f32();
        Some(vector_angles(ahead.get(), Some(right.cross(ahead).get())))
    }

    fn holds_jump(&self) -> bool {
        self.cmd.buttons & BUTTON_JUMP != 0
    }

    /// How fast the player goes up, by its own way down.
    fn rises(&self) -> f32 {
        -self.down.dot(self.velocity)
    }

    /// Makes the player go down at `speed`, by its own way down.
    fn fall_at(&mut self, speed: f32) {
        self.velocity = falling_at(self.velocity, self.down, speed);
    }

    /// Makes the player slide along the ground it is on.
    fn slide_on_ground(&mut self) {
        self.velocity = slid_off(self.velocity, self.ground_normal, 1.0);
    }

    fn goes_into_ground(&self) -> bool {
        f64::from(self.velocity.dot(self.ground_normal)) < INTO_GROUND
    }

    /// Whether a plane can be stood on, by how far it faces up.
    fn is_floor(&self, normal: Vec3) -> bool {
        f64::from(-self.down.dot(normal)) >= MIN_STEP_NORMAL
    }

    /// `PM_AddTouchedEnt`.
    fn touch(&mut self, bodies: &Bodies, met: &Met) {
        let Some(body) = met.body.and_then(|number| bodies.get(number)) else {
            return;
        };
        if self.touched.last().map(|last| last.entity) != Some(body.entity) {
            self.touched.push(Touched {
                entity: body.entity,
                is_told: body.is_told,
                velocity: self.velocity,
            });
        }
    }

    /// `PM_Accelerate`.
    fn accelerate(&mut self, way: Vec3, speed: f32, accel: f32, frametime: f32) {
        if self.kind == Kind::Dead || self.water_jump != 0.0 {
            return;
        }
        let missing = speed - self.velocity.dot(way);
        if missing <= 0.0 {
            return;
        }
        let added = accel * frametime * speed;
        let added = if added > missing { missing } else { added };
        self.velocity = self.velocity.scaled_add(added, way);
    }

    /// `PM_AirAccelerate`.
    fn air_accelerate(&mut self, way: Vec3, speed: f32, frametime: f32) {
        if self.kind == Kind::Dead || self.water_jump != 0.0 {
            return;
        }
        let level = |velocity: Vec3| velocity.with_z(0.0).length();
        let before = level(self.velocity);
        let most = if speed > MAX_AIR_SPEED {
            MAX_AIR_SPEED
        } else {
            speed
        };
        let missing = most - self.velocity.dot(way);
        if missing <= 0.0 {
            return;
        }
        let added = self.vars.level.accelerate * speed * frametime;
        let added = if added > missing { missing } else { added };
        self.velocity = self.velocity.scaled_add(added, way);
        if self.vars.bunny_speed_cap <= 0.0 {
            return;
        }
        let now = level(self.velocity);
        let cap = self.vars.top_speed * self.vars.bunny_speed_cap;
        if now > before && now > cap {
            let held = before.max(cap);
            let share = held / now;
            let slowed = self.velocity * share;
            self.velocity = slowed.with_z(self.velocity.z());
        }
    }

    /// `PM_CheckJump` (FTEBI-21.53).
    fn check_jump(&mut self) {
        if self.kind == Kind::Fly {
            return;
        }
        if self.kind == Kind::Dead {
            self.jump_held = true;
            return;
        }
        if !self.holds_jump() {
            self.jump_held = false;
            return;
        }
        if self.water_jump != 0.0 {
            return;
        }
        if self.water_level >= WATER_TO_WAIST {
            self.on_ground = false;
            let speed = match self.water {
                Contents::WATER => SWIM_UP_WATER,
                Contents::SLIME => SWIM_UP_SLIME,
                _ => SWIM_UP,
            };
            self.fall_at(-speed);
            return;
        }
        if !self.on_ground || (self.jump_held && self.jump_msec == 0) {
            return;
        }
        if !self.vars.keeps_ground && self.rises() < 0.0 && self.goes_into_ground() {
            self.slide_on_ground();
        }
        self.on_ground = false;
        self.velocity = self.velocity.scaled_add(-JUMP_SPEED, self.down);
        if self.vars.kt_jump > 0.0 && self.kind != Kind::WallWalk {
            let share = self.vars.kt_jump.min(1.0);
            let z = self.velocity.z();
            if z < JUMP_SPEED {
                let z = z * (1.0 - share) + JUMP_SPEED * share;
                self.velocity = self.velocity.with_z(z);
            }
        }
        self.jump_held = true;
        self.jump_msec = float_to_int(self.msec);
    }

    /// Makes the velocity one that goes along each of `planes`, which it met going at `original`.
    fn slide_along(&mut self, planes: &[Vec3], original: Vec3) -> Slid {
        for (number, plane) in planes.iter().enumerate() {
            if self.vars.wall_jump == WallJump::Bounces {
                self.velocity = slid_off(original, *plane, 2.0);
                return Slid::Bounced;
            }
            #[expect(clippy::float_cmp, reason = "spec FTEBI-21.50: FTE tests != 1")]
            let is_wall = plane.z() != 1.0;
            if self.vars.wall_jump == WallJump::Jumps
                && is_wall
                && self.velocity.length() > WALL_JUMP_SPEED
                && self.holds_jump()
                && !self.jump_held
                && self.water_jump == 0.0
            {
                self.velocity = slid_off(original, *plane, 2.0);
                if self.velocity.z() < JUMP_SPEED {
                    self.velocity = self.velocity.with_z(JUMP_SPEED);
                }
                self.jump_msec = float_to_int(self.msec);
                self.jump_held = true;
                return Slid::Bounced;
            }
            self.velocity = slid_off(original, *plane, 1.0);
            let others = planes.iter().enumerate().filter(|(n, _)| *n != number);
            if !others
                .into_iter()
                .any(|(_, other)| self.velocity.dot(*other) < 0.0)
            {
                return Slid::Along;
            }
        }
        let &[first, second] = planes else {
            return Slid::Stopped;
        };
        let crease = first.cross(second);
        self.velocity = crease * crease.dot(self.velocity);
        Slid::Along
    }
}

/// `v` made to go at `speed` along `down`. C works it out part by part, each from the parts before
/// it as they have become, which shows where `down` is no axis.
fn falling_at(mut v: Vec3, down: Vec3, speed: f32) -> Vec3 {
    for axis in [Axis::X, Axis::Y, Axis::Z] {
        v[axis] += (speed - v.dot(down)) * down[axis];
    }
    v
}

/// A coordinate rounded to an eighth.
fn to_eighth(part: f32) -> f32 {
    double_to_float((f64::from(part) * EIGHTHS + f64::from(HALF)).floor() / EIGHTHS)
}

/// The coordinates that the clients of a server are sent (FTEBI-21.61).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Coordinates {
    /// Whole eighths, on the grid that a player is put on.
    #[default]
    Eighths,
    /// Floats, any place at all.
    Floats,
}

impl Coordinates {
    /// The place nearest to `part` that a client can be sent, halves away from 0.
    fn nearest(self, part: f32) -> f32 {
        match self {
            Self::Floats => part,
            Self::Eighths => (part * GRID + HALF.copysign(part)).trunc() / GRID,
        }
    }
}

/// Whether a move starts from the ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Footing {
    Ground,
    Air,
}

/// A wish to go one way at a speed.
#[derive(Clone, Copy)]
struct Wish {
    way: Vec3,
    speed: f32,
}

impl Wish {
    /// The wish to go at `velocity`, no faster than `most`.
    fn of(velocity: Vec3, most: f32) -> Self {
        let (way, speed) = velocity.normalize();
        Self {
            way,
            speed: if speed > most { most } else { speed },
        }
    }
}

/// One command's move while it runs.
struct Moving<'m, 'a, 'b, 'c> {
    call: &'m mut ServerCall<'a, 'b, 'c>,
    bodies: &'m Bodies,
    state: &'m mut PlayerMove,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    frametime: f32,
}

impl ServerCall<'_, '_, '_> {
    /// `PM_PlayerMove`: moves a player by its command, among `bodies` (FTEBI-21.47).
    pub(super) fn play_move(
        &mut self,
        bodies: &Bodies,
        state: &mut PlayerMove,
    ) -> Result<(), RunError> {
        state.touched.clear();
        let (forward, right, up) = angle_vectors(state.cmd.angles);
        let mut moving = Moving {
            call: self,
            bodies,
            frametime: double_to_float(f64::from(state.msec) * MILLISECOND),
            state,
            forward,
            right,
            up,
        };
        moving.run()
    }
}

impl Moving<'_, '_, '_, '_> {
    fn run(&mut self) -> Result<(), RunError> {
        match self.state.kind {
            Kind::Still => return self.find_place(),
            Kind::Spectator | Kind::OldSpectator => {
                self.state.angles = self.state.cmd.angles;
                self.spectate();
                self.state.on_ground = false;
                return Ok(());
            }
            Kind::Normal | Kind::Dead | Kind::Fly | Kind::WallWalk | Kind::SixDegrees => {}
        }
        self.state.angles = self.state.cmd.angles;
        self.nudge()?;
        self.find_place()?;
        let state = &mut *self.state;
        if state.vars.auto_bunny && !state.on_ground {
            state.jump_held = false;
        }
        #[expect(clippy::float_cmp_const, reason = "the level is one of 0, 1, 2 and 3")]
        let to_waist = state.water_level == WATER_TO_WAIST;
        if to_waist && state.kind != Kind::Fly {
            self.check_water_jump()?;
        }
        let frametime = self.frametime;
        let state = &mut *self.state;
        if state.rises() < 0.0 || state.kind == Kind::Dead {
            state.water_jump = 0.0;
        }
        if state.water_jump != 0.0 {
            state.water_jump = (state.water_jump - frametime).max(0.0);
        }
        if state.jump_msec != 0 {
            let since = float_to_int(int_to_float(state.jump_msec) + state.msec);
            state.jump_msec = if since > JUMP_TIME { 0 } else { since };
        }
        let jumps_late = state.vars.bunny_friction;
        if !jumps_late {
            state.check_jump();
        }
        self.slow_down()?;
        if self.state.water_level >= WATER_TO_WAIST {
            self.swim()?;
        } else if self.state.kind.flies() {
            self.fly()?;
        } else if self.state.on_ladder {
            self.climb()?;
        } else {
            self.run_or_fall()?;
        }
        if jumps_late {
            self.state.check_jump();
        }
        self.find_place()?;
        let state = &mut *self.state;
        if !state.vars.keeps_ground
            && state.on_ground
            && state.rises() < HARD_FALL
            && state.goes_into_ground()
        {
            state.slide_on_ground();
        }
        Ok(())
    }

    fn trace(&self, start: Vec3, end: Vec3, size: Bounds) -> Result<Met, RunError> {
        self.bodies.trace(self.call, (start, end), size)
    }

    /// The player's own box moved.
    fn trace_player(&self, start: Vec3, end: Vec3) -> Result<Met, RunError> {
        self.trace(start, end, self.state.size)
    }

    /// `PM_TestPlayerPosition`, which also remembers where the player is when `place` is free.
    fn is_free(&mut self, place: Vec3) -> Result<bool, RunError> {
        let fit = self
            .bodies
            .fit(self.call, place, self.state.size, Portals::Counted)?;
        if fit == Fit::Free {
            self.state.safe = Some(self.state.origin);
        }
        Ok(fit != Fit::Blocked)
    }

    /// `PM_PlayerTracePortals`: the player's move on through a portal when it meets one, and how
    /// far along the first move the portal was.
    fn trace_through(&mut self, start: Vec3, end: Vec3) -> Result<(Met, Option<f32>), RunError> {
        let met = self.trace_player(start, end)?;
        let body = met.body.and_then(|number| self.bodies.get(number));
        let Some(portal) = body
            .filter(|body| body.is_portal())
            .map(|body| body.entity.index())
        else {
            return Ok((met, None));
        };
        let at = met.impact.trace.endpos;
        let Some(beyond) = self.through_portal(portal, (at, end - at))? else {
            return Ok((met, None));
        };
        let mut exit = self.trace_player(beyond.from, beyond.from + beyond.rest)?;
        let endpos = exit.impact.trace.endpos.map(to_eighth);
        exit.impact.trace.endpos = endpos;
        if !self.is_free(endpos)? {
            return Ok((met, None));
        }
        self.state.angles = beyond.angles;
        self.state.velocity = beyond.velocity;
        let along = met.impact.trace.fraction;
        Ok((exit, (along != 0.0).then_some(along)))
    }

    /// `PM_PortalTransform`: a move as it is beyond `portal`, when the player fits there
    /// (FTEBI-21.49).
    fn through_portal(
        &mut self,
        portal: usize,
        (from, rest): (Vec3, Vec3),
    ) -> Result<Option<Beyond>, RunError> {
        let call = &mut *self.call;
        let was = call.global("self");
        let value = call.value_of(portal);
        call.set_global("self", Slot::from_i32(value));
        let transform = call.extra_raw(portal, "camera_transform");
        let angles = Vec3::from(self.state.angles);
        let down = if self.state.down.is_zero() {
            DOWN
        } else {
            self.state.down
        };
        call.set_parms(&[from, angles]);
        call.set_global_vector("v_forward", self.state.velocity);
        call.set_global_vector("v_right", rest);
        call.set_global_vector("v_up", down);
        call.run(transform)?;
        let from = call.returned_vector().map(to_eighth);
        let velocity = call.global_vector("v_forward");
        let rest = call.global_vector("v_right");
        let turned_down = call.global_vector("v_up");
        let fit = self
            .bodies
            .fit(self.call, from, self.state.size, Portals::Ignored)?;
        let beyond = if fit == Fit::Blocked {
            None
        } else {
            let mut velocity = velocity;
            let speed = f64::from(velocity.dot(velocity)).sqrt();
            let is_upright = f64::from(turned_down.dot(self.state.down)) >= MIN_STEP_NORMAL;
            if !is_upright && speed < PORTAL_SPEED {
                let faster = DVec3::from(velocity) * (PORTAL_SPEED / speed);
                velocity = faster.to_f32();
            }
            let call = &mut *self.call;
            let (forward, right, up) = angle_vectors(self.state.angles);
            call.set_parms(&[from, angles]);
            call.set_global_vector("v_forward", forward);
            call.set_global_vector("v_right", right);
            call.set_global_vector("v_up", up);
            call.run(transform)?;
            let facing = |name| call.global_vector(name).get();
            let angles = view_angles(facing("v_forward"), Some(facing("v_up")));
            Some(Beyond {
                from,
                rest,
                velocity,
                angles,
            })
        };
        self.call.set_global("self", was);
        Ok(beyond)
    }

    /// `PM_SlideMove`: the player goes on for the frame, along what it meets; what stopped it.
    fn slide(&mut self) -> Result<i32, RunError> {
        let mut original = self.state.velocity;
        let mut planes: Vec<Vec3> = Vec::new();
        let mut left = self.frametime;
        let mut blocked = 0;
        for _ in 0..BUMPS {
            let start = self.state.origin;
            let end = start.scaled_add(left, self.state.velocity);
            let (met, portal) = self.trace_through(start, end)?;
            if let Some(along) = portal {
                left -= left * along;
                original = self.state.velocity;
                planes.clear();
            }
            let trace = met.impact.trace;
            if trace.startsolid || trace.allsolid {
                self.state.velocity = Vec3::ZERO;
                return Ok(BLOCKED_FLOOR | BLOCKED_WALL);
            }
            if trace.fraction > 0.0 {
                self.state.origin = trace.endpos;
                planes.clear();
            }
            #[expect(
                clippy::float_cmp,
                reason = "spec FTEBI-21.50: FTE tests fraction == 1"
            )]
            if trace.fraction == 1.0 {
                break;
            }
            self.state.touch(self.bodies, &met);
            let normal = trace.plane.normal;
            blocked |= if f64::from(normal.z()) >= MIN_STEP_NORMAL {
                BLOCKED_FLOOR
            } else if normal.z() == 0.0 {
                BLOCKED_WALL
            } else {
                BLOCKED_OTHER
            };
            left -= left * trace.fraction;
            if planes.len() >= MAX_CLIP_PLANES {
                self.state.velocity = Vec3::ZERO;
                break;
            }
            planes.push(normal);
            match self.state.slide_along(&planes, original) {
                Slid::Along if self.state.velocity.dot(original) > 0.0 => {}
                Slid::Along | Slid::Stopped => {
                    self.state.velocity = Vec3::ZERO;
                    break;
                }
                Slid::Bounced => return Ok(blocked),
            }
        }
        if self.state.water_jump != 0.0 {
            self.state.velocity = original;
        }
        Ok(blocked)
    }

    /// `PM_StepSlideMove`: the same, or up a step where that goes further (FTEBI-21.51).
    fn step_slide(&mut self, from: Footing) -> Result<i32, RunError> {
        let down = self.state.down;
        let mut height = self.state.vars.level.step_height;
        let before = (self.state.origin, self.state.velocity);
        let blocked = self.slide()?;
        if blocked == 0 {
            if from == Footing::Ground && self.state.vars.step_down {
                let start = self.state.origin;
                let (met, _) = self.trace_through(start, start.scaled_add(height, down))?;
                let trace = met.impact.trace;
                #[expect(
                    clippy::float_cmp,
                    reason = "spec FTEBI-21.51: FTE tests fraction != 1"
                )]
                let lands = trace.fraction != 1.0
                    && f64::from(-down.dot(trace.plane.normal)) > MIN_STEP_NORMAL
                    && !trace.startsolid
                    && !trace.allsolid;
                if lands {
                    self.state.origin = trace.endpos;
                }
            }
            return Ok(blocked);
        }
        if from == Footing::Air {
            if blocked & BLOCKED_WALL == 0 {
                return Ok(blocked);
            }
            let start = if -down.dot(before.1) < 0.0 {
                self.state.origin
            } else {
                before.0
            };
            let met = self.trace_player(start, start.scaled_add(height, down))?;
            let trace = met.impact.trace;
            #[expect(
                clippy::float_cmp,
                reason = "spec FTEBI-21.51: FTE tests fraction == 1"
            )]
            let is_open = trace.fraction == 1.0;
            if is_open || !self.state.is_floor(trace.plane.normal) {
                return Ok(blocked);
            }
            height -= start.z() - trace.endpos.z();
        }
        let slid = (self.state.origin, self.state.velocity);
        (self.state.origin, self.state.velocity) = before;
        if !self.steps_further(before.0, slid.0, height, from)? {
            (self.state.origin, self.state.velocity) = slid;
            return Ok(blocked);
        }
        self.state.fall_at(slid.1.dot(down));
        if !self.state.on_ground
            && self.state.water_level < WATER_TO_WAIST
            && blocked & BLOCKED_WALL != 0
        {
            let risen = self.state.origin.z() - before.0.z();
            let scale = double_to_float(1.0 - STEP_COST * f64::from(risen));
            let velocity = self.state.velocity;
            self.state.velocity = (velocity * scale).with_z(velocity.z());
        }
        Ok(blocked)
    }

    /// The move from `original` made a step of `height` up, and whether it goes further than the
    /// one that ended at `slid`.
    fn steps_further(
        &mut self,
        original: Vec3,
        slid: Vec3,
        height: f32,
        from: Footing,
    ) -> Result<bool, RunError> {
        let down = self.state.down;
        let (met, _) = self.trace_through(original, original.scaled_add(-height, down))?;
        let trace = met.impact.trace;
        if !trace.startsolid && !trace.allsolid {
            self.state.origin = trace.endpos;
        }
        // FTE looks at where the player was, not at its velocity.
        if from == Footing::Air && -down.dot(original) < 0.0 {
            self.state.fall_at(0.0);
        }
        self.slide()?;
        let start = self.state.origin;
        let (met, _) = self.trace_through(start, start.scaled_add(height, down))?;
        let trace = met.impact.trace;
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-21.51: FTE tests fraction != 1"
        )]
        if trace.fraction != 1.0 && !self.state.is_floor(trace.plane.normal) {
            return Ok(false);
        }
        if !trace.startsolid && !trace.allsolid {
            self.state.origin = trace.endpos;
        }
        if -down.dot(self.state.origin) < -down.dot(original) {
            return Ok(false);
        }
        let gone = |to: Vec3| {
            let level = falling_at(to - original, down, 0.0);
            level.dot(level)
        };
        Ok(gone(slid) < gone(self.state.origin))
    }

    /// `PM_Friction` (FTEBI-21.52).
    fn slow_down(&mut self) -> Result<(), RunError> {
        let state = &*self.state;
        let vars = state.vars;
        if state.water_jump != 0.0 {
            return Ok(());
        }
        let velocity = state.velocity;
        let speed = velocity.length();
        if speed < STILL {
            let z = if state.kind.flies() {
                0.0
            } else {
                velocity.z()
            };
            self.state.velocity = Vec3::new(0.0, 0.0, z);
            return Ok(());
        }
        let control = if speed < vars.level.stop_speed {
            vars.level.stop_speed
        } else {
            speed
        };
        let drop = if state.water_level >= WATER_TO_WAIST {
            speed * vars.level.water_friction * state.water_level * self.frametime
        } else if state.kind.flies() {
            speed * vars.fly_friction * self.frametime
        } else if state.on_ground {
            let mut friction = vars.level.friction;
            #[expect(clippy::float_cmp, reason = "spec FTEBI-21.52: FTE tests != 1")]
            if vars.edge_friction != 1.0 && self.is_at_edge(speed)? {
                friction *= vars.edge_friction;
            }
            control * friction * self.frametime
        } else if state.on_ladder {
            control * vars.level.friction * self.frametime * LADDER_FRICTION
        } else {
            return Ok(());
        };
        let slowed = speed - drop;
        let slowed = if slowed < 0.0 { 0.0 } else { slowed };
        self.state.velocity = velocity * (slowed / speed);
        Ok(())
    }

    /// Whether there is no ground in front of a player that goes at `speed`.
    fn is_at_edge(&self, speed: f32) -> Result<bool, RunError> {
        let state = &*self.state;
        let (origin, velocity) = (state.origin, state.velocity);
        let start = Vec3::new(
            origin.x() + velocity.x() / speed * EDGE_AHEAD,
            origin.y() + velocity.y() / speed * EDGE_AHEAD,
            origin.z() + state.size.mins().z(),
        );
        let size = match state.vars.edge_look {
            EdgeLook::Box => state.size,
            EdgeLook::Line => Bounds::at(POINT),
        };
        let end = start.with_z(start.z() - EDGE_DEPTH);
        let trace = self.trace(start, end, size)?.impact.trace;
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-21.52: FTE tests fraction == 1"
        )]
        let is_open = trace.fraction == 1.0;
        Ok(is_open && !trace.startsolid)
    }

    /// Where the command wishes to go, by where the player looks, without its up.
    fn wished(&self) -> Vec3 {
        let cmd = &self.state.cmd;
        self.forward * cmd.forward + self.right * cmd.side
    }

    /// `PM_WaterMove`.
    fn swim(&mut self) -> Result<(), RunError> {
        let state = &mut *self.state;
        let vars = state.vars;
        let is_idle = state.kind != Kind::Fly
            && state.cmd.moves().iter().all(|part| *part == 0.0)
            && !state.on_ladder;
        let sinks = if is_idle {
            vars.sink_speed
        } else {
            -state.cmd.up
        };
        let down = state.down;
        let wish = Wish::of(self.wished().scaled_add(sinks, down), vars.top_speed);
        let speed = double_to_float(f64::from(wish.speed) * SWIM_SHARE);
        self.state
            .accelerate(wish.way, speed, vars.level.water_accelerate, self.frametime);
        self.step_slide(Footing::Ground).map(drop)
    }

    /// `PM_FlyMove`.
    fn fly(&mut self) -> Result<(), RunError> {
        let rise = self.state.cmd.up;
        let wish = match self.state.kind {
            Kind::SixDegrees => self.wished().scaled_add(rise, self.up),
            _ => self.wished().scaled_add(-rise, self.state.down),
        };
        let vars = self.state.vars;
        let wish = Wish::of(wish, vars.top_speed);
        self.state
            .accelerate(wish.way, wish.speed, vars.level.accelerate, self.frametime);
        self.step_slide(Footing::Ground).map(drop)
    }

    /// `PM_LadderMove` (FTEBI-21.53).
    fn climb(&mut self) -> Result<(), RunError> {
        let vars = self.state.vars;
        let down = self.state.down;
        let mut wish = self.wished().scaled_add(self.state.cmd.up, self.up);
        if wish.z() >= CLIMB_SPEED || wish.z() <= -CLIMB_SPEED {
            wish = wish.with_z(wish.z() * CLIMB_SCALE);
        }
        if self.state.holds_jump() {
            wish = wish.scaled_add(-vars.top_speed, down);
        }
        let wish = Wish::of(wish, vars.top_speed);
        self.state.accelerate(
            wish.way,
            wish.speed,
            vars.level.water_accelerate,
            self.frametime,
        );
        let velocity = self.state.velocity;
        let end = self.state.origin.scaled_add(self.frametime, velocity);
        let start = end.scaled_add(-(vars.level.step_height + 1.0), down);
        let trace = self.trace_player(start, end)?.impact.trace;
        if !trace.startsolid && !trace.allsolid {
            self.state.origin = trace.endpos;
            return Ok(());
        }
        self.fly()
    }

    /// `PM_AirMove`: a player on the ground or in the air (FTEBI-21.54).
    fn run_or_fall(&mut self) -> Result<(), RunError> {
        let down = self.state.down;
        let vars = self.state.vars;
        let [pitch, yaw, roll] = self.state.angles;
        #[expect(
            clippy::float_cmp,
            clippy::float_cmp_const,
            reason = "spec FTEBI-21.54: FTE looks for just these"
        )]
        if down.z() == -1.0 && pitch.abs() == STRAIGHT {
            let pitch = double_to_float(f64::from(pitch) * OFF_STRAIGHT);
            (self.forward, self.right, self.up) = angle_vectors([pitch, yaw, roll]);
        }
        let level = |v: Vec3| falling_at(v, down, 0.0).normalize().0;
        (self.forward, self.right) = (level(self.forward), level(self.right));
        let wish = Wish::of(falling_at(self.wished(), down, 0.0), vars.top_speed);
        let frametime = self.frametime;
        let pull = vars.pull * frametime;
        let state = &mut *self.state;
        if !state.on_ground {
            state.air_accelerate(wish.way, wish.speed, frametime);
            state.velocity = state.velocity.scaled_add(pull, down);
            let blocked = if state.velocity.dot(state.velocity) > WIND_SPEED * WIND_SPEED {
                self.step_slide(Footing::Ground)?
            } else if vars.air_step {
                self.step_slide(Footing::Air)?
            } else {
                self.slide()?
            };
            if vars.keeps_ground && blocked & BLOCKED_FLOOR != 0 {
                self.state.on_ground = true;
            }
            return Ok(());
        }
        if vars.slide_fix {
            if state.velocity.dot(down) < 0.0 {
                state.fall_at(0.0);
            }
            state.accelerate(wish.way, wish.speed, vars.level.accelerate, frametime);
            state.velocity = state.velocity.scaled_add(pull, down);
        } else {
            state.fall_at(0.0);
            state.accelerate(wish.way, wish.speed, vars.level.accelerate, frametime);
        }
        if !vars.slidy_slopes {
            let along = -state.velocity.dot(down);
            let level = state.velocity.scaled_add(along, down);
            if level.dot(level) == 0.0 {
                state.velocity = Vec3::ZERO;
                return Ok(());
            }
            if !vars.slide_fix {
                state.fall_at(0.0);
            }
        }
        self.step_slide(Footing::Ground).map(drop)
    }

    /// Turns the way down of a player that walks on walls to the one it is at (FTEBI-21.55).
    fn cling(&mut self) -> Result<(), RunError> {
        let origin = self.state.origin;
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
        for (start, end) in looks {
            let trace = self.trace(start, end, Bounds::at(POINT))?.impact.trace;
            if trace.fraction < 1.0 {
                self.state.down = -trace.plane.normal;
                break;
            }
        }
        Ok(())
    }

    /// `PM_CategorizePosition`: what the player stands on, and what it is in (FTEBI-21.55).
    fn find_place(&mut self) -> Result<(), RunError> {
        if self.state.down.is_zero() {
            self.state.down = DOWN;
        }
        if self.state.kind == Kind::WallWalk {
            self.cling()?;
        }
        let down = self.state.down;
        let mut floor = None;
        if self.state.rises() > RISING {
            self.state.on_ground = false;
        } else if !self.state.vars.keeps_ground || self.state.on_ground {
            floor = self.find_ground(down)?;
        }
        let origin = self.state.origin;
        let size = self.state.size;
        let eyes = origin.z() + size.mins().z() + FEET + VIEW_HEIGHT;
        let depth = Depth::of(origin, size, eyes, |point| {
            self.bodies.contents(self.call, point)
        })?;
        self.state.water_level = depth.level;
        self.state.water = depth.contents;
        let about = self.bodies.contents_about(self.call, origin, size)?;
        if about.meets(Contents::LADDER) {
            let (ahead, _) = self.forward.with_z(0.0).normalize();
            let end = origin.scaled_add(LADDER_REACH, ahead);
            if self.trace_player(origin, end)?.impact.trace.fraction < 1.0 {
                self.state.on_ladder = true;
                self.state.on_ground = false;
            }
        }
        let state = &mut *self.state;
        if !state.vars.keeps_ground
            && state.on_ground
            && state.kind != Kind::Fly
            && state.water_level < WATER_TO_WAIST
            && let Some(floor) = floor
        {
            state.origin = floor;
        }
        Ok(())
    }

    /// Finds the ground just below the player, or at the foot of the slope there; where the player
    /// is once it stands on it.
    fn find_ground(&mut self, down: Vec3) -> Result<Option<Vec3>, RunError> {
        let start = self.state.origin;
        let (mut met, _) = self.trace_through(start, start + down)?;
        let trace = met.impact.trace;
        if !trace.startsolid && trace.fraction < 1.0 && !self.state.is_floor(trace.plane.normal) {
            let bounce = slid_off(down, trace.plane.normal, 2.0);
            let end = trace.endpos.scaled_add(1.0 - trace.fraction, bounce);
            (met, _) = self.trace_through(trace.endpos, end)?;
        }
        let trace = met.impact.trace;
        let state = &mut *self.state;
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-21.55: FTE tests fraction == 1"
        )]
        let is_open = trace.fraction == 1.0;
        let body = met.body.and_then(|number| self.bodies.get(number));
        if !trace.startsolid && (is_open || !state.is_floor(trace.plane.normal)) {
            state.on_ground = false;
        } else {
            state.on_ground = !trace.startsolid;
            state.ground = body.map_or(0, |body| body.entity.index());
            state.ground_normal = trace.plane.normal;
            state.water_jump = 0.0;
        }
        if met.body.is_some_and(|number| number > 0) {
            state.touch(self.bodies, &met);
        }
        Ok((!trace.startsolid && !trace.allsolid).then_some(trace.endpos))
    }

    /// `PM_CheckWaterJump`: a player in water to its waist, at an edge, hops out.
    fn check_water_jump(&mut self) -> Result<(), RunError> {
        let state = &*self.state;
        if state.water_jump > 0.0 || state.kind == Kind::Dead || state.velocity.z() < JUMPED_IN {
            return Ok(());
        }
        let (ahead, _) = self.forward.with_z(0.0).normalize();
        let waist = state.origin.z() + (WAIST + state.size.mins().z());
        let is_open = |height: f32| {
            let start = state.origin.with_z(height);
            let end = start.scaled_add(LADDER_REACH, ahead);
            let met = self.trace(start, end, Bounds::at(POINT))?;
            Ok::<_, RunError>(met.impact.trace.fraction >= 1.0)
        };
        let mut height = waist;
        if is_open(height)? {
            height += SECOND_LOOK;
            if is_open(height)? {
                return Ok(());
            }
        }
        if !is_open(height + EYES)? {
            return Ok(());
        }
        let state = &mut *self.state;
        state.velocity = (ahead * HOP_AHEAD).with_z(HOP_UP);
        state.water_jump = HOP_TIME;
        state.jump_held = true;
        Ok(())
    }

    /// `PM_NudgePosition`: moves a player that is stuck a little way, to where it is not.
    fn nudge(&mut self) -> Result<(), RunError> {
        let base = self.state.origin;
        let near = base.map(|part| self.state.vars.coordinates.nearest(part));
        let level = |z: f32| {
            NUDGES
                .into_iter()
                .flat_map(move |x| NUDGES.map(|y| Vec3::new(x, y, z)))
        };
        let further = [Axis::X, Axis::Y, Axis::Z].into_iter().flat_map(|axis| {
            [NUDGE_FURTHER, -NUDGE_FURTHER].map(|by| {
                let mut place = base;
                place[axis] = near[axis] + by;
                place
            })
        });
        let steps = float_to_int(self.state.vars.level.step_height);
        let higher = (1..steps).map(int_to_float).flat_map(level);
        let places = NUDGES.into_iter().flat_map(level).map(|by| near + by);
        for place in places.chain(further).chain(higher.map(|by| near + by)) {
            self.state.origin = place;
            if self.is_free(place)? {
                return Ok(());
            }
        }
        // The test of the safe place makes the last place tried the safe one, so that is where FTE
        // leaves the player, unless a portal has a hole at the safe place.
        self.state.origin = base;
        if let Some(safe) = self.state.safe
            && self.is_free(safe)?
        {
            self.state.origin = self.state.safe.unwrap_or(base);
        }
        Ok(())
    }

    /// `PM_SpectatorMove`.
    fn spectate(&mut self) {
        let frametime = self.frametime;
        let (forward, _) = self.forward.normalize();
        let (right, _) = self.right.normalize();
        let state = &mut *self.state;
        let vars = state.vars;
        let speed = state.velocity.length();
        if speed < STILL {
            state.velocity = Vec3::ZERO;
        } else {
            let friction = double_to_float(f64::from(vars.level.friction) * SPECTATOR_FRICTION);
            let control = if speed < vars.level.stop_speed {
                vars.level.stop_speed
            } else {
                speed
            };
            let slowed = speed - control * friction * frametime;
            let slowed = if slowed < 0.0 { 0.0 } else { slowed };
            state.velocity = state.velocity * (slowed / speed);
        }
        let wish = forward * state.cmd.forward + right * state.cmd.side;
        let wish = wish.with_z(wish.z() + state.cmd.up);
        let wish = Wish::of(wish, vars.level.spectator_speed);
        let missing = wish.speed - state.velocity.dot(wish.way);
        if missing > 0.0 {
            let added = vars.level.accelerate * frametime * wish.speed;
            let added = if added > missing { missing } else { added };
            state.velocity = state.velocity.scaled_add(added, wish.way);
        } else if state.kind == Kind::OldSpectator {
            return;
        }
        state.origin = state.origin.scaled_add(frametime, state.velocity);
    }
}

/// A move as it is beyond a portal.
struct Beyond {
    from: Vec3,
    /// The rest of the move.
    rest: Vec3,
    velocity: Vec3,
    angles: [f32; 3],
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
