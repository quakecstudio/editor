// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_phys.c, WPhys_PushEntity, WPhys_Physics_Follow, WPhys_CheckWaterTransition, WPhys_RunEntity, WPhys_Trace_Toss, SV_Physics
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, SVPR_Event_Think, SVPR_Event_ContentsTransition
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_NQPhysicsUpdate

//! What only FTEQW's server frame has (FTEBI-21): the run of an entity once a frame, one that
//! follows another, `tracetoss`, and what the program is told.

use std::collections::BTreeSet;

use qc_builtins::fte::{Axes, Logic};
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qs_units::{Axis, Vec3};

use super::rules::{FrameOrder, Gravity};
use crate::builtins::{PARM0, PARM1};
use crate::clients::ClientId;
use crate::collision::contents::Contents;
use crate::collision::{CONTENTS_EMPTY, Impact, MoveFlags, MoveKind, Solid, Trace, world_move};
use crate::pmove::DOWN;
use crate::run_cmd::fteqw::Turn;
use crate::server::ServerCall;
use crate::settings::Setting;

/// The step of `tracetoss` in seconds, and the most of them.
const TOSS_TIME: f64 = 0.05;
const TOSS_STEPS: usize = 200;
/// "NQ physics can't cope with low rates": the shortest frame that moves players as Quake does.
const LEAST_QUAKE_FRAME: f64 = 0.013;
/// How many frames a level settles in.
const SETTLE_FRAMES: usize = 2;

/// What FTEQW's frames keep from one to the next.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FteFrames {
    /// The entities that have run in the frame at hand, which `lastruntime` is for.
    ran: BTreeSet<usize>,
    /// What the engine finds by name in the program, once it has looked.
    program: Option<Program>,
    /// `sv.time`, which is ahead of the clock while the clients' moves are read and while the
    /// frames catch up with it.
    pub(crate) now: f64,
    /// `host_frametime`: how long the frame or the command at hand lasts.
    pub(crate) frametime: f64,
    /// `physicstime` of a QuakeWorld game: how far the frames have come.
    pub(crate) ran_to: f64,
}

/// What the engine finds in a program by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Program {
    /// `EndFrame`, or 0.
    end_frame: i32,
    players: Players,
}

/// What a program says of its players' moves by the functions it has (FTEBI-21.16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Players {
    /// The commands move them, with `SV_RunClientCommand`.
    Commands,
    /// The frames do, with `SV_PlayerPhysics`.
    Frames,
    /// Nothing.
    Unsaid,
}

/// `velocity` at a speed of about `max` at most (FTEBI-21.19). `VectorScale` is a macro, so the
/// length is taken again for each part, after the parts before it have changed.
pub(super) fn held_by_parts(mut velocity: Vec3, max: f32) -> Vec3 {
    if velocity.length() > max {
        for axis in Axis::ALL {
            velocity[axis] *= max / velocity.length();
        }
    }
    velocity
}

impl FteFrames {
    /// A frame begins, in which no entity has run.
    pub(super) fn begin(&mut self) {
        self.ran.clear();
    }

    /// The program is another one, in which the engine has found nothing yet (WORLD-10.7).
    pub(crate) const fn forget_program(&mut self) {
        self.program = None;
    }
}

