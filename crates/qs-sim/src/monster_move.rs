// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_move.c, SV_CheckBottom, SV_movestep, SV_StepDirection, SV_FixCheckBottom, SV_NewChaseDir, SV_CloseEnough, SV_MoveToGoal
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_walkmove
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_move.c, SV_CheckBottom, set_move_trace, SV_movestep, SV_StepDirection, SV_MoveToGoal
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_cmds.c, PF_walkmove, PF_movestep
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_move.c, World_NewChaseDir, World_CloseEnough, World_MoveToGoal

//! How a monster walks (`docs/spec/engine/move.md`). The game's code calls `movetogoal` or
//! `walkmove`, and the server takes one step for it. From the largest part to the smallest:
//!
//! - `move_to_goal` steps the way the monster already faces, and now and then picks a new way.
//! - `new_chase_dir` tries the eight ways round the compass until the monster can take one.
//! - `step_direction` turns the monster toward a way and steps.
//! - `movestep` takes the step, up or down a stair, and refuses one off a ledge.
//! - `bottom` tells whether there is ground under every corner of the monster.
//!
//! Every engine picks its way alike. The step itself is the engine's rule (PRULE-2.30), and
//! [`fteqw`] has FTEQW's, whose monsters can walk on a wall.

use qc_builtins::math::anglemod;
use qc_progs::Game;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{Builtins as _, RunError};
use qs_units::{Axis, Vec3};

use crate::builtins::{PARM0, PARM1, PARM2, PARM3};
use crate::collision::{CONTENTS_EMPTY, CONTENTS_SOLID, MoveKind, Trace};
use crate::physics::rules::Monsters;
use crate::player::motion::STEP_HEIGHT;
use crate::server::{FL_ONGROUND, ServerCall, Vm};
use crate::{HALF, POINT};

pub(crate) mod fteqw;

/// The eight ways a monster heads, in degrees, 45 apart (MOVE-4).
const EAST: f32 = 0.0;
const NORTH_EAST: f32 = 45.0;
const NORTH: f32 = 90.0;
const NORTH_WEST: f32 = 135.0;
const WEST: f32 = 180.0;
const SOUTH_WEST: f32 = 225.0;
const SOUTH: f32 = 270.0;
const SOUTH_EAST: f32 = 315.0;
/// What id's `SV_NewChaseDir` has for south-west on the direct route, 215 and not 225 (MOVE-4.2).
const DIRECT_SOUTH_WEST: f32 = 215.0;
/// The degrees between two headings, `(int)(actor->v.ideal_yaw/45)*45` (MOVE-4).
const HEADING_STEP: i32 = 45;
/// Half a circle (MOVE-4).
const HALF_TURN: f32 = 180.0;
/// A circle's degrees (MOVE-3.1).
const FULL_TURN: f64 = 360.0;
/// How far a flying monster's step bends toward its enemy (MOVE-2.1).
const FLY_ADJUST: f32 = 8.0;
/// `dz > 40` lowers a flying monster's step (MOVE-2.1).
const FLY_HIGH: f32 = 40.0;
/// `dz < 30` raises it (MOVE-2.1).
const FLY_LOW: f32 = 30.0;
/// `FL_FLY`.
const FL_FLY: i32 = 1;
/// `FL_SWIM`.
const FL_SWIM: i32 = 2;
/// `FL_PARTIALGROUND`.
const FL_PARTIALGROUND: i32 = 1024;
/// `ChangeYaw`, builtin 49 (MOVE-3.1).
const CHANGEYAW: u32 = 49;
/// How far an enemy must be off an axis for the chase to head along it (MOVE-4.1).
const CHASE_SLACK: f32 = 10.0;
/// The turn a step must be within, `delta > 45 && delta < 315` (MOVE-3.2).
const TURN_TOLERANCE: (f32, f32) = (45.0, 315.0);
/// `(rand()&3) == 1`, the draw that turns a chase one time in four (MOVE-5.3, H2-14.5).
const CHASE_DRAW_MASK: u32 = 3;
/// Hexen II's `FL_HUNTFACE`, which makes a flying or swimming monster step as a walker
/// (H2-14.2).
const FL_HUNTFACE: i32 = 65_536;
/// Hexen II's `FL_NOZ`, which does the same (H2-14.2).
const FL_NOZ: i32 = 131_072;
/// Hexen II's `FL_SET_TRACE`: a chase step writes the trace globals (H2-14.4).
const FL_SET_TRACE: i32 = 262_144;

