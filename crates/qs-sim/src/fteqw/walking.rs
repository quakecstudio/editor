// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_move.c, World_CheckBottom, World_movestep, World_GetEntGravityAxis, World_changeyaw, World_StepDirection, World_NewChaseDir, World_CloseEnough, World_MoveToGoal

//! How a monster walks in FTEQW (FTEBI-22.5 to 22.9). `crate::monster_move` is id's, which this
//! differs from in three things: a monster can fall any way, a step is as high as the server says,
//! and a swimmer that would leave the water tries again without its climb.

use qc_builtins::fte::vectors::{Axes, turn};
use qc_builtins::math::anglemod;
use qc_progs::Game;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::{Axis, Vec3};

use super::contents::Contents;
use super::trace::Impact;
use super::world::MoveFlags;
use crate::collision::whole;
use crate::server::{FL_ONGROUND, ServerCall};
use crate::{HALF, POINT};

const FL_FLY: i32 = 1;
const FL_SWIM: i32 = 1 << 1;
const FL_PARTIAL_GROUND: i32 = 1 << 10;
/// Hexen II's `FLH2_HUNTFACE` and `FLH2_NOZ`: a thing that flies or swims steps as a walker does.
const FL_HUNT_FACE: i32 = 1 << 16;
const FL_NO_CLIMB: i32 = 1 << 17;

/// A monster that flies this far above its enemy goes down as it goes on, and one that is not this
/// far above it goes up.
const TOO_HIGH: f32 = 40.0;
const TOO_LOW: f32 = 30.0;
/// How far it does so in a step.
const CLIMB: f32 = 8.0;
/// A monster that has more than this to turn yet, either way, does not take the step.
const FACING: f32 = 45.0;
const FACING_BACK: f32 = 315.0;
/// How far off an enemy is along an axis before the way there is along it.
const SLACK: f32 = 10.0;

const EAST: f32 = 0.0;
const NORTH: f32 = 90.0;
const WEST: f32 = 180.0;
const SOUTH: f32 = 270.0;
const EIGHTH_TURN: f32 = 45.0;
const NORTH_WEST: f32 = 135.0;
/// "215" and not 225, as id has it.
const SOUTH_WEST: f32 = 215.0;
const SOUTH_EAST: f32 = 315.0;
const HALF_TURN: f32 = 180.0;
const TURN: f64 = 360.0;
/// The eight ways that a monster can head.
const HEADINGS: u8 = 8;
/// The bits of a draw that a monster turns by.
const DRAW: u32 = 3;

/// What a step does beside moving.
#[derive(Clone, Copy, Debug)]
pub(super) struct Gait {
    /// `relink`: the monster is linked where it comes to, and touches what is there.
    pub(super) links: bool,
    /// Not `noenemy`: a monster that flies climbs or sinks to its enemy.
    pub(super) follows: bool,
    /// `set_move_trace`: the program's trace globals say how the step ended.
    pub(super) tells: bool,
}

impl Gait {
    /// `walkmove`'s.
    pub(super) const WALK: Self = Self {
        links: true,
        follows: true,
        tells: false,
    };
    /// `movetogoal`'s.
    const CHASE: Self = Self {
        links: false,
        ..Self::WALK
    };
    /// Hexen II's `movestep`'s.
    pub(super) const BLIND: Self = Self {
        links: false,
        follows: false,
        tells: false,
    };
}

/// The way an entity stands: which way up it is, and the two ways it walks.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stance([Vec3; 3]);

impl Stance {
    const fn up(self) -> Vec3 {
        let [_, _, up] = self.0;
        up
    }

    /// `dist` along the ground towards `yaw`.
    pub(super) fn towards(self, yaw: f32, dist: f32) -> Vec3 {
        let [ahead, left, _] = self.0;
        let yaw = f64::from(double_to_float(
            f64::from(yaw) * core::f64::consts::PI * 2.0 / TURN,
        ));
        let along = double_to_float(yaw.cos() * f64::from(dist));
        let across = double_to_float(yaw.sin() * f64::from(dist));
        (ahead * along).scaled_add(across, left)
    }
}

