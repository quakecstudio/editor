// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_phys.c, WPhys_CheckStuck, WPhys_CheckWater, WPhys_WallFriction, WPhys_WalkMove
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_UserFriction, SV_AirMove, SV_WaterMove, SV_LadderMove, SV_ClientThink

//! How FTEQW moves a player as NetQuake does, in the server's own frame (FTEBI-21.34 to 21.39).
//! What it moves by QuakeWorld's rules is in [`super::pmove`].

use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::{Bounds, DVec3, Vec3};

use super::contents::Contents;
use super::world::MoveFlags;
use crate::clients::{ClientId, SlotKind};
use crate::physics::{BLOCKED_WALL, FLOOR_NORMAL, MoveType, is_nan};
use crate::player::{
    EDGE_AHEAD, EDGE_DEPTH, FL_WATERJUMP, MODEL_PITCH, MODEL_ROLL, PUNCH_FADE, SINK, STEP_PROGRESS,
    SWIM_SCALE, UserCmd, WALL_FACING, WATER_TO_WAIST, angle_vectors,
};
use crate::server::{FL_ONGROUND, ServerCall};
use crate::settings::Setting;
use crate::{HALF, POINT};

/// `PMF_LADDER`: the bit of `pmove_flags` of a player on a ladder.
pub(super) const PMF_LADDER: i32 = 1 << 1;
/// How far in front of a player a ladder has a wall.
pub(super) const LADDER_REACH: f32 = 24.0;
/// How far past the height of a step a player is pushed down.
const STEP_EPSILON: f64 = 1.0 / 32.0;

/// How deep a player stands in a liquid, and in which.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Depth {
    /// `waterlevel`: to its feet, its waist or its eyes.
    pub(super) level: f32,
    /// The contents that its feet are in.
    pub(super) contents: Contents,
}

/// What a walk is undone to.
#[derive(Clone, Copy)]
struct Walked {
    origin: Vec3,
    velocity: Vec3,
    flags: i32,
    ground: i32,
}

