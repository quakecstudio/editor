// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_move.c, World_CheckBottom, World_movestep, World_GetEntGravityAxis, World_StepDirection
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_walkmove, PF_walkmovedist, PF_h2movestep

//! The step of a monster in FTEQW (FTEBI-22.5 to 22.8). It differs from id's in three things: a
//! monster can fall any way, a step is as high as `pm_stepheight` says, and a swimmer that would
//! leave the water tries again without its climb.

use qc_builtins::fte::{Axes, change_yaw};
use qc_builtins::math::anglemod;
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::{Axis, Vec3};

use super::{
    Enemy, FL_FLY, FL_HUNTFACE, FL_NOZ, FL_PARTIALGROUND, FL_SWIM, FLY_ADJUST, FLY_HIGH, FLY_LOW,
    FULL_TURN, Relink, StepCall, TURN_TOLERANCE, TraceGlobals, is_whole,
};
use crate::builtins::{PARM0, PARM1, PARM2, PARM3};
use crate::collision::contents::Contents;
use crate::collision::{Impact, MoveFlags, whole};
use crate::player::motion::STEP_HEIGHT;
use crate::server::{FL_ONGROUND, ServerCall};
use crate::{HALF, POINT};

/// `walkmove`'s count of parameters when the last says whether the program is told of the traces.
const TOLD_WALK: usize = 3;

/// The way an entity stands: the two ways it walks, and which way up it is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stance([Vec3; 3]);

impl Stance {
    /// Which way up it is.
    pub(super) const fn up(self) -> Vec3 {
        let [_, _, up] = self.0;
        up
    }

    /// How far `way` goes along each of the ways that it walks.
    pub(super) fn along(self, way: Vec3) -> (f32, f32) {
        let [ahead, left, _] = self.0;
        (way.dot(ahead), way.dot(left))
    }

    /// `dist` along the ground towards `yaw`.
    fn towards(self, yaw: f32, dist: f32) -> Vec3 {
        let [ahead, left, _] = self.0;
        let yaw = double_to_float(f64::from(yaw) * core::f64::consts::PI * 2.0 / FULL_TURN);
        let (across, along) = f64::from(yaw).sin_cos();
        let along = double_to_float(along * f64::from(dist));
        let across = double_to_float(across * f64::from(dist));
        (ahead * along).scaled_add(across, left)
    }
}

/// The face of a monster's box that is towards the ground.
#[derive(Clone, Copy, Debug)]
struct Foot {
    mins: Vec3,
    maxs: Vec3,
    /// The two axes along the ground, and the one across it.
    along: [Axis; 2],
    across: Axis,
}

impl Foot {
    /// The place at `height` over `place` on the ground.
    fn at(&self, [x, y]: [f32; 2], height: f32) -> Vec3 {
        let [a, b] = self.along;
        let mut at = Vec3::ZERO;
        at[a] = x;
        at[b] = y;
        at[self.across] = height;
        at
    }

    fn corners(&self) -> [[f32; 2]; 4] {
        let [a, b] = self.along;
        let (mins, maxs) = (self.mins, self.maxs);
        [
            [mins[a], mins[b]],
            [mins[a], maxs[b]],
            [maxs[a], mins[b]],
            [maxs[a], maxs[b]],
        ]
    }

    fn middle(&self) -> [f32; 2] {
        self.along
            .map(|axis| (self.mins[axis] + self.maxs[axis]) * HALF)
    }
}