/// How `SV_movestep` is called: Quake's `relink`, and Hexen II's `noenemy` and `set_trace`
/// (MOVE-2, H2-14.2, H2-14.3).
#[derive(Clone, Copy)]
struct StepCall {
    relink: Relink,
    enemy: Enemy,
    trace: TraceGlobals,
}

/// Whether a taken step relinks the monster.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Relink {
    Link,
    Hold,
}

/// Whether a flying step bends toward the monster's enemy, `!noenemy` (H2-14.2).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Enemy {
    Bend,
    Ignore,
}

/// Whether each trace of the step writes the trace globals, `set_trace` (H2-14.3).
#[derive(Clone, Copy, PartialEq, Eq)]
enum TraceGlobals {
    Write,
    Keep,
}

impl TraceGlobals {
    /// The `qboolean` a float argument makes: true when its truncation is not 0 (H2-14.3).
    fn of(value: f32) -> Self {
        if float_to_int(value) == 0 {
            Self::Keep
        } else {
            Self::Write
        }
    }
}

impl StepCall {
    /// Quake's call, `relink` as given, bending toward the enemy, writing nothing.
    const fn quake(relink: Relink) -> Self {
        Self {
            relink,
            enemy: Enemy::Bend,
            trace: TraceGlobals::Keep,
        }
    }
}

