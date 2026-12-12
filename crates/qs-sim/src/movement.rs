// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_move.c, SV_CheckBottom, SV_movestep, SV_StepDirection, SV_FixCheckBottom, SV_NewChaseDir, SV_CloseEnough, SV_MoveToGoal
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_walkmove
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_move.c, SV_CheckBottom, set_move_trace, SV_movestep, SV_StepDirection, SV_MoveToGoal
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_cmds.c, PF_walkmove, PF_movestep

//! Monster movement (`docs/spec/engine/move.md`): whether the ground is under a box, one
//! step, a step in a direction, choosing a new one, and moving toward a goal.

use qc_builtins::math::anglemod;
use qc_progs::Game;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{Builtins as _, RunError};

use crate::ZERO;
use crate::builtins::{FL_ONGROUND, PARM0, PARM1, PARM2, PARM3, SimCall, Vm};
use crate::collision::{CONTENTS_EMPTY, CONTENTS_SOLID, MoveKind, Trace};

/// `STEPSIZE` (MOVE-1.3, MOVE-2.2).
const STEPSIZE: f32 = 18.0;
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

impl SimCall<'_, '_, '_> {
    /// A point trace for `SV_CheckBottom`, with Hexen II's `hull` 0 (H2-14.1).
    fn point(&mut self, (from, to): ([f32; 3], [f32; 3]), ent: usize) -> Result<Trace, RunError> {
        self.hull_cleared(ent, |call| {
            call.trace((from, ZERO, ZERO, to), MoveKind::NoMonsters, ent)
        })
    }

    /// A trace of `SV_movestep`, which writes the trace globals when `globals` says to,
    /// `set_move_trace` (H2-14.3).
    fn step_trace(
        &mut self,
        line: ([f32; 3], [f32; 3], [f32; 3], [f32; 3]),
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
    fn step_to(&mut self, ent: usize, origin: [f32; 3], relink: Relink) -> Result<(), RunError> {
        self.set_vector(ent, "origin", origin);
        if relink == Relink::Link {
            self.link(ent, true)?;
        }
        Ok(())
    }

    /// `SV_CheckBottom` (MOVE-1).
    pub(crate) fn bottom(&mut self, ent: usize) -> Result<bool, RunError> {
        let origin = self.vector(ent, "origin");
        let mins = add(origin, self.vector(ent, "mins"));
        let maxs = add(origin, self.vector(ent, "maxs"));
        let corners = [
            (mins[0], mins[1]),
            (mins[0], maxs[1]),
            (maxs[0], mins[1]),
            (maxs[0], maxs[1]),
        ];
        // MOVE-1.1
        let mut all_solid = true;
        for (x, y) in corners {
            let contents = self.point_contents([x, y, mins[2] - 1.0])?;
            if contents != CONTENTS_SOLID {
                all_solid = false;
                break;
            }
        }
        if all_solid {
            return Ok(true);
        }
        // MOVE-1.2
        let middle = [(mins[0] + maxs[0]) * 0.5, (mins[1] + maxs[1]) * 0.5];
        let top = mins[2];
        let floor = top - 2.0 * STEPSIZE;
        let centre = self.point(
            ([middle[0], middle[1], top], [middle[0], middle[1], floor]),
            ent,
        )?;
        if is_whole(centre.fraction) {
            return Ok(false);
        }
        let mid = centre.endpos[2];
        // MOVE-1.3
        for (x, y) in corners {
            let trace = self.point(([x, y, top], [x, y, floor]), ent)?;
            if is_whole(trace.fraction) || mid - trace.endpos[2] > STEPSIZE {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `SV_movestep` (MOVE-2, H2-14.2).
    fn movestep(&mut self, ent: usize, step: [f32; 3], call: StepCall) -> Result<bool, RunError> {
        let oldorg = self.vector(ent, "origin");
        let mins = self.vector(ent, "mins");
        let maxs = self.vector(ent, "maxs");
        let flags = self.flags(ent);
        let hexen2 = match self.game() {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        // MOVE-2.1: flying and swimming monsters do not step up; H2-14.2: in Hexen II, unless
        // they hunt the face or keep their height.
        if flags & (FL_SWIM | FL_FLY) != 0 {
            if !hexen2 {
                return self.fly_step(ent, step, call.relink);
            }
            if flags & (FL_HUNTFACE | FL_NOZ) == 0 {
                return self.hexen2_fly_step(ent, step, call);
            }
        }
        // MOVE-2.2: push down from a step height above the wished position.
        let mut neworg = add(oldorg, step);
        neworg[2] += STEPSIZE;
        let mut end = neworg;
        end[2] -= STEPSIZE * 2.0;
        let mut trace = self.step_trace((neworg, mins, maxs, end), ent, call.trace)?;
        if trace.allsolid {
            return Ok(false);
        }
        if trace.startsolid {
            neworg[2] -= STEPSIZE;
            trace = self.step_trace((neworg, mins, maxs, end), ent, call.trace)?;
            if trace.allsolid || trace.startsolid {
                return Ok(false);
            }
        }
        // MOVE-2.3
        if is_whole(trace.fraction) {
            if flags & FL_PARTIALGROUND != 0 {
                // "if monster had the ground pulled out, go ahead and fall"
                self.step_to(ent, add(oldorg, step), call.relink)?;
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
                    self.link(ent, true)?;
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
            self.link(ent, true)?;
        }
        Ok(true)
    }

    /// Quake's step of a flying or swimming monster (MOVE-2.1).
    fn fly_step(&mut self, ent: usize, step: [f32; 3], relink: Relink) -> Result<bool, RunError> {
        let mins = self.vector(ent, "mins");
        let maxs = self.vector(ent, "maxs");
        let flags = self.flags(ent);
        let enemy = self.entity(ent, "enemy");
        for attempt in 0..2 {
            let origin = self.vector(ent, "origin");
            let mut neworg = add(origin, step);
            if attempt == 0 && enemy != 0 {
                let dz = origin[2] - self.vector(enemy, "origin")[2];
                if dz > FLY_HIGH {
                    neworg[2] -= FLY_ADJUST;
                }
                if dz < FLY_LOW {
                    neworg[2] += FLY_ADJUST;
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
        step: [f32; 3],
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
            let mut neworg = add(origin, step);
            if attempt == 0 && enemy != 0 {
                let dz = origin[2] - self.vector(enemy, "origin")[2];
                if dz > FLY_HIGH {
                    neworg[2] -= FLY_ADJUST;
                } else if dz < FLY_LOW {
                    neworg[2] += FLY_ADJUST;
                }
            }
            let trace = if flags & FL_SWIM != 0 && self.point_contents(neworg)? == CONTENTS_EMPTY {
                // "Would end up out of water, don't do z move"
                neworg[2] = origin[2];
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
        match &mut self.context {
            Vm::Builtin(context) => self.sim.mock.call(CHANGEYAW, context)?,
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
            let delta = self.vector(ent, "angles")[1] - self.float(ent, "ideal_yaw");
            if delta > TURN_TOLERANCE.0 && delta < TURN_TOLERANCE.1 {
                // "not turned far enough, so don't take the step"
                self.set_vector(ent, "origin", oldorigin);
            }
            self.link(ent, true)?;
            return Ok(true);
        }
        self.link(ent, true)?;
        Ok(false)
    }

    /// `SV_NewChaseDir` (MOVE-4).
    #[expect(
        clippy::float_cmp,
        reason = "spec MOVE-4.2: id compares the headings as floats"
    )]
    fn new_chase_dir(&mut self, actor: usize, enemy: usize, dist: f32) -> Result<(), RunError> {
        let ideal = self.float(actor, "ideal_yaw");
        let olddir = anglemod(int_to_float(float_to_int(ideal / 45.0).wrapping_mul(45)));
        let turnaround = anglemod(olddir - 180.0);
        let [ex, ey, _] = self.vector(enemy, "origin");
        let [ax, ay, _] = self.vector(actor, "origin");
        let (deltax, deltay) = (ex - ax, ey - ay);
        // MOVE-4.1: `None` is id's DI_NODIR.
        let mut d1 = if deltax > CHASE_SLACK {
            Some(0.0)
        } else if deltax < -CHASE_SLACK {
            Some(180.0)
        } else {
            None
        };
        let mut d2 = if deltay < -CHASE_SLACK {
            Some(270.0)
        } else if deltay > CHASE_SLACK {
            Some(90.0)
        } else {
            None
        };
        // MOVE-4.2: the direct route.
        if let (Some(x), Some(y)) = (d1, d2) {
            let tdir = if x == 0.0 {
                if y == 90.0 { 45.0 } else { 315.0 }
            } else if y == 90.0 {
                135.0
            } else {
                215.0
            };
            if tdir != turnaround && self.step_direction(actor, tdir, dist)? {
                return Ok(());
            }
        }
        // MOVE-4.3: the other directions, in an order one rand() decides.
        let swap = (self.rand() & 3) & 1 != 0
            || float_to_int(deltay).unsigned_abs() > float_to_int(deltax).unsigned_abs();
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
        let headings: [f32; 8] = [0.0, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0];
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
        if !self.bottom(actor)? {
            let flags = self.flags(actor) | FL_PARTIALGROUND;
            self.set_flags(actor, flags);
        }
        Ok(())
    }

    /// `SV_CloseEnough` (MOVE-5.2).
    fn close_enough(&self, ent: usize, goal: usize, dist: f32) -> bool {
        let (gmin, gmax) = (self.vector(goal, "absmin"), self.vector(goal, "absmax"));
        let (emin, emax) = (self.vector(ent, "absmin"), self.vector(ent, "absmax"));
        gmin.iter()
            .zip(gmax)
            .zip(emin.iter().zip(emax))
            .all(|((&gn, gx), (&en, ex))| gn <= ex + dist && gx >= en - dist)
    }

    /// `SV_MoveToGoal`, builtin `movetogoal` (MOVE-5, H2-14.5).
    pub(crate) fn move_to_goal(&mut self) -> Result<(), RunError> {
        let ent = self.self_edict();
        let goal = self.entity(ent, "goalentity");
        let dist = self.context.parm_float(PARM0);
        let hexen2 = match self.game() {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        if hexen2 {
            self.set_global_vector("trace_plane_normal", ZERO);
        }
        if self.flags(ent) & (FL_ONGROUND | FL_FLY | FL_SWIM) == 0 {
            return self.set_return(0.0);
        }
        // "if the next step hits the enemy, return immediately"
        if self.entity(ent, "enemy") != 0 && self.close_enough(ent, goal, dist) {
            return if hexen2 { self.set_return(0.0) } else { Ok(()) };
        }
        // "bump around..."
        let ideal = self.float(ent, "ideal_yaw");
        if hexen2 {
            if !self.step_direction(ent, ideal, dist)? {
                self.new_chase_dir(ent, goal, dist)?;
                return self.set_return(0.0);
            }
            if self.rand() & CHASE_DRAW_MASK == 1 {
                self.new_chase_dir(ent, goal, dist)?;
            }
            return self.set_return(1.0);
        }
        if self.rand() & CHASE_DRAW_MASK == 1 || !self.step_direction(ent, ideal, dist)? {
            self.new_chase_dir(ent, goal, dist)?;
        }
        Ok(())
    }

    /// `PF_walkmove` (WORLD-8.6, BUILTIN-15.1, BUILTIN-15.2); Hexen II's reads `set_trace` and
    /// does not bend toward the enemy (H2-14.6).
    pub(crate) fn walkmove(&mut self) -> Result<(), RunError> {
        let ent = self.self_edict();
        let yaw = self.context.parm_float(PARM0);
        let dist = self.context.parm_float(PARM1);
        let call = match self.game() {
            Game::Hexen2 => StepCall {
                relink: Relink::Link,
                enemy: Enemy::Ignore,
                trace: TraceGlobals::of(self.context.parm_float(PARM2)),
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
        let step = [PARM0, PARM1, PARM2].map(|parm| self.context.parm_float(parm));
        let call = StepCall {
            relink: Relink::Hold,
            enemy: Enemy::Ignore,
            trace: TraceGlobals::of(self.context.parm_float(PARM3)),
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
fn step(yaw: f32, dist: f32) -> [f32; 3] {
    let y = f64::from(double_to_float(
        f64::from(yaw) * core::f64::consts::PI * 2.0 / 360.0,
    ));
    let d = f64::from(dist);
    [
        double_to_float(y.cos() * d),
        double_to_float(y.sin() * d),
        0.0,
    ]
}

/// `fraction == 1`.
#[expect(
    clippy::float_cmp,
    reason = "spec MOVE-1.2: id tests trace.fraction == 1.0"
)]
fn is_whole(fraction: f32) -> bool {
    fraction == 1.0
}

fn add([a, b, c]: [f32; 3], [x, y, z]: [f32; 3]) -> [f32; 3] {
    [a + x, b + y, c + z]
}
