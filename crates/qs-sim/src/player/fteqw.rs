// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_phys.c, WPhys_RunEntity, WPhys_CheckWater, WPhys_WalkMove
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_ClientThink, SV_LadderMove, SV_WaterMove

//! What only FTEQW does as its frames move a player (FTEBI-21.34 to 21.39): the run of a client's
//! entity, ladders, and a walk that goes down steps as well as up them.

use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::{DVec3, Vec3};

use super::motion::JUMP_SPEED;
use super::{
    FL_WATERJUMP, Ground, PUNCH_FADE, SINK, STEP_PROGRESS, SwimScale, UserCmd, WATER_TO_WAIST,
    angle_vectors,
};
use crate::clients::{ClientId, ClientSlot, Role};
use crate::collision::contents::Contents;
use crate::collision::{MoveFlags, Trace, world_move_past};
use crate::physics::{BLOCKED_WALL, FLOOR_NORMAL, MoveType};
use crate::run_cmd::fteqw::FL_JUMP_RELEASED;
use crate::server::{FL_ONGROUND, ServerCall};

/// `PMF_LADDER`: the bit of `pmove_flags` of a player on a ladder.
pub(crate) const PMF_LADDER: i32 = 1 << 1;
/// How far in front of a player a ladder has a wall.
const LADDER_REACH: f32 = 24.0;
/// How far past the height of a step a player is pushed down.
const STEP_EPSILON: f64 = 1.0 / 32.0;

/// What a walk is undone to.
#[derive(Clone, Copy)]
struct Walked {
    origin: Vec3,
    velocity: Vec3,
    flags: i32,
    ground: i32,
}

/// How a player that is not on the ground goes where it wishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// It sinks when it does nothing.
    Water,
    /// Hexen II's flight, up and down as the player looks.
    Air,
    Ladder,
}