impl ServerCall<'_, '_, '_> {
    /// `WPhys_CheckStuck` (FTEBI-21.34): a player that is stuck goes back to where it last was
    /// not, or else to the first place near it that is free.
    pub(super) fn free_player(&mut self, n: usize) -> Result<(), RunError> {
        let origin = self.vector(n, "origin");
        if self.stuck_in(n)?.is_none() {
            self.set_vector(n, "oldorigin", origin);
            return Ok(());
        }
        let nearby = (0..float_to_int(self.step_height())).flat_map(|z| {
            (-1..=1)
                .flat_map(move |x| (-1..=1).map(move |y| Vec3::from([x, y, z].map(int_to_float))))
        });
        let places = core::iter::once(self.vector(n, "oldorigin"))
            .chain(nearby.map(|offset| origin + offset));
        for place in places {
            self.set_vector(n, "origin", place);
            if self.stuck_in(n)?.is_none() {
                return self.link_and_touch(n);
            }
        }
        self.set_vector(n, "origin", origin);
        Ok(())
    }

    /// Whether `pmove_flags` has entity `n` on a ladder.
    fn is_on_ladder(&self, n: usize) -> bool {
        float_to_int(self.extra(n, "pmove_flags")) & PMF_LADDER != 0
    }

    /// `WPhys_CheckWater` (FTEBI-21.35): sets how deep a player is in a liquid, and whether it is
    /// on a ladder.
    fn wade(&mut self, n: usize) -> Result<(), RunError> {
        let origin = self.vector(n, "origin");
        let size = self.size_of(n);
        let here = (origin, size.mins(), size.maxs(), origin);
        let ladder = self
            .world_move_past(here, MoveFlags::NORMAL, n, Contents::ALL)?
            .contents
            .meets(Contents::LADDER)
            && {
                let yaw = self.angles(n, "angles")[1];
                let yaw = f64::from(yaw).to_radians();
                let ahead = Vec3::new(double_to_float(yaw.cos()), double_to_float(yaw.sin()), 0.0);
                let end = origin.scaled_add(LADDER_REACH, ahead);
                let line = (origin, size.mins(), size.maxs(), end);
                self.world_move(line, MoveFlags::NORMAL, n)?.trace.fraction < 1.0
            };
        let flags = float_to_int(self.extra(n, "pmove_flags"));
        let flags = if ladder {
            flags | PMF_LADDER
        } else {
            flags & !PMF_LADDER
        };
        self.set_extra(n, "pmove_flags", int_to_float(flags));
        let eyes = origin.z() + self.vector(n, "view_ofs").z();
        let depth = Depth::of(origin, size, eyes, |point| self.all_contents(point))?;
        self.set_float(n, "waterlevel", depth.level);
        self.set_float(n, "watertype", depth.contents.fluid().to_float());
        Ok(())
    }

    /// The move of a player that walks (FTEBI-21.36).
    pub(super) fn move_walker(&mut self, n: usize) -> Result<(), RunError> {
        self.wade(n)?;
        if self.float(n, "waterlevel") < WATER_TO_WAIST
            && self.flags(n) & FL_WATERJUMP == 0
            && !self.is_on_ladder(n)
        {
            self.fall(n);
        }
        self.free_player(n)?;
        self.walk(n)
    }

    /// `WPhys_WallFriction` (FTEBI-21.37): a player that looks at the wall it runs into is slowed.
    fn rub(&mut self, n: usize, normal: Vec3) {
        let (forward, _, _) = angle_vectors(self.angles(n, "v_angle"));
        let facing = normal.dot(forward) + WALL_FACING;
        if facing >= 0.0 || is_nan(facing) {
            return;
        }
        let velocity = self.vector(n, "velocity");
        let side = velocity - normal * normal.dot(velocity);
        let slowed = side * (1.0 + facing);
        self.set_vector(n, "velocity", slowed.with_z(velocity.z()));
    }

    fn walked(&self, n: usize) -> Walked {
        Walked {
            origin: self.vector(n, "origin"),
            velocity: self.vector(n, "velocity"),
            flags: self.flags(n),
            ground: self.entity_raw(n, "groundentity"),
        }
    }

    fn walk_back(&mut self, n: usize, to: Walked) {
        self.set_vector(n, "origin", to.origin);
        self.set_vector(n, "velocity", to.velocity);
        self.set_flags(n, to.flags);
        self.set_entity_raw(n, "groundentity", to.ground);
    }

    /// `WPhys_WalkMove`: a player slides along what it meets, up steps and down them
    /// (FTEBI-21.37).
    pub(super) fn walk(&mut self, n: usize) -> Result<(), RunError> {
        let frametime = self.server.fteqw.frametime;
        let time = double_to_float(frametime);
        let down = self.gravity_way(n);
        self.bound_velocity(n);
        let stood = self.flags(n) & FL_ONGROUND != 0;
        self.set_flags(n, self.flags(n) & !FL_ONGROUND);
        let start = self.walked(n);
        let (blocked, _) = self.slide(n, time)?;
        self.bound_velocity(n);
        let slid = self.walked(n);
        if slid.flags & FL_WATERJUMP != 0 {
            return Ok(());
        }
        let falling = down.dot(start.velocity);
        if blocked & BLOCKED_WALL != 0 {
            if start.velocity.x().abs() < STEP_PROGRESS && start.velocity.y().abs() < STEP_PROGRESS
            {
                return Ok(());
            }
            match self.movetype(n) {
                MoveType::Fly | MoveType::FlyWorldOnly => {}
                MoveType::Walk => {
                    let steps_in_air = self.setting_named("pm_airstep", 0.0) != 0.0;
                    if !steps_in_air && !stood && self.float(n, "waterlevel") == 0.0 {
                        return Ok(());
                    }
                }
                _ => return Ok(()),
            }
            self.set_vector(n, "origin", start.origin);
            self.set_vector(n, "velocity", start.velocity);
            self.push_fteqw(n, down * -self.step_height())?;
            let velocity = self.vector(n, "velocity");
            self.set_vector(
                n,
                "velocity",
                velocity.scaled_add(-down.dot(velocity), down),
            );
            let (blocked, wall) = self.slide(n, time)?;
            let velocity = self.vector(n, "velocity");
            self.set_vector(n, "velocity", velocity.scaled_add(falling, down));
            self.bound_velocity(n);
            let gained = self.vector(n, "origin") - slid.origin;
            if blocked != 0 && gained.x().abs() < STEP_PROGRESS && gained.y().abs() < STEP_PROGRESS
            {
                self.walk_back(n, slid);
                return Ok(());
            }
            if let Some(wall) = wall
                && blocked & BLOCKED_WALL != 0
                && self.setting_named("sv_wallfriction", 1.0) != 0.0
            {
                self.rub(n, wall.trace.plane.normal);
            }
        } else if !self.is_on("sv_gameplayfix_stepdown")
            || !stood
            || -falling > 0.0
            || self.flags(n) & FL_ONGROUND != 0
            || self.float(n, "waterlevel") >= WATER_TO_WAIST
        {
            return Ok(());
        }
        let drop = f64::from(self.step_height()) + STEP_EPSILON - f64::from(falling) * frametime;
        let trace = self
            .push_fteqw(n, (DVec3::from(down) * drop).to_f32())?
            .trace;
        if trace.fraction < 1.0 && -down.dot(trace.plane.normal) > FLOOR_NORMAL {
            // "moving away from the surface should not count as onground"
            if trace.plane.normal.dot(self.vector(n, "velocity")) <= 0.0 {
                self.stand_on(n, trace.ent.unwrap_or(0));
            }
        } else {
            self.walk_back(n, slid);
        }
        self.bound_velocity(n);
        Ok(())
    }

    /// `SV_ClientThink` (FTEBI-21.38): what the player's last command does to its velocity.
    pub(super) fn player_think(&mut self, n: usize, id: ClientId) -> Result<(), RunError> {
        let command = self.last_command(id);
        let cmd = command.cmd;
        if self.has_connection(id) {
            self.set_extra_slots(n, "movement", cmd.moves().map(Slot::from_f32));
            if self.float(n, "fixangle") == 0.0 {
                self.set_angles(n, "v_angle", cmd.angles);
            }
        }
        self.set_inputs(&command);
        let physics = self.function_named(b"SV_PlayerPhysics");
        if physics != 0 {
            self.set_time(self.clock());
            let value = self.value_of(n);
            self.set_global("self", Slot::from_i32(value));
            return self.run(physics);
        }
        let movetype = self.movetype(n);
        if movetype == MoveType::None {
            return Ok(());
        }
        let frametime = self.server.fteqw.frametime;
        self.fade_punch(n, frametime);
        if self.float(n, "health") <= 0.0 {
            return Ok(());
        }
        self.lean(n);
        if self.flags(n) & FL_WATERJUMP != 0 {
            self.water_jump(n, self.server.fteqw.time);
            return Ok(());
        }
        let flies = match self.game() {
            Game::Hexen2 => movetype == MoveType::Fly,
            Game::Quake | Game::QuakeWorld => false,
        };
        if movetype != MoveType::Noclip && self.float(n, "waterlevel") >= WATER_TO_WAIST {
            self.swim_to(n, self.wished(n, &cmd, Way::Water), SWIM_SCALE);
        } else if flies {
            self.swim_to(n, self.wished(n, &cmd, Way::Air), 1.0);
        } else if movetype != MoveType::Noclip && self.is_on_ladder(n) {
            self.swim_to(n, self.wished(n, &cmd, Way::Ladder), SWIM_SCALE);
        } else {
            self.run_on(n, &cmd)?;
        }
        Ok(())
    }

    /// Whether a client that is no bot of the program's is in the slot.
    pub(super) fn has_connection(&self, id: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        slot.is_some_and(|slot| slot.kind != SlotKind::Bot)
    }

    /// Each part of a player's `punchangle` goes back to 0.
    pub(super) fn fade_punch(&mut self, n: usize, frametime: f64) {
        let fade = f64::from(PUNCH_FADE) * frametime;
        let punch = self.extra_vector(n, "punchangle");
        let faded = punch.map(|part| {
            let mut part = part;
            if part < 0.0 {
                part = double_to_float(f64::from(part) + fade).min(0.0);
            }
            if part > 0.0 {
                part = double_to_float(f64::from(part) - fade).max(0.0);
            }
            part
        });
        self.set_extra_slots(n, "punchangle", faded.get().map(Slot::from_f32));
    }

    /// Turns a player's model as it looks, a third as far up and down, and leans it as it runs.
    pub(super) fn lean(&mut self, n: usize) {
        let mut angles = self.angles(n, "angles");
        let velocity = self.vector(n, "velocity");
        angles[2] = self.calc_roll(angles, velocity) * MODEL_ROLL;
        if self.float(n, "fixangle") == 0.0 {
            let [pitch, yaw, _] = self.angles(n, "v_angle");
            angles[0] = -pitch / MODEL_PITCH;
            angles[1] = yaw;
        }
        self.set_angles(n, "angles", angles);
    }

    /// Where a player that does not walk wishes to go.
    fn wished(&self, n: usize, cmd: &UserCmd, way: Way) -> Vec3 {
        let (forward, right, up) = angle_vectors(self.angles(n, "v_angle"));
        let wish = forward * cmd.forward + right * cmd.side;
        let still = cmd.moves().iter().all(|part| *part == 0.0);
        match way {
            Way::Air => wish.scaled_add(cmd.up, up),
            Way::Water if still => wish.with_z(wish.z() - SINK),
            Way::Water | Way::Ladder => wish.with_z(wish.z() + cmd.up),
        }
    }

    fn swim_to(&mut self, n: usize, wish: Vec3, scale: f32) {
        let frametime = self.server.fteqw.frametime;
        self.swim(n, wish, self.top_speed(n), scale, frametime);
    }

    /// `host_client->maxspeed`: the fastest that a player goes.
    pub(super) fn top_speed(&self, n: usize) -> f32 {
        let own = self.extra(n, "maxspeed");
        let speed = match self.game() {
            Game::Quake | Game::Hexen2 if own == 0.0 => self.setting(Setting::MaxSpeed),
            Game::Quake | Game::Hexen2 | Game::QuakeWorld => own,
        };
        self.hasted(n, speed)
    }

    /// `speed` times the player's `hasted`, when it has one.
    pub(super) fn hasted(&self, n: usize, speed: f32) -> f32 {
        let hasted = self.extra(n, "hasted");
        if hasted == 0.0 { speed } else { speed * hasted }
    }

    /// `SV_AirMove`: a player that runs, jumps or goes through walls.
    fn run_on(&mut self, n: usize, cmd: &UserCmd) -> Result<(), RunError> {
        let (forward, right, _) = angle_vectors(self.angles(n, "angles"));
        let teleported = self.server.fteqw.time < f64::from(self.float(n, "teleport_time"));
        let ahead = if teleported && cmd.forward < 0.0 {
            0.0
        } else {
            cmd.forward
        };
        let movetype = self.movetype(n);
        let up = if movetype == MoveType::Walk {
            0.0
        } else {
            cmd.up
        };
        let mut wish = (forward * ahead + right * cmd.side).with_z(up);
        let (way, mut speed) = wish.normalize();
        let most = self.hasted(n, self.extra(n, "maxspeed"));
        if speed > most {
            wish = wish * (most / speed);
            speed = most;
        }
        let frametime = self.server.fteqw.frametime;
        if movetype == MoveType::Noclip {
            self.set_vector(n, "velocity", wish);
        } else if self.flags(n) & FL_ONGROUND != 0 {
            self.brake(n)?;
            self.accelerate(n, way, speed, frametime);
        } else {
            self.air_accelerate(n, wish, speed, frametime);
        }
        Ok(())
    }

    /// `SV_UserFriction`: the friction of the ground, more of it at an edge.
    fn brake(&mut self, n: usize) -> Result<(), RunError> {
        let velocity = self.vector(n, "velocity").with_z(0.0);
        let speed = velocity.length();
        if speed == 0.0 {
            return Ok(());
        }
        let origin = self.vector(n, "origin");
        let from = Vec3::new(
            origin.x() + velocity.x() / speed * EDGE_AHEAD,
            origin.y() + velocity.y() / speed * EDGE_AHEAD,
            origin.z() + self.vector(n, "mins").z(),
        );
        let to = from.with_z(from.z() - EDGE_DEPTH);
        let trace = self
            .world_move((from, POINT, POINT, to), MoveFlags::NO_MONSTERS, n)?
            .trace;
        let mut friction = self.setting(Setting::Friction);
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-21.39: FTE tests fraction == 1"
        )]
        let edge = trace.fraction == 1.0;
        if edge {
            friction *= self.setting_named("pm_edgefriction", 2.0);
        }
        self.slow_down(n, friction, self.server.fteqw.frametime);
        Ok(())
    }
}

/// How a player that does not walk goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// It sinks when it does nothing.
    Water,
    /// A flight, up and down as the player looks.
    Air,
    Ladder,
}

impl Depth {
    /// How deep a player of `size` at `origin`, whose eyes are at height `eyes`, is in what
    /// `contents` finds.
    pub(super) fn of(
        origin: Vec3,
        size: Bounds,
        eyes: f32,
        contents: impl Fn(Vec3) -> Result<Contents, RunError>,
    ) -> Result<Self, RunError> {
        let waist = f64::from(size.mins().z() + size.maxs().z()) * f64::from(HALF);
        let heights = [
            origin.z() + size.mins().z() + 1.0,
            double_to_float(f64::from(origin.z()) + waist),
            eyes,
        ];
        let mut depth = Self {
            level: 0.0,
            contents: Contents::EMPTY,
        };
        for height in heights {
            let found = contents(origin.with_z(height))?;
            if !found.meets(Contents::FLUID) {
                break;
            }
            if depth.level == 0.0 {
                depth.contents = found;
            }
            depth.level += 1.0;
        }
        Ok(depth)
    }
}