impl ServerCall<'_, '_, '_> {
    /// `World_GetEntGravityAxis`: the way that `ent` stands (FTEBI-22.6).
    pub(super) fn stance_of(&self, ent: usize) -> Stance {
        let gravity = self.progs_vector(ent, "gravitydir").get();
        let axes = Axes::under_gravity(gravity).unwrap_or(Axes::WORLD);
        Stance(axes.directions().map(Vec3::from))
    }

    /// `movevars.stepheight`: `pm_stepheight` cut to a whole number, 18 when it is empty.
    pub(crate) fn step_height(&self) -> f32 {
        let cvars = &self.server.builtins.engine().cvars;
        if cvars.text("pm_stepheight").is_none_or(str::is_empty) {
            return STEP_HEIGHT;
        }
        let height = cvars.value("pm_stepheight").unwrap_or(STEP_HEIGHT);
        int_to_float(float_to_int(height))
    }

    /// `World_CheckBottom`: whether there is ground under each corner of `ent`, whose top is
    /// towards `up` (FTEBI-22.5).
    pub(crate) fn fte_bottom(&mut self, ent: usize, up: Vec3) -> Result<bool, RunError> {
        let [x, y, z] = up.get().map(f32::abs);
        let (along, across) = if z > x && z > y {
            ([Axis::X, Axis::Y], Axis::Z)
        } else if y > x {
            ([Axis::X, Axis::Z], Axis::Y)
        } else {
            ([Axis::Y, Axis::Z], Axis::X)
        };
        let is_up = up[across] > 0.0;
        let sign = if is_up { 1.0 } else { -1.0 };
        let size = self.vector(ent, "maxs") - self.vector(ent, "mins");
        // The box ends where the map's hull does, whatever the entity says.
        let hull = whole(self.progs_float(ent, "hull")).unwrap_or(0);
        let mins = self.vector(ent, "origin") + self.vector(ent, "mins");
        let foot = Foot {
            mins,
            maxs: mins + self.server.collision.hull_extent(size, hull),
            along,
            across,
        };
        let sole = if is_up {
            mins[across]
        } else {
            foot.maxs[across]
        };
        let below = if is_up { sole - sign } else { sole };
        let mut all_solid = true;
        for corner in foot.corners() {
            let contents = self.server.collision.map_contents(foot.at(corner, below));
            let contents = contents.map_err(|error| self.error(error))?;
            if !contents.meets(Contents::SOLID) {
                all_solid = false;
                break;
            }
        }
        if all_solid {
            return Ok(true);
        }
        let step = self.step_height();
        let depth = sole - 2.0 * step * sign;
        let flags = MoveFlags::NO_MONSTERS.with(MoveFlags::IGNORE_HULL);
        let look = |place: [f32; 2]| {
            let line = (foot.at(place, sole), POINT, POINT, foot.at(place, depth));
            Ok::<_, RunError>(self.world_move(line, flags, ent)?.trace)
        };
        let middle = look(foot.middle())?;
        if is_whole(middle.fraction) {
            return Ok(false);
        }
        // FTE takes the height of the middle, whichever way is up.
        let most = (middle.endpos.z() - sole - step * sign) / (depth - sole);
        for corner in foot.corners() {
            let trace = look(corner)?;
            if is_whole(trace.fraction) || trace.fraction > most {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `World_Move` for a step, which the program hears of when `globals` says so.
    fn fte_step_trace(
        &mut self,
        ent: usize,
        (from, to): (Vec3, Vec3),
        globals: TraceGlobals,
    ) -> Result<Impact, RunError> {
        let (mins, maxs) = (self.vector(ent, "mins"), self.vector(ent, "maxs"));
        let impact = self.world_move((from, mins, maxs, to), MoveFlags::NORMAL, ent)?;
        match globals {
            TraceGlobals::Write => self.set_impact_globals(&impact),
            TraceGlobals::Keep => {}
        }
        Ok(impact)
    }

    /// `World_movestep`: `ent` takes a step, up or down a stair, when it can (FTEBI-22.6).
    fn fte_movestep(&mut self, ent: usize, step: Vec3, call: StepCall) -> Result<bool, RunError> {
        let flags = self.flags(ent);
        let flies = flags & (FL_SWIM | FL_FLY) != 0
            && match self.game() {
                Game::Hexen2 => flags & (FL_NOZ | FL_HUNTFACE) == 0,
                Game::Quake | Game::QuakeWorld => true,
            };
        if flies {
            return self.fte_fly_step(ent, step, call);
        }
        let up = self.stance_of(ent).up();
        let height = self.step_height();
        let was = self.vector(ent, "origin");
        let mut from = (was + step).scaled_add(height, up);
        let to = from.scaled_add(height * -2.0, up);
        let mut trace = self.fte_step_trace(ent, (from, to), call.trace)?.trace;
        if trace.allsolid {
            return Ok(false);
        }
        if trace.startsolid {
            from = from.scaled_add(-height, up);
            trace = self.fte_step_trace(ent, (from, to), call.trace)?.trace;
            if trace.allsolid || trace.startsolid {
                return Ok(false);
            }
        }
        let is_loose = flags & FL_PARTIALGROUND != 0;
        if is_whole(trace.fraction) {
            if is_loose {
                self.step_to(ent, was + step, call.relink)?;
                let flags = self.flags(ent) & !FL_ONGROUND;
                self.set_flags(ent, flags);
            }
            return Ok(is_loose);
        }
        self.set_vector(ent, "origin", trace.endpos);
        if !self.fte_bottom(ent, up)? {
            if is_loose {
                self.step_to(ent, trace.endpos, call.relink)?;
            } else {
                self.set_vector(ent, "origin", was);
            }
            return Ok(is_loose);
        }
        if is_loose {
            self.set_flags(ent, flags & !FL_PARTIALGROUND);
        }
        self.set_entity(ent, "groundentity", trace.ent.unwrap_or(0));
        self.step_to(ent, trace.endpos, call.relink)?;
        Ok(true)
    }

    /// The step of a monster that flies or swims: with a climb to its enemy, then without
    /// (FTEBI-22.6).
    fn fte_fly_step(&mut self, ent: usize, step: Vec3, call: StepCall) -> Result<bool, RunError> {
        let up = self.stance_of(ent).up();
        let swims = self.flags(ent) & FL_SWIM != 0;
        let enemy = match call.enemy {
            Enemy::Bend => self.entity(ent, "enemy"),
            Enemy::Ignore => 0,
        };
        let origin = self.vector(ent, "origin");
        let level = origin + step;
        let mut climbing = level;
        if enemy != 0 {
            let above = (origin - self.vector(enemy, "origin")).dot(up);
            if above > FLY_HIGH {
                climbing = climbing.scaled_add(-FLY_ADJUST, up);
            }
            if above < FLY_LOW {
                climbing = climbing.scaled_add(FLY_ADJUST, up);
            }
        }
        for to in [climbing, level] {
            let trace = self.fte_step_trace(ent, (origin, to), call.trace)?.trace;
            if is_whole(trace.fraction) {
                let contents = self.server.collision.map_contents(trace.endpos);
                let contents = contents.map_err(|error| self.error(error))?;
                if swims && !contents.meets(Contents::FLUID) {
                    // "swim monster left water"
                    continue;
                }
                self.step_to(ent, trace.endpos, call.relink)?;
                return Ok(true);
            }
            if enemy == 0 {
                break;
            }
        }
        Ok(false)
    }

    /// `World_StepDirection`, once `ideal_yaw` is set: a monster turns to `yaw`, and steps that way
    /// when it faces it (FTEBI-22.8).
    pub(super) fn fte_step_direction(
        &mut self,
        ent: usize,
        yaw: f32,
        dist: f32,
    ) -> Result<bool, RunError> {
        let step = self.stance_of(ent).towards(yaw, dist);
        let (angles, left) = change_yaw(
            self.angles(ent, "angles"),
            self.progs_vector(ent, "gravitydir").get(),
            (yaw, self.float(ent, "yaw_speed")),
            self.server.builtins.engine().mesh_signs(),
        );
        self.set_angles(ent, "angles", angles);
        let was = self.vector(ent, "origin");
        let is_done = self.fte_movestep(ent, step, StepCall::quake(Relink::Hold))?;
        let left = anglemod(left);
        if is_done && left > TURN_TOLERANCE.0 && left < TURN_TOLERANCE.1 {
            // "not turned far enough, so don't take the step"
            self.set_vector(ent, "origin", was);
        }
        self.link_and_touch(ent)?;
        Ok(is_done)
    }

    /// `PF_walkmove`'s step of the program's own `self` (FTEBI-22.7).
    fn fte_walk(&mut self) -> Result<bool, RunError> {
        let ent = self.self_edict();
        let (yaw, dist) = (self.vm.parm_float(PARM0), self.vm.parm_float(PARM1));
        let is_told = self.argc() >= TOLD_WALK && self.vm.parm_float(PARM2) != 0.0;
        if self.flags(ent) & (FL_ONGROUND | FL_FLY | FL_SWIM) == 0 {
            return Ok(false);
        }
        let call = StepCall {
            trace: if is_told {
                TraceGlobals::Write
            } else {
                TraceGlobals::Keep
            },
            ..StepCall::quake(Relink::Link)
        };
        let old_self = self.global("self");
        let step = self.stance_of(ent).towards(yaw, dist);
        let moved = self.fte_movestep(ent, step, call)?;
        self.set_global("self", old_self);
        Ok(moved)
    }

    /// `PF_walkmove`.
    pub(crate) fn fte_walkmove(&mut self) -> Result<(), RunError> {
        let moved = self.fte_walk()?;
        self.set_return(f32::from(u8::from(moved)))
    }

    /// `PF_walkmovedist`: how far the step went.
    pub(crate) fn walkmovedist(&mut self) -> Result<(), RunError> {
        let ent = self.self_edict();
        let from = self.vector(ent, "origin");
        self.fte_walk()?;
        let gone = self.vector(ent, "origin") - from;
        self.set_return(gone.length())
    }

    /// `PF_h2movestep`: a step by a vector, which neither bends to the enemy nor links.
    pub(crate) fn fte_h2movestep(&mut self) -> Result<(), RunError> {
        let ent = self.self_edict();
        let step = Vec3::from([PARM0, PARM1, PARM2].map(|parm| self.vm.parm_float(parm)));
        let call = StepCall {
            relink: Relink::Hold,
            enemy: Enemy::Ignore,
            trace: TraceGlobals::of(self.vm.parm_float(PARM3)),
        };
        let old_self: Slot = self.global("self");
        let moved = self.fte_movestep(ent, step, call)?;
        self.set_return_int(i32::from(moved))?;
        self.set_global("self", old_self);
        Ok(())
    }
}