impl ServerCall<'_, '_, '_> {
    /// `WPhys_RunEntity` for the entity of a client, which a frame moves (FTEBI-21.38): its last
    /// command says how fast it goes, `PlayerPreThink` runs, it moves, and `PlayerPostThink` runs.
    pub(crate) fn run_fte_client(&mut self, id: ClientId, frametime: f64) -> Result<(), RunError> {
        let n = id.edict();
        let slot = self.server.clients.get(id);
        if !slot.is_some_and(ClientSlot::is_active) {
            return Ok(());
        }
        if !slot.is_some_and(ClientSlot::is_spawned) {
            // "nq is buggy and calls playerprethink/etc while the player is still connecting."
            match self.game() {
                Game::Quake if !self.is_on("sv_gameplayfix_spawnbeforethinks") => {}
                Game::Quake | Game::QuakeWorld | Game::Hexen2 => return Ok(()),
            }
        }
        if !self.has_connection(id) {
            // "bots never get fixangle cleared otherwise"
            self.set_float(n, "fixangle", 0.0);
        }
        self.obey(id, frametime)?;
        let role = self.role_of(id);
        if role == Role::Player {
            self.prethink(n)?;
        }
        let chain = self.chain_start(n);
        if !self.run_customphysics(n)? && !self.move_client(n, frametime)? {
            return Ok(());
        }
        if let Some(chain) = chain {
            self.move_chain(n, chain)?;
        }
        self.link_and_touch(n)?;
        match role {
            Role::Player => self.run_at_frame(self.global("PlayerPostThink").as_i32(), n),
            Role::Spectator => Ok(()),
        }
    }

    /// Runs `function`, when there is one, with `self` the player and `time` that of the frame.
    fn run_at_frame(&mut self, function: i32, n: usize) -> Result<(), RunError> {
        self.set_time(self.clock());
        let value = self.value_of(n);
        self.set_global("self", Slot::from_i32(value));
        if function == 0 {
            return Ok(());
        }
        self.run(function)
    }

    /// `PlayerPreThink` before a frame moves a player. "qw progs can't jump for themselves", so a
    /// player whose program takes the button's press for a jump gets the speed of one.
    fn prethink(&mut self, n: usize) -> Result<(), RunError> {
        let has_released = |call: &Self| call.flags(n) & FL_JUMP_RELEASED != 0;
        let presses = |call: &Self| call.float(n, "button2") != 0.0;
        let may_jump = match self.game() {
            Game::QuakeWorld => presses(self) && has_released(self),
            Game::Quake | Game::Hexen2 => false,
        };
        self.run_at_frame(self.global("PlayerPreThink").as_i32(), n)?;
        let velocity = self.vector(n, "velocity");
        if may_jump && !presses(self) && !has_released(self) && velocity.z() <= 0.0 {
            let up = velocity.with_z(velocity.z() + JUMP_SPEED);
            self.set_vector(n, "velocity", up);
        }
        Ok(())
    }

    /// Moves the entity of a client by its `movetype`; whether it goes on after its think.
    fn move_client(&mut self, n: usize, frametime: f64) -> Result<bool, RunError> {
        match self.movetype(n) {
            MoveType::Walk => {
                if !self.run_think(n, frametime)? {
                    return Ok(false);
                }
                self.walk(n, frametime)?;
            }
            // "NQ players with movetype_fly are not like non-players."
            MoveType::Fly | MoveType::FlyWorldOnly => {
                if !self.run_think(n, frametime)? {
                    return Ok(false);
                }
                self.check_stuck(n)?;
                self.walk_move(n, frametime)?;
            }
            _ => return self.move_entity(n, frametime),
        }
        Ok(true)
    }

    /// `SV_ClientThink` (FTEBI-21.38): what the player's last command does to its velocity. A
    /// program with `SV_PlayerPhysics` does this itself.
    fn obey(&mut self, id: ClientId, frametime: f64) -> Result<(), RunError> {
        let n = id.edict();
        let cmd = self.last_command(id);
        if self.has_connection(id) {
            self.set_progs_vector(n, "movement", Vec3::from(cmd.moves.map(f32::from)));
            if self.float(n, "fixangle") == 0.0 {
                self.set_angles(n, "v_angle", cmd.angles);
            }
        }
        self.set_inputs(id, cmd);
        let role = self.role_of(id);
        if role == Role::Player && self.has_player_physics() {
            return self.run_at_frame(self.function_named(b"SV_PlayerPhysics"), n);
        }
        let movetype = self.movetype(n);
        if movetype == MoveType::None {
            return Ok(());
        }
        self.fade_punch(n, frametime);
        if self.float(n, "health") <= 0.0 && role == Role::Player {
            return Ok(());
        }
        self.turn_model(n, self.angles(n, "v_angle"));
        if self.flags(n) & FL_WATERJUMP != 0 {
            self.water_jump(n);
            return Ok(());
        }
        let [forward, side, up] = cmd.moves.map(f32::from);
        let cmd = UserCmd {
            forward,
            side,
            up,
            ..UserCmd::default()
        };
        let flies = match self.game() {
            Game::Hexen2 => movetype == MoveType::Fly,
            Game::Quake | Game::QuakeWorld => false,
        };
        let (way, scale) = match () {
            () if movetype == MoveType::Noclip => return self.run_or_fall(n, &cmd, frametime),
            () if self.float(n, "waterlevel") >= WATER_TO_WAIST => (Way::Water, SwimScale::Quake),
            () if flies => (Way::Air, SwimScale::Full),
            () if self.is_on_ladder(n) => (Way::Ladder, SwimScale::Quake),
            () => return self.run_or_fall(n, &cmd, frametime),
        };
        self.swim(n, self.wished(n, &cmd, way), scale, frametime);
        Ok(())
    }

    /// `SV_AirMove` of a player as it stands or falls.
    fn run_or_fall(&mut self, n: usize, cmd: &UserCmd, frametime: f64) -> Result<(), RunError> {
        self.air_move(n, cmd, self.ground_of(n), frametime)
    }

    fn ground_of(&self, n: usize) -> Ground {
        if self.flags(n) & FL_ONGROUND == 0 {
            Ground::Off
        } else {
            Ground::On
        }
    }

    /// Where a player that does not walk wishes to go.
    fn wished(&self, n: usize, cmd: &UserCmd, way: Way) -> Vec3 {
        let (forward, right, up) = angle_vectors(self.angles(n, "v_angle"));
        let wish = forward * cmd.forward + right * cmd.side;
        let is_still = [cmd.forward, cmd.side, cmd.up].iter().all(|m| *m == 0.0);
        match way {
            Way::Air => wish.scaled_add(cmd.up, up),
            Way::Water if is_still => wish.with_z(wish.z() - SINK),
            Way::Water | Way::Ladder => wish.with_z(wish.z() + cmd.up),
        }
    }

    /// Each part of a player's `punchangle` goes back to 0.
    pub(crate) fn fade_punch(&mut self, n: usize, frametime: f64) {
        let fade = f64::from(PUNCH_FADE) * frametime;
        let punch = self.progs_vector(n, "punchangle").map(|mut part| {
            if part < 0.0 {
                part = double_to_float(f64::from(part) + fade).min(0.0);
            }
            if part > 0.0 {
                part = double_to_float(f64::from(part) - fade).max(0.0);
            }
            part
        });
        self.set_progs_vector(n, "punchangle", punch);
    }

    /// Whether `pmove_flags` has entity `n` on a ladder.
    pub(super) fn is_on_ladder(&self, n: usize) -> bool {
        float_to_int(self.progs_float(n, "pmove_flags")) & PMF_LADDER != 0
    }

    /// Whether a player is on a ladder: in the contents of one, with a wall in front of it
    /// (FTEBI-21.35).
    pub(super) fn find_ladder(&mut self, n: usize) -> Result<(), RunError> {
        let origin = self.vector(n, "origin");
        let (mins, maxs) = (self.vector(n, "mins"), self.vector(n, "maxs"));
        let here = (origin, mins, maxs, origin);
        let met = world_move_past(self, here, MoveFlags::NORMAL, n, Some(Contents::ALL));
        let met = met.map_err(|error| self.error(error))?.impact.contents;
        let is_ladder = met.meets(Contents::LADDER) && {
            let yaw = f64::from(self.angles(n, "angles")[1]).to_radians();
            let ahead = Vec3::new(double_to_float(yaw.cos()), double_to_float(yaw.sin()), 0.0);
            let end = origin.scaled_add(LADDER_REACH, ahead);
            let wall = self.world_move((origin, mins, maxs, end), MoveFlags::NORMAL, n)?;
            wall.trace.fraction < 1.0
        };
        let flags = float_to_int(self.progs_float(n, "pmove_flags"));
        let flags = if is_ladder {
            flags | PMF_LADDER
        } else {
            flags & !PMF_LADDER
        };
        self.set_progs_field(n, "pmove_flags", Slot::from_f32(int_to_float(flags)));
        Ok(())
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
    pub(super) fn walk_up_and_down(&mut self, n: usize, frametime: f64) -> Result<(), RunError> {
        let down = self.gravity_way(n);
        self.check_velocity(n);
        let stood = self.ground_of(n);
        self.set_flags(n, self.flags(n) & !FL_ONGROUND);
        let start = self.walked(n);
        let blocked = self.fly_move(n, double_to_float(frametime), &mut None)?;
        self.check_velocity(n);
        let slid = self.walked(n);
        if slid.flags & FL_WATERJUMP != 0 {
            return Ok(());
        }
        let falling = down.dot(start.velocity);
        if blocked & BLOCKED_WALL != 0 {
            if !self.may_step(n, start.velocity, stood) {
                return Ok(());
            }
            let (blocked, wall) = self.step_up(n, &start, frametime)?;
            let gained = self.vector(n, "origin") - slid.origin;
            if blocked != 0 && gained.x().abs() < STEP_PROGRESS && gained.y().abs() < STEP_PROGRESS
            {
                self.walk_back(n, slid);
                return Ok(());
            }
            if let Some(wall) = wall
                && blocked & BLOCKED_WALL != 0
                && self.is_rubbed()
            {
                self.wall_friction(n, &wall);
            }
        } else if !self.is_on("sv_gameplayfix_stepdown")
            || stood == Ground::Off
            || -falling > 0.0
            || self.flags(n) & FL_ONGROUND != 0
            || self.float(n, "waterlevel") >= WATER_TO_WAIST
        {
            return Ok(());
        }
        let drop = f64::from(self.step_height()) + STEP_EPSILON - f64::from(falling) * frametime;
        let trace = self.push_entity(n, (DVec3::from(down) * drop).to_f32())?;
        if trace.fraction < 1.0 && -down.dot(trace.plane.normal) > FLOOR_NORMAL {
            // "moving away from the surface should not count as onground"
            if trace.plane.normal.dot(self.vector(n, "velocity")) <= 0.0 {
                self.stand_on(n, trace.ent.unwrap_or(0));
            }
        } else {
            self.walk_back(n, slid);
        }
        self.check_velocity(n);
        Ok(())
    }

    /// Whether a player that ran into a wall at `velocity` tries to step onto it.
    fn may_step(&self, n: usize, velocity: Vec3, stood: Ground) -> bool {
        if velocity.x().abs() < STEP_PROGRESS && velocity.y().abs() < STEP_PROGRESS {
            return false;
        }
        match self.movetype(n) {
            MoveType::Fly | MoveType::FlyWorldOnly => true,
            MoveType::Walk => {
                let steps_in_air = self.number_when_set("pm_airstep").unwrap_or(0.0) != 0.0;
                steps_in_air || stood == Ground::On || self.float(n, "waterlevel") != 0.0
            }
            _ => false,
        }
    }

    /// The slide of a walk again, from the height of a step above `start`: what stopped it, and the
    /// wall that it met.
    fn step_up(
        &mut self,
        n: usize,
        start: &Walked,
        frametime: f64,
    ) -> Result<(i32, Option<Trace>), RunError> {
        let down = self.gravity_way(n);
        self.set_vector(n, "origin", start.origin);
        self.set_vector(n, "velocity", start.velocity);
        self.push_entity(n, down * -self.step_height())?;
        let velocity = self.vector(n, "velocity");
        let level = velocity.scaled_add(-down.dot(velocity), down);
        self.set_vector(n, "velocity", level);
        let mut wall = None;
        let blocked = self.fly_move(n, double_to_float(frametime), &mut wall)?;
        let velocity = self.vector(n, "velocity");
        let falling = velocity.scaled_add(down.dot(start.velocity), down);
        self.set_vector(n, "velocity", falling);
        self.check_velocity(n);
        Ok((blocked, wall))
    }

    /// `sv_wallfriction`: whether a wall slows the player that looks at it.
    fn is_rubbed(&self) -> bool {
        self.number_when_set("sv_wallfriction").unwrap_or(0.0) != 0.0
    }
}