impl ServerCall<'_, '_, '_> {
    /// `WPhys_RunEntity` (FTEBI-21.18): an entity runs once in a frame, by its `customphysics` when
    /// it has one, and what is chained to it follows.
    pub(super) fn run_once_a_frame(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        if !self.server.frames.ran.insert(ent) {
            return Ok(());
        }
        match self.game() {
            Game::QuakeWorld => {
                let now = double_to_float(self.clock());
                self.set_float(ent, "lastruntime", now);
            }
            Game::Quake | Game::Hexen2 => {}
        }
        let chain = self.chain_start(ent);
        if !self.run_customphysics(ent)? && !self.move_entity(ent, frametime)? {
            return Ok(());
        }
        chain.map_or(Ok(()), |chain| self.move_chain(ent, chain))
    }

    /// Runs the `customphysics` of an entity, which is in place of its `movetype`; whether it has
    /// one.
    pub(crate) fn run_customphysics(&mut self, ent: usize) -> Result<bool, RunError> {
        let custom = self.progs_raw(ent, "customphysics");
        if custom == 0 {
            return Ok(false);
        }
        self.set_time(self.clock());
        let value = self.value_of(ent);
        self.set_global("self", Slot::from_i32(value));
        self.run(custom)?;
        Ok(true)
    }

    /// `SV_Physics` of a program for QuakeWorld (FTEBI-21.59): frames of `sv_maxtic` at most until
    /// less than `sv_mintic` is left up to the server's clock, and `sv_limittics` of the longest at
    /// most. `clock` is that of the frame at hand while one runs.
    pub(super) fn catch_up(&mut self, clients: &[bool]) -> Result<(), RunError> {
        let now = self.clock();
        let least = f64::from(self.setting(Setting::MinTic));
        let least = if self.has_quake_players() {
            least.max(LEAST_QUAKE_FRAME)
        } else {
            least
        };
        let most = f64::from(self.setting(Setting::MaxTic)).max(least);
        let limit = self.server.builtins.engine().cvars.value("sv_limittics");
        let limit = float_to_int(limit.unwrap_or(0.0));
        let mut left = if self
            .server
            .clients
            .iter()
            .any(|(_, slot)| slot.is_spawned())
        {
            limit
        } else {
            limit.min(1)
        };
        loop {
            let mut lasts = now - self.server.frames.ran_to;
            if lasts < 0.0 {
                self.server.frames.ran_to = now;
                return Ok(());
            }
            if lasts == 0.0 || lasts < least {
                return Ok(());
            }
            if lasts > most && most > 0.0 {
                if left <= 0 {
                    self.server.frames.ran_to = now;
                    return Ok(());
                }
                left = left.saturating_sub(1);
                lasts = most;
            }
            self.server.builtins.engine_mut().clock = self.server.frames.ran_to;
            let ran = self.run_frame(lasts, clients);
            self.server.frames.ran_to = self.clock();
            self.server.builtins.engine_mut().clock = now;
            ran?;
        }
    }

    /// The frames in which a level settles, each `frametime` long (EDICT-8.9). Those of a program
    /// for QuakeWorld run without regard to its clock, which is then one more ahead of them.
    pub(crate) fn settle_down(&mut self, frametime: f64, clients: &[bool]) -> Result<(), RunError> {
        for _ in 0..SETTLE_FRAMES {
            // QW-7.3: QuakeWorld's physics take their time from its clock.
            self.server.builtins.engine_mut().fte.realtime += frametime;
            match self.server.rules.order {
                FrameOrder::EveryEdict | FrameOrder::ClientsByPacket => {
                    self.physics(frametime, clients)?;
                }
                FrameOrder::UpToClock => self.run_frame(frametime, clients)?,
            }
        }
        match self.server.rules.order {
            FrameOrder::EveryEdict | FrameOrder::ClientsByPacket => {}
            FrameOrder::UpToClock => {
                let ran_to = self.clock();
                self.server.frames.ran_to = ran_to;
                self.server.builtins.engine_mut().clock = ran_to + frametime;
            }
        }
        Ok(())
    }

    /// A client's entity in its turn (FTEBI-21.16): nothing when the client's commands move it as
    /// they come. The time that the frame has for the entities after it.
    pub(super) fn run_client_turn(
        &mut self,
        id: ClientId,
        frametime: f64,
    ) -> Result<f64, RunError> {
        let Some(slot) = self.server.clients.get(id) else {
            return Ok(frametime);
        };
        match slot.fte.commands.turn {
            Turn::Now => return Ok(frametime),
            Turn::Waits => {}
        }
        let is_spawned = slot.is_spawned();
        if !is_spawned || self.has_quake_players() || self.has_player_physics() {
            self.run_fte_client(id, frametime)?;
            return self.run_newmis(frametime);
        }
        self.run_idle_player(id)?;
        Ok(frametime)
    }

    /// The end of `SV_Physics`: the program's `EndFrame`, at the time that the frame ends
    /// (FTEBI-21.68).
    pub(super) fn end_frame(&mut self) -> Result<(), RunError> {
        let end_frame = self.program().end_frame;
        if end_frame == 0 {
            return Ok(());
        }
        let world = self.value_of(0);
        self.set_global("self", Slot::from_i32(world));
        self.set_global("other", Slot::from_i32(world));
        self.set_time(self.clock());
        self.run(end_frame)
    }

    /// What the engine finds in the program by name.
    fn program(&mut self) -> Program {
        if let Some(program) = self.server.frames.program {
            return program;
        }
        let players = if self.function_named(b"SV_RunClientCommand") != 0 {
            Players::Commands
        } else if self.function_named(b"SV_PlayerPhysics") != 0 {
            Players::Frames
        } else {
            Players::Unsaid
        };
        let program = Program {
            end_frame: self.function_named(b"EndFrame"),
            players,
        };
        self.server.frames.program = Some(program);
        program
    }

    /// Whether the frames move the players, as in `NetQuake`: `SV_NQPhysicsUpdate` (FTEBI-21.16).
    pub(crate) fn has_quake_players(&mut self) -> bool {
        let cvars = &self.server.builtins.engine().cvars;
        let text = cvars.text("sv_nqplayerphysics").unwrap_or_default();
        if !text.is_empty() && text != "auto" {
            return self.is_on("sv_nqplayerphysics");
        }
        match (self.program().players, self.game()) {
            (Players::Commands, _) | (Players::Unsaid, Game::QuakeWorld) => false,
            (Players::Frames, _) => true,
            (Players::Unsaid, Game::Quake | Game::Hexen2) => {
                !self.server.clients.max().is_multiplayer()
            }
        }
    }

    /// Whether the program is written for the re-release's rules.
    pub(super) fn is_rerelease(&self) -> bool {
        self.server.builtins.engine().logic() == Logic::Rerelease
    }

    /// The way that `ent` falls: its `gravitydir`, or the program's `global_gravitydir`
    /// (PRULE-2.4). Every other engine's is down.
    pub(crate) fn gravity_way(&self, ent: usize) -> Vec3 {
        match self.server.rules.gravity {
            Gravity::Scaled | Gravity::Level => return DOWN,
            Gravity::Directed => {}
        }
        let own = self.progs_vector(ent, "gravitydir");
        if !own.is_zero() {
            return own;
        }
        self.named_global_vector("global_gravitydir")
            .unwrap_or(DOWN)
    }

    /// Whether `ent` lies on an entity that has been removed, which
    /// `sv_gameplayfix_noairborncorpse` lets it fall from.
    pub(super) fn is_ground_gone(&self, ent: usize) -> bool {
        let cvars = &self.server.builtins.engine().cvars;
        let falls = cvars.value("sv_gameplayfix_noairborncorpse") != Some(0.0);
        falls && self.is_free(self.entity(ent, "groundentity"))
    }

    /// `SVPR_Event_Think`'s word of an entity that has a `nextthink` and no `think`.
    pub(super) fn say_no_think(&mut self, ent: usize) {
        let class = self.string_text(self.entity_raw(ent, "classname"));
        let message = [
            b"SSQC entity \"",
            &*class,
            b"\" has nextthink with no think function\n",
        ];
        self.server.echo(&message.concat());
    }

    /// The liquid of the map at `place` by id's number, or `CONTENTS_EMPTY` (FTEBI-21.25). The sky
    /// is none here.
    pub(super) fn map_liquid(&self, place: Vec3) -> Result<i32, RunError> {
        let contents = self.server.collision.map_contents(place);
        let contents = contents.map_err(|error| self.error(error))?;
        let is_wet = contents.meets(Contents::WATER | Contents::SLIME | Contents::LAVA);
        Ok(contents
            .liquid()
            .filter(|_| is_wet)
            .unwrap_or(CONTENTS_EMPTY))
    }

    /// `SVPR_Event_ContentsTransition`: `ent`, whose `watertype` is its old contents, comes into
    /// `contents`; whether it has a `contentstransition`, which has then run (FTEBI-21.25).
    pub(super) fn run_contents_transition(
        &mut self,
        ent: usize,
        contents: i32,
    ) -> Result<bool, RunError> {
        let old = self.float(ent, "watertype");
        let new = int_to_float(contents);
        let transition = self.progs_raw(ent, "contentstransition");
        #[expect(clippy::float_cmp, reason = "spec FTEBI-21.25: FTE compares watertype")]
        let same = old == new;
        if same || transition == 0 {
            return Ok(false);
        }
        let value = self.value_of(ent);
        self.set_global("self", Slot::from_i32(value));
        self.set_time(self.clock());
        // The function takes an int of the old contents.
        let old = int_to_float(float_to_int(old));
        self.vm.set_parm_vector(PARM0, Vec3::new(old, 0.0, 0.0));
        self.vm.set_parm_vector(PARM1, Vec3::new(new, 0.0, 0.0));
        self.run(transition)?;
        Ok(true)
    }

    /// `World_Move` for entity `ent` along `line`: where it starts, its box and where it ends.
    pub(crate) fn world_move(
        &self,
        line: (Vec3, Vec3, Vec3, Vec3),
        flags: MoveFlags,
        ent: usize,
    ) -> Result<Impact, RunError> {
        let moved = world_move(self, line, flags, ent);
        Ok(moved.map_err(|error| self.error(error))?.impact)
    }

    /// Whether `ent` goes through the monster or the player that `trace` met: one of `SOLID_PHASE`
    /// does in Hexen II (FTEBI-21.23).
    pub(super) fn is_phased_at(&self, ent: usize, trace: &Trace) -> bool {
        match self.game() {
            Game::Hexen2 => {
                self.solid(ent) == Solid::Corpse
                    && trace.fraction < 1.0
                    && trace.ent.is_some_and(|hit| self.is_walker(hit))
            }
            Game::Quake | Game::QuakeWorld => false,
        }
    }

    /// The rest of a move to `end`, from what `ent` goes through at `from`.
    pub(super) fn beyond(&self, ent: usize, from: Vec3, end: Vec3) -> Result<Impact, RunError> {
        let (mins, maxs) = (self.vector(ent, "mins"), self.vector(ent, "maxs"));
        self.world_move(
            (from, mins, maxs, end),
            MoveFlags::from(MoveKind::Phase),
            ent,
        )
    }

    /// `WPhys_Physics_Follow`: `ent` stays where it is on its `aiment` (FTEBI-21.24).
    pub(super) fn physics_follow(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        if !self.run_think(ent, frametime)? {
            return Ok(());
        }
        let leader = self.entity(ent, "aiment");
        let place = self.vector(ent, "view_ofs");
        // The leader's angles when the two were joined.
        let joined = self.progs_vector(ent, "punchangle");
        let angles = Vec3::from(self.angles(leader, "angles"));
        let on_leader = if joined == angles {
            place
        } else {
            let signs = self.server.builtins.engine().mesh_signs();
            let axes = |angles: Vec3| {
                let axes = Axes::of_mesh_angles(angles.get(), signs);
                axes.directions().map(Vec3::from)
            };
            let [forward, left, up] = axes(joined);
            let along = forward * place.x() - left * place.y() + up * place.z();
            let [forward, left, up] = axes(angles);
            Vec3::new(along.dot(forward), -along.dot(left), along.dot(up))
        };
        let origin = on_leader + self.vector(leader, "origin");
        self.set_vector(ent, "origin", origin);
        let angles = angles + Vec3::from(self.angles(ent, "v_angle"));
        self.set_angles(ent, "angles", angles.get());
        self.link_and_touch(ent)
    }

    /// `WPhys_Trace_Toss`: where `ent` would come down if it was thrown now, past entity `ignored`
    /// (FTEBI-21.29). It falls down the world's z, whatever its `gravitydir` is.
    pub(crate) fn trace_toss(&mut self, ent: usize, ignored: usize) -> Result<Impact, RunError> {
        let own = self.progs_float(ent, "gravity");
        let scale = if own == 0.0 { 1.0 } else { own };
        let fall = f64::from(self.setting(Setting::Gravity)) * TOSS_TIME;
        let fall = double_to_float(f64::from(scale) * fall);
        let most = self.setting(Setting::MaxVelocity);
        let (mins, maxs) = (self.vector(ent, "mins"), self.vector(ent, "maxs"));
        let mut origin = self.vector(ent, "origin");
        let mut velocity = self.vector(ent, "velocity");
        self.check_velocity(ent);
        let mut impact = Impact::unmoved(origin);
        for _ in 0..TOSS_STEPS {
            velocity = velocity.with_z(velocity.z() - fall);
            let end = origin + self.server.rules.way(TOSS_TIME, velocity);
            impact = self.world_move((origin, mins, maxs, end), MoveFlags::NORMAL, ent)?;
            origin = impact.trace.endpos;
            if impact.trace.fraction < 1.0 && impact.trace.ent.is_some_and(|hit| hit != ignored) {
                break;
            }
            velocity = held_by_parts(velocity, most);
        }
        impact.trace.fraction = 0.0;
        Ok(impact)
    }
}