impl ServerCall<'_, '_, '_> {
    /// A point trace for `SV_CheckBottom`, with Hexen II's `hull` 0 (H2-14.1).
    fn point(&mut self, (from, to): (Vec3, Vec3), ent: usize) -> Result<Trace, RunError> {
        self.hull_cleared(ent, |call| {
            call.trace((from, POINT, POINT, to), MoveKind::NoMonsters, ent)
        })
    }

    /// A trace of `SV_movestep`, which writes the trace globals when `globals` says to,
    /// `set_move_trace` (H2-14.3).
    fn step_trace(
        &mut self,
        line: (Vec3, Vec3, Vec3, Vec3),
        ent: usize,
        globals: TraceGlobals,
    ) -> Result<Trace, RunError> {
        let trace = self.trace(line, MoveKind::Normal, ent)?;
        if globals == TraceGlobals::Write {
            self.set_trace_globals(&trace);
        }
        Ok(trace)
    }

    /// Moves edict `ent` to `origin`, relinking it when `relink` says to.
    fn step_to(&mut self, ent: usize, origin: Vec3, relink: Relink) -> Result<(), RunError> {
        self.set_vector(ent, "origin", origin);
        if relink == Relink::Link {
            self.link_and_touch(ent)?;
        }
        Ok(())
    }

    /// `SV_CheckBottom` (MOVE-1).
    pub(crate) fn bottom(&mut self, ent: usize) -> Result<bool, RunError> {
        let origin = self.vector(ent, "origin");
        let mins = origin + self.vector(ent, "mins");
        let maxs = origin + self.vector(ent, "maxs");
        let corners = [
            (mins.x(), mins.y()),
            (mins.x(), maxs.y()),
            (maxs.x(), mins.y()),
            (maxs.x(), maxs.y()),
        ];
        // MOVE-1.1
        let mut all_solid = true;
        for (x, y) in corners {
            let contents = self.point_contents(Vec3::new(x, y, mins.z() - 1.0))?;
            if contents != CONTENTS_SOLID {
                all_solid = false;
                break;
            }
        }
        if all_solid {
            return Ok(true);
        }
        // MOVE-1.2
        let middle = [(mins.x() + maxs.x()) * HALF, (mins.y() + maxs.y()) * HALF];
        let top = mins.z();
        let floor = top - 2.0 * STEP_HEIGHT;
        let [mx, my] = middle;
        let centre = self.point((Vec3::new(mx, my, top), Vec3::new(mx, my, floor)), ent)?;
        if is_whole(centre.fraction) {
            return Ok(false);
        }
        let mid = centre.endpos.z();
        // MOVE-1.3
        for (x, y) in corners {
            let trace = self.point((Vec3::new(x, y, top), Vec3::new(x, y, floor)), ent)?;
            if is_whole(trace.fraction) || mid - trace.endpos.z() > STEP_HEIGHT {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `SV_movestep` (MOVE-2, H2-14.2).
    fn movestep(&mut self, ent: usize, step: Vec3, call: StepCall) -> Result<bool, RunError> {
        let oldorg = self.vector(ent, "origin");
        let mins = self.vector(ent, "mins");
        let maxs = self.vector(ent, "maxs");
        let flags = self.flags(ent);
        // MOVE-2.1: flying and swimming monsters do not step up; H2-14.2: in Hexen II, unless
        // they hunt the face or keep their height.
        if flags & (FL_SWIM | FL_FLY) != 0 {
            match self.game() {
                Game::Quake | Game::QuakeWorld => return self.fly_step(ent, step, call.relink),
                Game::Hexen2 if flags & (FL_HUNTFACE | FL_NOZ) == 0 => {
                    return self.hexen2_fly_step(ent, step, call);
                }
                Game::Hexen2 => {}
            }
        }
        // MOVE-2.2: push down from a step height above the wished position.
        let mut neworg = oldorg + step;
        neworg[Axis::Z] += STEP_HEIGHT;
        let mut end = neworg;
        end[Axis::Z] -= STEP_HEIGHT * 2.0;
        let mut trace = self.step_trace((neworg, mins, maxs, end), ent, call.trace)?;
        if trace.allsolid {
            return Ok(false);
        }
        if trace.startsolid {
            neworg[Axis::Z] -= STEP_HEIGHT;
            trace = self.step_trace((neworg, mins, maxs, end), ent, call.trace)?;
            if trace.allsolid || trace.startsolid {
                return Ok(false);
            }
        }
        // MOVE-2.3
        if is_whole(trace.fraction) {
            if flags & FL_PARTIALGROUND != 0 {
                // "if monster had the ground pulled out, go ahead and fall"
                self.step_to(ent, oldorg + step, call.relink)?;
                let flags = self.flags(ent) & !FL_ONGROUND;
                self.set_flags(ent, flags);
                return Ok(true);
            }
            // "walked off an edge"
            return Ok(false);
        }
        // MOVE-2.4: check point traces down for dangling corners.
        self.set_vector(ent, "origin", trace.endpos);
        if !self.bottom(ent)? {
            if flags & FL_PARTIALGROUND != 0 {
                if call.relink == Relink::Link {
                    self.link_and_touch(ent)?;
                }
                return Ok(true);
            }
            self.set_vector(ent, "origin", oldorg);
            return Ok(false);
        }
        // MOVE-2.5: only when it is set, so a `flags` that is not a whole number is kept.
        if flags & FL_PARTIALGROUND != 0 {
            let flags = self.flags(ent) & !FL_PARTIALGROUND;
            self.set_flags(ent, flags);
        }
        self.set_entity(ent, "groundentity", trace.ent.unwrap_or(0));
        if call.relink == Relink::Link {
            self.link_and_touch(ent)?;
        }
        Ok(true)
    }

    /// Quake's step of a flying or swimming monster (MOVE-2.1).
    fn fly_step(&mut self, ent: usize, step: Vec3, relink: Relink) -> Result<bool, RunError> {
        let mins = self.vector(ent, "mins");
        let maxs = self.vector(ent, "maxs");
        let flags = self.flags(ent);
        let enemy = self.entity(ent, "enemy");
        for attempt in 0..2 {
            let origin = self.vector(ent, "origin");
            let mut neworg = origin + step;
            if attempt == 0 && enemy != 0 {
                let dz = origin.z() - self.vector(enemy, "origin").z();
                if dz > FLY_HIGH {
                    neworg[Axis::Z] -= FLY_ADJUST;
                }
                if dz < FLY_LOW {
                    neworg[Axis::Z] += FLY_ADJUST;
                }
            }
            let trace = self.trace((origin, mins, maxs, neworg), MoveKind::Normal, ent)?;
            if is_whole(trace.fraction) {
                let contents = self.point_contents(trace.endpos)?;
                if flags & FL_SWIM != 0 && contents == CONTENTS_EMPTY {
                    // "swim monster left water"
                    return Ok(false);
                }
                self.step_to(ent, trace.endpos, relink)?;
                return Ok(true);
            }
            if enemy == 0 {
                break;
            }
        }
        Ok(false)
    }

    /// Hexen II's step of a flying or swimming monster (H2-14.2): the bend only when `call`
    /// follows the enemy, and a swimmer that would leave the water keeps its height.
    fn hexen2_fly_step(
        &mut self,
        ent: usize,
        step: Vec3,
        call: StepCall,
    ) -> Result<bool, RunError> {
        let mins = self.vector(ent, "mins");
        let maxs = self.vector(ent, "maxs");
        let flags = self.flags(ent);
        // `noenemy` stops after one try as the world for an enemy does.
        let enemy = match call.enemy {
            Enemy::Bend => self.entity(ent, "enemy"),
            Enemy::Ignore => 0,
        };
        for attempt in 0..2 {
            let origin = self.vector(ent, "origin");
            let mut neworg = origin + step;
            if attempt == 0 && enemy != 0 {
                let dz = origin.z() - self.vector(enemy, "origin").z();
                if dz > FLY_HIGH {
                    neworg[Axis::Z] -= FLY_ADJUST;
                } else if dz < FLY_LOW {
                    neworg[Axis::Z] += FLY_ADJUST;
                }
            }
            let trace = if flags & FL_SWIM != 0 && self.point_contents(neworg)? == CONTENTS_EMPTY {
                // "Would end up out of water, don't do z move"
                neworg[Axis::Z] = origin.z();
                let trace = self.step_trace((origin, mins, maxs, neworg), ent, call.trace)?;
                if !is_whole(trace.fraction) || self.point_contents(trace.endpos)? == CONTENTS_EMPTY
                {
                    // "swim monster left water"
                    return Ok(false);
                }
                trace
            } else {
                self.step_trace((origin, mins, maxs, neworg), ent, call.trace)?
            };
            if is_whole(trace.fraction) {
                self.step_to(ent, trace.endpos, call.relink)?;
                return Ok(true);
            }
            if enemy == 0 {
                break;
            }
        }
        Ok(false)
    }

    /// `SV_StepDirection` (MOVE-3).
    fn step_direction(&mut self, ent: usize, yaw: f32, dist: f32) -> Result<bool, RunError> {
        self.set_float(ent, "ideal_yaw", yaw);
        match self.server.rules.monsters {
            Monsters::Quake | Monsters::Hexen2 => {}
            Monsters::Fteqw => return self.fte_step_direction(ent, yaw, dist),
        }
        match &mut self.vm {
            Vm::Builtin(context) => self.server.builtins.call(CHANGEYAW, context)?,
            // No step is taken outside a builtin.
            Vm::Frame { .. } => {}
        }
        let step = step(yaw, dist);
        let oldorigin = self.vector(ent, "origin");
        // H2-14.4: a Hexen II monster with `FL_SET_TRACE` writes the trace globals.
        let call = match self.game() {
            Game::Hexen2 if self.flags(ent) & FL_SET_TRACE != 0 => StepCall {
                trace: TraceGlobals::Write,
                ..StepCall::quake(Relink::Hold)
            },
            Game::Hexen2 | Game::Quake | Game::QuakeWorld => StepCall::quake(Relink::Hold),
        };
        if self.movestep(ent, step, call)? {
            let delta = self.angles(ent, "angles")[1] - self.float(ent, "ideal_yaw");
            if delta > TURN_TOLERANCE.0 && delta < TURN_TOLERANCE.1 {
                // "not turned far enough, so don't take the step"
                self.set_vector(ent, "origin", oldorigin);
            }
            self.link_and_touch(ent)?;
            return Ok(true);
        }
        self.link_and_touch(ent)?;
        Ok(false)
    }

    /// `SV_NewChaseDir` (MOVE-4).
    #[expect(
        clippy::float_cmp,
        clippy::float_cmp_const,
        reason = "spec MOVE-4.2: id compares the headings as floats"
    )]
    fn new_chase_dir(&mut self, actor: usize, enemy: usize, dist: f32) -> Result<(), RunError> {
        let ideal = self.float(actor, "ideal_yaw");
        let olddir = anglemod(int_to_float(
            float_to_int(ideal / NORTH_EAST).wrapping_mul(HEADING_STEP),
        ));
        let turnaround = anglemod(olddir - HALF_TURN);
        let way = self.vector(enemy, "origin") - self.vector(actor, "origin");
        let rule = self.server.rules.monsters;
        let (deltax, deltay) = match rule {
            Monsters::Quake | Monsters::Hexen2 => (way.x(), way.y()),
            Monsters::Fteqw => self.stance_of(actor).along(way),
        };
        // MOVE-4.1: `None` is id's DI_NODIR.
        let mut d1 = if deltax > CHASE_SLACK {
            Some(EAST)
        } else if deltax < -CHASE_SLACK {
            Some(WEST)
        } else {
            None
        };
        let mut d2 = if deltay < -CHASE_SLACK {
            Some(SOUTH)
        } else if deltay > CHASE_SLACK {
            Some(NORTH)
        } else {
            None
        };
        // MOVE-4.2: the direct route.
        if let (Some(x), Some(y)) = (d1, d2) {
            let tdir = if x == EAST {
                if y == NORTH { NORTH_EAST } else { SOUTH_EAST }
            } else if y == NORTH {
                NORTH_WEST
            } else {
                DIRECT_SOUTH_WEST
            };
            if tdir != turnaround && self.step_direction(actor, tdir, dist)? {
                return Ok(());
            }
        }
        // MOVE-4.3: the other directions, in an order one rand() decides.
        let is_further = match rule {
            Monsters::Quake | Monsters::Hexen2 => {
                float_to_int(deltay).unsigned_abs() > float_to_int(deltax).unsigned_abs()
            }
            Monsters::Fteqw => deltay.abs() > deltax.abs(),
        };
        let swap = (self.rand() & CHASE_DRAW_MASK) & 1 != 0 || is_further;
        if swap {
            (d1, d2) = (d2, d1);
        }
        for dir in [d1, d2].into_iter().flatten() {
            if dir != turnaround && self.step_direction(actor, dir, dist)? {
                return Ok(());
            }
        }
        // MOVE-4.4: no direct path, so another direction. id tests `olddir != DI_NODIR` and
        // `turnaround != DI_NODIR`, which always hold: anglemod is never -1.
        if self.step_direction(actor, olddir, dist)? {
            return Ok(());
        }
        let headings = [
            EAST, NORTH_EAST, NORTH, NORTH_WEST, WEST, SOUTH_WEST, SOUTH, SOUTH_EAST,
        ];
        let order: Vec<f32> = if self.rand() & 1 != 0 {
            headings.to_vec()
        } else {
            headings.iter().rev().copied().collect()
        };
        for tdir in order {
            if tdir != turnaround && self.step_direction(actor, tdir, dist)? {
                return Ok(());
            }
        }
        if self.step_direction(actor, turnaround, dist)? {
            return Ok(());
        }
        // MOVE-4.5: "can't move".
        self.set_float(actor, "ideal_yaw", olddir);
        let has_ground = match rule {
            Monsters::Quake | Monsters::Hexen2 => self.bottom(actor)?,
            Monsters::Fteqw => self.fte_bottom(actor, self.stance_of(actor).up())?,
        };
        if !has_ground {
            let flags = self.flags(actor) | FL_PARTIALGROUND;
            self.set_flags(actor, flags);
        }
        Ok(())
    }

    /// `SV_CloseEnough` (MOVE-5.2).
    fn close_enough(&self, ent: usize, goal: usize, dist: f32) -> bool {
        let (gmin, gmax) = (self.vector(goal, "absmin"), self.vector(goal, "absmax"));
        let (emin, emax) = (self.vector(ent, "absmin"), self.vector(ent, "absmax"));
        Axis::ALL
            .iter()
            .all(|&axis| gmin[axis] <= emax[axis] + dist && gmax[axis] >= emin[axis] - dist)
    }

    /// `SV_MoveToGoal`, builtin `movetogoal` (MOVE-5, H2-14.5).
    pub(crate) fn move_to_goal(&mut self) -> Result<(), RunError> {
        let ent = self.self_edict();
        let goal = self.entity(ent, "goalentity");
        let dist = self.vm.parm_float(PARM0);
        let rule = self.server.rules.monsters;
        match rule {
            Monsters::Quake | Monsters::Fteqw => {}
            Monsters::Hexen2 => self.set_global_vector("trace_plane_normal", Vec3::ZERO),
        }
        if self.flags(ent) & (FL_ONGROUND | FL_FLY | FL_SWIM) == 0 {
            return match rule {
                Monsters::Quake | Monsters::Hexen2 => self.set_return(0.0),
                Monsters::Fteqw => Ok(()),
            };
        }
        // "if the next step hits the enemy, return immediately"
        if self.entity(ent, "enemy") != 0 && self.close_enough(ent, goal, dist) {
            return match rule {
                Monsters::Hexen2 => self.set_return(0.0),
                Monsters::Quake | Monsters::Fteqw => Ok(()),
            };
        }
        // "bump around..."
        let ideal = self.float(ent, "ideal_yaw");
        match rule {
            Monsters::Hexen2 => {
                if !self.step_direction(ent, ideal, dist)? {
                    self.new_chase_dir(ent, goal, dist)?;
                    return self.set_return(0.0);
                }
                if self.rand() & CHASE_DRAW_MASK == 1 {
                    self.new_chase_dir(ent, goal, dist)?;
                }
                self.set_return(1.0)
            }
            Monsters::Quake | Monsters::Fteqw => {
                if self.rand() & CHASE_DRAW_MASK == 1 || !self.step_direction(ent, ideal, dist)? {
                    self.new_chase_dir(ent, goal, dist)?;
                }
                Ok(())
            }
        }
    }

    /// `PF_walkmove` (WORLD-8.6, BUILTIN-15.1, BUILTIN-15.2); Hexen II's reads `set_trace` and
    /// does not bend toward the enemy (H2-14.6).
    pub(crate) fn walkmove(&mut self) -> Result<(), RunError> {
        let ent = self.self_edict();
        let yaw = self.vm.parm_float(PARM0);
        let dist = self.vm.parm_float(PARM1);
        let call = match self.game() {
            Game::Hexen2 => StepCall {
                relink: Relink::Link,
                enemy: Enemy::Ignore,
                trace: TraceGlobals::of(self.vm.parm_float(PARM2)),
            },
            Game::Quake | Game::QuakeWorld => StepCall::quake(Relink::Link),
        };
        if self.flags(ent) & (FL_ONGROUND | FL_FLY | FL_SWIM) == 0 {
            return self.set_return(0.0);
        }
        let old_self = self.global("self");
        let moved = self.movestep(ent, step(yaw, dist), call)?;
        self.set_return(if moved { 1.0 } else { 0.0 })?;
        self.set_global("self", old_self);
        Ok(())
    }

    /// Hexen II's `PF_movestep`, builtin `movestep(x, y, z, set_trace)` (H2-14.6): `self`
    /// stepped by the vector, not relinked, with no bend toward the enemy; the int 1 or 0.
    pub(crate) fn hexen2_movestep(&mut self) -> Result<(), RunError> {
        let ent = self.self_edict();
        let step = Vec3::from([PARM0, PARM1, PARM2].map(|parm| self.vm.parm_float(parm)));
        let call = StepCall {
            relink: Relink::Hold,
            enemy: Enemy::Ignore,
            trace: TraceGlobals::of(self.vm.parm_float(PARM3)),
        };
        let old_self = self.global("self");
        let moved = self.movestep(ent, step, call)?;
        self.set_return_int(i32::from(moved))?;
        self.set_global("self", old_self);
        Ok(())
    }
}

/// `(cos(y)*dist, sin(y)*dist, 0)` with `y = yaw*M_PI*2 / 360` in `double` stored in `float`
/// (MOVE-3.1).
fn step(yaw: f32, dist: f32) -> Vec3 {
    let y = f64::from(double_to_float(
        f64::from(yaw) * core::f64::consts::PI * 2.0 / FULL_TURN,
    ));
    let d = f64::from(dist);
    Vec3::new(
        double_to_float(y.cos() * d),
        double_to_float(y.sin() * d),
        0.0,
    )
}

/// `fraction == 1`.
#[expect(
    clippy::float_cmp,
    reason = "spec MOVE-1.2: id tests trace.fraction == 1.0"
)]
fn is_whole(fraction: f32) -> bool {
    fraction == 1.0
}