/// A step that a monster is to take.
#[derive(Clone, Copy, Debug)]
pub(super) struct Step {
    pub(super) by: Vec3,
    pub(super) stance: Stance,
    pub(super) gait: Gait,
}

/// The faces of a monster's box that [`ServerCall::has_bottom`] looks at.
#[derive(Clone, Copy, Debug)]
struct Foot {
    mins: Vec3,
    maxs: Vec3,
    /// The two axes along the ground, and the one across it.
    along: [Axis; 2],
    across: Axis,
}

impl Foot {
    /// A place at `height` over one of the corners, or over the middle.
    fn at(&self, [x, y]: [f32; 2], height: f32) -> Vec3 {
        let mut place = Vec3::ZERO;
        let [a, b] = self.along;
        place[a] = x;
        place[b] = y;
        place[self.across] = height;
        place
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
    /// `World_GetEntGravityAxis`.
    pub(super) fn stance_of(&self, n: usize) -> Stance {
        let gravity = self.extra_vector(n, "gravitydir").get();
        let axes = Axes::under_gravity(gravity).unwrap_or(Axes::WORLD);
        Stance(axes.0.map(Vec3::from))
    }

    /// Whether a monster can step at all: it stands, or needs no ground.
    pub(super) fn can_step(&self, n: usize) -> bool {
        self.flags(n) & (FL_ONGROUND | FL_FLY | FL_SWIM) != 0
    }

    /// `World_CheckBottom`: whether there is ground under each corner of entity `n`, whose top is
    /// towards `up` (FTEBI-22.5).
    pub(super) fn has_bottom(&mut self, n: usize, up: Vec3) -> Result<bool, RunError> {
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
        let size = self.size_of(n);
        let mins = self.vector(n, "origin") + size.mins();
        // The top is the hull's, whatever the entity says.
        let hull = whole(self.extra(n, "hull")).unwrap_or(0);
        let bounds = self.map_hulls().map(|set| set.hull_bounds(size, hull));
        let height = bounds.map_or(Vec3::ZERO, |bounds| bounds.size());
        let foot = Foot {
            mins,
            maxs: mins + height,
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
            if !self
                .map_contents(foot.at(corner, below))?
                .meets(Contents::SOLID)
            {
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
        let mut look = |place: [f32; 2]| {
            let line = (foot.at(place, sole), POINT, POINT, foot.at(place, depth));
            Ok::<_, RunError>(self.world_move(line, flags, n)?.trace)
        };
        let middle = look(foot.middle())?;
        if middle.fraction >= 1.0 {
            return Ok(false);
        }
        // FTE takes the height of the middle, whichever way is up.
        let most = (middle.endpos.z() - sole - step * sign) / (depth - sole);
        for corner in foot.corners() {
            let trace = look(corner)?;
            if trace.fraction >= 1.0 || trace.fraction > most {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The trace of a step, which the program hears of when it asks to.
    fn step_move(
        &mut self,
        n: usize,
        from: Vec3,
        to: Vec3,
        gait: Gait,
    ) -> Result<Impact, RunError> {
        let size = self.size_of(n);
        let line = (from, size.mins(), size.maxs(), to);
        let impact = self.world_move(line, MoveFlags::NORMAL, n)?;
        if gait.tells {
            self.set_impact_globals(&impact)?;
        }
        Ok(impact)
    }

    /// Puts a monster where its step took it.
    fn arrive(&mut self, n: usize, place: Vec3, gait: Gait) -> Result<(), RunError> {
        self.set_vector(n, "origin", place);
        if gait.links {
            self.link_and_touch(n)?;
        }
        Ok(())
    }

    /// `World_movestep`: entity `n` takes a step, up or down a stair, when it can (FTEBI-22.6).
    pub(super) fn step_by(&mut self, n: usize, step: &Step) -> Result<bool, RunError> {
        let flags = self.flags(n);
        let climbs = match self.game() {
            Game::Hexen2 => flags & (FL_NO_CLIMB | FL_HUNT_FACE) == 0,
            Game::Quake | Game::QuakeWorld => true,
        };
        if flags & (FL_SWIM | FL_FLY) != 0 && climbs {
            return self.fly_by(n, step);
        }
        let Step { by, stance, gait } = *step;
        let up = stance.up();
        let height = self.step_height();
        let was = self.vector(n, "origin");
        let mut from = (was + by).scaled_add(height, up);
        let to = from.scaled_add(height * -2.0, up);
        let mut trace = self.step_move(n, from, to, gait)?.trace;
        if trace.allsolid {
            return Ok(false);
        }
        if trace.startsolid {
            from = from.scaled_add(-height, up);
            trace = self.step_move(n, from, to, gait)?.trace;
            if trace.allsolid || trace.startsolid {
                return Ok(false);
            }
        }
        let is_loose = self.flags(n) & FL_PARTIAL_GROUND != 0;
        if trace.fraction >= 1.0 {
            if is_loose {
                self.arrive(n, was + by, gait)?;
                self.set_flags(n, self.flags(n) & !FL_ONGROUND);
            }
            return Ok(is_loose);
        }
        self.set_vector(n, "origin", trace.endpos);
        if !self.has_bottom(n, up)? {
            if is_loose {
                self.arrive(n, trace.endpos, gait)?;
            } else {
                self.set_vector(n, "origin", was);
            }
            return Ok(is_loose);
        }
        if is_loose {
            self.set_flags(n, self.flags(n) & !FL_PARTIAL_GROUND);
        }
        self.set_entity(n, "groundentity", trace.ent.unwrap_or(0));
        self.arrive(n, trace.endpos, gait)?;
        Ok(true)
    }

    /// The step of a monster that flies or swims: with a climb to its enemy, then without.
    fn fly_by(&mut self, n: usize, step: &Step) -> Result<bool, RunError> {
        let Step { by, stance, gait } = *step;
        let up = stance.up();
        let swims = self.flags(n) & FL_SWIM != 0;
        let enemy = if gait.follows {
            self.entity(n, "enemy")
        } else {
            0
        };
        let origin = self.vector(n, "origin");
        let level = origin + by;
        let mut ways = vec![level];
        if enemy != 0 {
            let above = (origin - self.vector(enemy, "origin")).dot(up);
            let mut climbing = level;
            if above > TOO_HIGH {
                climbing = climbing.scaled_add(-CLIMB, up);
            }
            if above < TOO_LOW {
                climbing = climbing.scaled_add(CLIMB, up);
            }
            ways.insert(0, climbing);
        }
        for to in ways {
            let trace = self.step_move(n, origin, to, gait)?.trace;
            if trace.fraction >= 1.0 {
                if swims && !self.map_contents(trace.endpos)?.meets(Contents::FLUID) {
                    continue;
                }
                self.arrive(n, trace.endpos, gait)?;
                return Ok(true);
            }
            if enemy == 0 {
                break;
            }
        }
        Ok(false)
    }

    /// `World_changeyaw`: turns a monster towards its `ideal_yaw`; how far it has yet to turn.
    fn turn_to_ideal(&mut self, n: usize) -> f32 {
        let ideal = self.float(n, "ideal_yaw");
        let speed = self.float(n, "yaw_speed");
        let mut angles = self.angles(n, "angles");
        let gravity = self.extra_vector(n, "gravitydir").get();
        if let Some(axes) = Axes::under_gravity(gravity) {
            let (angles, yaw) = axes.change_yaw(angles, ideal, speed);
            self.set_angles(n, "angles", angles);
            return ideal - yaw;
        }
        let yaw = anglemod(angles[1]);
        #[expect(clippy::float_cmp, reason = "spec FTEBI-22.8: `if (current == ideal)`")]
        if yaw == ideal {
            return 0.0;
        }
        angles[1] = anglemod(yaw + turn(yaw, ideal, speed));
        self.set_angles(n, "angles", angles);
        ideal - angles[1]
    }

    /// `World_StepDirection`: a monster turns to `yaw`, and steps that way when it faces it
    /// (FTEBI-22.8).
    fn step_towards(&mut self, n: usize, yaw: f32, dist: f32) -> Result<bool, RunError> {
        let stance = self.stance_of(n);
        self.set_float(n, "ideal_yaw", yaw);
        let left = anglemod(self.turn_to_ideal(n));
        let was = self.vector(n, "origin");
        let step = Step {
            by: stance.towards(yaw, dist),
            stance,
            gait: Gait::CHASE,
        };
        let done = self.step_by(n, &step)?;
        if done && left > FACING && left < FACING_BACK {
            self.set_vector(n, "origin", was);
        }
        self.link_and_touch(n)?;
        Ok(done)
    }

    /// `World_NewChaseDir`: a monster looks for a way to `enemy` that it can step (FTEBI-22.9).
    #[expect(
        clippy::float_cmp,
        reason = "spec FTEBI-22.9: FTE compares the headings as floats"
    )]
    fn turn_after(&mut self, n: usize, enemy: usize, dist: f32) -> Result<(), RunError> {
        let ideal = float_to_int(self.float(n, "ideal_yaw") / EIGHTH_TURN);
        let was = anglemod(int_to_float(ideal) * EIGHTH_TURN);
        let back = anglemod(was - HALF_TURN);
        let Stance([ahead, left, _]) = self.stance_of(n);
        let way = self.vector(enemy, "origin") - self.vector(n, "origin");
        let (along, across) = (way.dot(ahead), way.dot(left));
        let heading = |by: f32, up: f32, down: f32| {
            if by > SLACK {
                Some(up)
            } else if by < -SLACK {
                Some(down)
            } else {
                None
            }
        };
        let mut first = heading(along, EAST, WEST);
        let mut second = heading(across, NORTH, SOUTH);
        if let (Some(x), Some(y)) = (first, second) {
            let straight = match (x < WEST, y < SOUTH) {
                (true, true) => EIGHTH_TURN,
                (true, false) => SOUTH_EAST,
                (false, true) => NORTH_WEST,
                (false, false) => SOUTH_WEST,
            };
            if straight != back && self.step_towards(n, straight, dist)? {
                return Ok(());
            }
        }
        if self.rand() & 1 != 0 || across.abs() > along.abs() {
            (first, second) = (second, first);
        }
        for heading in [first, second].into_iter().flatten() {
            if heading != back && self.step_towards(n, heading, dist)? {
                return Ok(());
            }
        }
        if self.step_towards(n, was, dist)? {
            return Ok(());
        }
        let mut round: Vec<f32> = (0..HEADINGS)
            .map(|eighth| f32::from(eighth) * EIGHTH_TURN)
            .collect();
        if self.rand() & 1 == 0 {
            round.reverse();
        }
        for heading in round {
            if heading != back && self.step_towards(n, heading, dist)? {
                return Ok(());
            }
        }
        if self.step_towards(n, back, dist)? {
            return Ok(());
        }
        self.set_float(n, "ideal_yaw", was);
        let up = self.stance_of(n).up();
        if !self.has_bottom(n, up)? {
            self.set_flags(n, self.flags(n) | FL_PARTIAL_GROUND);
        }
        Ok(())
    }

    /// `World_MoveToGoal`: a monster takes a step to its `goalentity` (FTEBI-22.9).
    pub(super) fn walk_to_goal(&mut self, n: usize, dist: f32) -> Result<(), RunError> {
        if !self.can_step(n) {
            return Ok(());
        }
        let goal = self.entity(n, "goalentity");
        let is_near = self
            .space(n)
            .grown(Vec3::splat(dist))
            .touches(self.space(goal));
        if self.entity(n, "enemy") != 0 && is_near {
            return Ok(());
        }
        let ideal = self.float(n, "ideal_yaw");
        if self.rand() & DRAW == 1 || !self.step_towards(n, ideal, dist)? {
            self.turn_after(n, goal, dist)?;
        }
        Ok(())
    }
}
