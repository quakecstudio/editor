// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_phys.c, WPhys_CheckVelocity, WPhys_RunThink, WPhys_Impact, ClipVelocity, WPhys_PortalTransform, WPhys_FlyMove, WPhys_AddGravity, WPhys_PushEntity, WPhys_Physics_Follow, WPhys_Physics_Noclip, WPhys_CheckWaterTransition, WPhys_Physics_Toss, WPhys_Physics_Step, SV_ProgStartFrame, WPhys_MoveChain, WPhys_RunEntity, WPhys_RunNewmis, WPhys_Trace_Toss, World_Physics_Frame, SV_Physics
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, SVPR_Event_Touch, SVPR_Event_Think, SVPR_Event_ContentsTransition

//! FTEQW's physics: how each entity moves in a frame, by its `movetype` (FTEBI-21).

use std::collections::{BTreeMap, BTreeSet};

use qc_builtins::fte::vectors::Axes;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_types::{PROGS_OFS_RETURN, PROGS_VECTOR_SLOTS, Slot, ofs_parm};
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{ErrorKind, FieldRoom, LIMIT_RUNAWAY, RunError};
use qs_units::{DVec3, Vec3};

use super::ModelIndex;
use super::brushes::{AddedBrushes, Told};
use super::client_program::ClientSide;
use super::command::Commanded;
use super::commands::Waiting;
use super::contents::{Contents, LeafContents};
use super::hooks::Life;
use super::models::ModelsGiven;
use super::named::OwnFields;
use super::pmove::Coordinates;
use super::routes::Routes;
use super::sending::Outbox;
use super::skeletons::Skeletons;
use super::slots::Watched;
use super::snapshot::{Gib, Viewing};
use super::stats::ProgramStats;
use super::tents::CustomEffect;
use super::trace::Impact;
use super::world::{MoveFlags, Solidity};
use crate::clients::ClientId;
use crate::collision::FL_MONSTER;
use crate::physics::{
    BLOCKED_FLOOR, BLOCKED_STUCK, BLOCKED_WALL, FLOOR_NORMAL, HARD_LANDING, MoveType, is_nan,
};
use crate::server::{FL_ONGROUND, ServerCall};
use crate::settings::Setting;

/// `STOP_EPSILON`.
const STOP_EPSILON: f64 = 0.1;
/// `MAX_CLIP_PLANES`.
const MAX_CLIP_PLANES: usize = 5;
/// The moves of one slide.
const BUMPS: usize = 4;
/// Two planes whose normals are this close are one.
const SAME_PLANE: f64 = 0.01;
/// Moving away from the ground faster than this leaves it.
const LEAVES_GROUND: f32 = 1.0 / 32.0;
/// How much of its speed a thing keeps when it bounces, and one more.
const BOUNCE: f32 = 1.5;
const BOUNCE_MISSILE: f32 = 2.0;
/// A thing that bounces lands when it leaves the floor slower than this.
const LANDS: f32 = 60.0;
/// `gravity` of a missile that bounces, where it has none of its own.
const BOUNCE_MISSILE_GRAVITY: f32 = 0.5;
/// The time a new missile is moved for in the frame it is made in.
const NEW_MISSILE_TIME: f64 = 0.05;
/// The step of `tracetoss`, and the most of them.
const TOSS_TIME: f64 = 0.05;
const TOSS_STEPS: usize = 200;
/// The most entities that move with one another.
const CHAIN: usize = 16;
/// The upward speed of a jump that QuakeWorld's engine does for the program.
const QUAKEWORLD_JUMP: f32 = 270.0;
/// The furthest from the middle of the map that a coordinate of 16 bits goes.
const WIDEST: f32 = 4096.0;
/// `PM_DEFAULTSTEPHEIGHT`.
pub(super) const STEP_HEIGHT: f32 = 18.0;
/// The shortest frame of a server whose players move as NetQuake's do.
const SHORTEST_QUAKE_TIC: f64 = 0.013;
/// `sv_limittics`: how many frames run at once, where it is not set.
const TICS: f32 = 3.0;

const FL_FLY: i32 = 1;
const FL_SWIM: i32 = 1 << 1;
const FL_JUMP_RELEASED: i32 = 1 << 12;
const FL_MOVE_CHAIN_ANGLE: i32 = 1 << 15;

/// Which entities touch the triggers they stand in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Retouch {
    /// Every one, because the program set `force_retouch`.
    All,
    /// The ones that move.
    Moved,
}

/// The part of `movevars` that a level reads from the settings once and then keeps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LevelMoves {
    pub(super) stop_speed: f32,
    pub(super) spectator_speed: f32,
    pub(super) accelerate: f32,
    pub(super) water_accelerate: f32,
    pub(super) friction: f32,
    pub(super) water_friction: f32,
    pub(super) step_height: f32,
}

/// What FTEQW's server keeps beside what the program does.
#[derive(Clone, Debug, Default)]
pub(crate) struct FteServer {
    /// `host_frametime`: how long the move at hand is.
    pub(super) frametime: f64,
    /// `sv.time`: when the frame at hand ends.
    pub(super) time: f64,
    /// `sv.world.physicstime` of a QuakeWorld server: how far the frames have come.
    ran_to: Option<f64>,
    pub(super) level: Option<LevelMoves>,
    pub(super) coordinates: Coordinates,
    /// The entities that have moved this frame, which `lastruntime` is for.
    moved: BTreeSet<usize>,
    pub(super) fields: OwnFields,
    /// Whether a program that is added may give the entities more fields.
    pub(super) field_room: FieldRoom,
    /// What the server keeps of each client that has sent a command.
    pub(super) clients: BTreeMap<ClientId, Commanded>,
    pub(super) outbox: Outbox,
    /// The effects that the program has made itself, by their numbers.
    pub(super) effects: Vec<CustomEffect>,
    /// The names of the effects that the clients know, from number 1 on.
    pub(super) particles: Vec<Vec<u8>>,
    /// Where the camera of the sky stands, when the map has a room for it.
    pub(crate) sky_room: Option<Vec3>,
    /// The models that clients show other players' weapons with.
    pub(super) vweps: Vec<Vec<u8>>,
    pub(super) models: ModelsGiven,
    /// The client that `checkclient` gives.
    pub(super) watched: Watched,
    /// The colour of each light style that has been set.
    pub(super) style_colors: BTreeMap<usize, Vec3>,
    /// How long the game has stood still, in seconds.
    pub(super) paused_for: f64,
    /// Commands that wait until no function of the program runs.
    pub(super) waiting: Vec<Waiting>,
    /// The client that reads what the console prints: `host_client` of `RD_CLIENT`.
    pub(super) reader: Option<ClientId>,
    /// The commands of the game's manifest that follow its `default.cfg` (FS-7.4).
    pub(crate) after_defaults: Vec<u8>,
    /// The console commands that the program has made.
    pub(super) commands: Vec<Vec<u8>>,
    /// `pr_teamfield`: the field that takes the name of a client's team as it enters.
    pub(super) team_field: Option<usize>,
    pub(super) life: Life,
    pub(super) routes: Routes,
    pub(super) skeletons: Skeletons,
    /// The brushes that the program has added to each map.
    pub(super) brushes: BTreeMap<ModelIndex, AddedBrushes>,
    /// What a client's own program knows of the game and has asked for.
    pub(super) client: Option<Box<ClientSide>>,
    /// What each client has been told of the entities and of its player.
    pub(crate) views: BTreeMap<ClientId, Viewing>,
    /// `sv_staticentities`, each as a client is told of it.
    pub(super) statics: Vec<Vec<u8>>,
    /// `muzzletime`: the entities whose weapon fires in the frame at hand.
    pub(crate) flashes: BTreeSet<usize>,
    /// The models that a client that wants no gibs is not told of, once one wants none.
    pub(super) gibs: Option<Vec<Gib>>,
    /// `qcstats`: the numbers of the program's that the clients are told of.
    pub(super) stats: ProgramStats,
    /// How far up the entities go that `SendFlags` was found set of.
    pub(super) flagged: usize,
    /// How much of them each client that has come in still has to be told.
    pub(super) untold: BTreeMap<ClientId, Told>,
}

/// Who an entity is moved for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mover {
    Player,
    Other,
}

/// Whether an entity is still there after what it ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum After {
    Stays,
    Gone,
}

/// `v` moved on by `velocity` for `time`, which C works out in double.
pub(super) fn moved_on(v: Vec3, time: f64, velocity: Vec3) -> Vec3 {
    DVec3::from(v)
        .scaled_add(time, DVec3::from(velocity))
        .to_f32()
}

/// `ClipVelocity`: a velocity made to slide off a plane.
pub(super) fn slid_off(velocity: Vec3, normal: Vec3, overbounce: f32) -> Vec3 {
    let backoff = -velocity.dot(normal) * overbounce;
    velocity.scaled_add(backoff, normal).map(|part| {
        if f64::from(part) > -STOP_EPSILON && f64::from(part) < STOP_EPSILON {
            0.0
        } else {
            part
        }
    })
}

impl ServerCall<'_, '_, '_> {
    /// `SV_SetMoveVars`: takes the settings that the level keeps, once it has settled
    /// (FTEBI-21.60).
    pub(crate) fn keep_level_moves(&mut self) {
        self.server.fteqw.level = Some(self.level_moves_now());
        let is_wide = if self.is_unset("sv_bigcoords") {
            let mut entities = 1..self.vm.machine_view().edicts().num_edicts();
            entities.any(|n| {
                self.vector(n, "origin")
                    .get()
                    .iter()
                    .any(|part| part.abs() > WIDEST)
            })
        } else {
            self.is_on("sv_bigcoords")
        };
        self.server.fteqw.coordinates = if is_wide {
            Coordinates::Floats
        } else {
            Coordinates::Eighths
        };
    }

    fn level_moves_now(&self) -> LevelMoves {
        LevelMoves {
            stop_speed: self.setting(Setting::StopSpeed),
            spectator_speed: self.setting(Setting::SpectatorMaxSpeed),
            accelerate: self.setting(Setting::Accelerate),
            water_accelerate: self.setting(Setting::WaterAccelerate),
            friction: self.setting(Setting::Friction),
            water_friction: self.setting(Setting::WaterFriction),
            step_height: int_to_float(float_to_int(
                self.setting_named("pm_stepheight", STEP_HEIGHT),
            )),
        }
    }

    /// The settings of the level, or as they are now while it starts.
    pub(super) fn level_moves(&self) -> LevelMoves {
        self.server
            .fteqw
            .level
            .unwrap_or_else(|| self.level_moves_now())
    }

    /// `movevars.stepheight`.
    pub(super) fn step_height(&self) -> f32 {
        self.level_moves().step_height
    }

    /// Whether the players of the server move as NetQuake's do, `sv_nqplayerphysics`
    /// (FTEBI-21.16).
    pub(super) fn has_quake_players(&self) -> bool {
        let cvars = &self.server.builtins.engine().cvars;
        let text = cvars.text("sv_nqplayerphysics").unwrap_or_default();
        if !matches!(text, "auto" | "") {
            return self.is_on("sv_nqplayerphysics");
        }
        if self.function_named(b"SV_RunClientCommand") != 0 {
            return false;
        }
        if self.function_named(b"SV_PlayerPhysics") != 0 {
            return true;
        }
        match self.game() {
            Game::QuakeWorld => false,
            Game::Quake | Game::Hexen2 => !self.server.clients.max().is_multiplayer(),
        }
    }

    /// The way that entity `n` falls: its `gravitydir`, or the world's.
    pub(super) fn gravity_way(&self, n: usize) -> Vec3 {
        let own = self.extra_vector(n, "gravitydir");
        if own.is_zero() {
            self.named_global_vector("global_gravitydir")
                .unwrap_or(Vec3::new(0.0, 0.0, -1.0))
        } else {
            own
        }
    }

    /// `SV_Physics` (FTEBI-21.16).
    pub(crate) fn physics_fteqw(&mut self, frametime: f64) -> Result<(), RunError> {
        self.server.fteqw.frametime = frametime;
        self.server.fteqw.time = self.clock() + frametime;
        self.tell_routes()?;
        self.start_frame()?;
        self.run_threads()?;
        self.world_frame()?;
        let end = self.clock() + frametime;
        self.enter(end);
        self.run_named("EndFrame", 0)?;
        self.server.builtins.engine_mut().clock = end;
        Ok(())
    }

    /// `SV_Physics` for a QuakeWorld server, whose clock goes on before its frames run: as many as
    /// it takes to come up to the clock (FTEBI-21.59).
    pub(crate) fn catch_up(&mut self) -> Result<(), RunError> {
        let now = self.clock();
        self.server.fteqw.time = now;
        self.run_bots()?;
        let shortest = f64::from(self.setting(Setting::MinTic));
        let shortest = if self.has_quake_players() {
            shortest.max(SHORTEST_QUAKE_TIC)
        } else {
            shortest
        };
        let longest = f64::from(self.setting(Setting::MaxTic)).max(shortest);
        let mut tics = float_to_int(self.setting_named("sv_limittics", TICS));
        if self.server.clients.active().iter().all(|active| !active) {
            tics = tics.min(1);
        }
        loop {
            let ran_to = self.server.fteqw.ran_to.unwrap_or(now);
            let mut lasts = now - ran_to;
            if lasts <= 0.0 {
                self.server.fteqw.ran_to = Some(now);
                break;
            }
            if lasts < shortest {
                break;
            }
            if lasts > longest && longest > 0.0 {
                if tics <= 0 {
                    self.server.fteqw.ran_to = Some(now);
                    break;
                }
                tics = tics.saturating_sub(1);
                lasts = longest;
            }
            self.server.builtins.engine_mut().clock = ran_to;
            let frametime = Slot::from_f32(double_to_float(lasts));
            self.set_global("frametime", frametime);
            self.physics_fteqw(lasts)?;
            self.server.fteqw.ran_to = Some(self.clock());
        }
        self.server.builtins.engine_mut().clock = now;
        Ok(())
    }

    /// `sv.world.physicstime`: how far the frames have come, which the clients are told.
    pub(super) fn sent_time(&self) -> f32 {
        double_to_float(self.server.fteqw.ran_to.unwrap_or_else(|| self.clock()))
    }

    /// One of the two frames that a QuakeWorld level begins with. The clock is left as far past
    /// it again.
    pub(crate) fn settle_frame(&mut self, frametime: f64) -> Result<(), RunError> {
        if let Some(ran_to) = self.server.fteqw.ran_to {
            self.server.builtins.engine_mut().clock = ran_to;
        }
        self.physics_fteqw(frametime)?;
        self.server.fteqw.ran_to = Some(self.clock());
        self.server.builtins.engine_mut().clock += frametime;
        Ok(())
    }

    /// `other` the world and `time` as given, for a function of the program's that a frame runs.
    fn enter(&mut self, time: f64) {
        let world = self.value_of(0);
        self.set_global("other", Slot::from_i32(world));
        self.set_time(time);
    }

    /// `SV_ProgStartFrame`.
    fn start_frame(&mut self) -> Result<(), RunError> {
        self.enter(self.clock());
        self.run_named("StartFrame", 0)
    }

    /// `World_Physics_Frame`: every entity's move, in order (FTEBI-21.17).
    fn world_frame(&mut self) -> Result<(), RunError> {
        self.server.fteqw.moved.clear();
        let retouch = if self.global("force_retouch").as_f32() >= 1.0 {
            Retouch::All
        } else {
            Retouch::Moved
        };
        let mut n = 0;
        while n < self.vm.machine_view().edicts().num_edicts() {
            if !self.is_free(n) {
                self.frame_of(n, retouch)?;
            }
            n = n.saturating_add(1);
        }
        match retouch {
            Retouch::All => {
                let left = self.global("force_retouch").as_f32() - 1.0;
                self.set_global("force_retouch", Slot::from_f32(left));
            }
            Retouch::Moved => {}
        }
        Ok(())
    }

    /// The part of a frame that is entity `n`'s. A client that commands its player itself has
    /// moved it already.
    fn frame_of(&mut self, n: usize, retouch: Retouch) -> Result<(), RunError> {
        match retouch {
            Retouch::All => self.link_and_touch(n)?,
            Retouch::Moved => {}
        }
        if let Some(id) = self.player_of(n)
            && !self.is_moved_by_frames(id)
        {
            return self.run_idle_player(id);
        }
        self.run_entity_fteqw(n)?;
        self.run_new_missile()
    }

    /// The client slot that entity `n` is the player of.
    pub(super) fn player_of(&self, n: usize) -> Option<ClientId> {
        ClientId::of_edict(n).filter(|id| self.server.clients.get(*id).is_some())
    }

    /// `WPhys_RunEntity` (FTEBI-21.18).
    pub(super) fn run_entity_fteqw(&mut self, n: usize) -> Result<(), RunError> {
        let mover = if let Some(id) = self.player_of(n) {
            if !self.player_begins(n, id)? {
                return Ok(());
            }
            Mover::Player
        } else {
            if !self.server.fteqw.moved.insert(n) {
                return Ok(());
            }
            match self.game() {
                Game::QuakeWorld => {
                    let now = double_to_float(self.clock());
                    self.set_float(n, "lastruntime", now);
                }
                Game::Quake | Game::Hexen2 => {}
            }
            Mover::Other
        };
        let chain = self.edict_of(self.extra_raw(n, "movechain"));
        let was = (self.vector(n, "origin"), self.angles(n, "angles"));
        let custom = self.extra_raw(n, "customphysics");
        if custom != 0 {
            self.set_time(self.clock());
            let value = self.value_of(n);
            self.set_global("self", Slot::from_i32(value));
            self.run(custom)?;
        } else if self.move_by_type(n, mover)? == After::Gone {
            return Ok(());
        }
        if chain != 0 {
            self.move_followers(n, chain, was)?;
        }
        match mover {
            Mover::Player => {
                self.link_and_touch(n)?;
                self.set_time(self.clock());
                self.run_named("PlayerPostThink", n)
            }
            Mover::Other => Ok(()),
        }
    }

    /// What a player does before it moves: its command, and `PlayerPreThink`. Whether it moves.
    fn player_begins(&mut self, n: usize, id: ClientId) -> Result<bool, RunError> {
        let Some(slot) = self.server.clients.get(id).filter(|slot| slot.is_active()) else {
            return Ok(false);
        };
        let game = self.game();
        if !slot.is_spawned() {
            match game {
                Game::Quake if !self.is_on("sv_gameplayfix_spawnbeforethinks") => {}
                Game::Quake | Game::QuakeWorld | Game::Hexen2 => return Ok(false),
            }
        }
        if !self.has_connection(id) {
            self.set_float(n, "fixangle", 0.0);
        }
        self.player_think(n, id)?;
        // A program of QuakeWorld's leaves the jump itself to the engine.
        let jumps = match game {
            Game::QuakeWorld => {
                self.float(n, "button2") != 0.0 && self.flags(n) & FL_JUMP_RELEASED != 0
            }
            Game::Quake | Game::Hexen2 => false,
        };
        self.set_time(self.clock());
        self.run_named("PlayerPreThink", n)?;
        let velocity = self.vector(n, "velocity");
        if jumps
            && self.float(n, "button2") == 0.0
            && self.flags(n) & FL_JUMP_RELEASED == 0
            && velocity.z() <= 0.0
        {
            self.set_vector(
                n,
                "velocity",
                velocity.with_z(velocity.z() + QUAKEWORLD_JUMP),
            );
        }
        Ok(true)
    }

    /// The move of `movetype`, cut to a whole number (FTEBI-21.17).
    fn move_by_type(&mut self, n: usize, mover: Mover) -> Result<After, RunError> {
        let kind = int_to_float(float_to_int(self.float(n, "movetype")));
        match (MoveType::from_float(kind), mover) {
            (MoveType::Push, _) => self.move_pusher(n)?,
            (MoveType::None, _) => return self.think(n),
            (MoveType::Noclip | MoveType::AngleNoclip, _) => self.move_through(n, mover)?,
            (MoveType::PushPull, _) => match self.game() {
                Game::Hexen2 => self.move_step(n)?,
                Game::Quake | Game::QuakeWorld => self.move_pusher(n)?,
            },
            (MoveType::Step, _) => self.move_step(n)?,
            (MoveType::Follow, _) => self.move_follower(n)?,
            (MoveType::Fly | MoveType::FlyWorldOnly, Mover::Player) => {
                if self.think(n)? == After::Gone {
                    return Ok(After::Gone);
                }
                self.free_player(n)?;
                self.walk(n)?;
            }
            (
                MoveType::Fly
                | MoveType::FlyWorldOnly
                | MoveType::Swim
                | MoveType::Toss
                | MoveType::Bounce
                | MoveType::BounceMissile
                | MoveType::FlyMissile,
                _,
            ) => self.move_toss(n)?,
            (MoveType::Walk, _) => {
                if self.think(n)? == After::Gone {
                    return Ok(After::Gone);
                }
                self.move_walker(n)?;
                match mover {
                    Mover::Player => {}
                    Mover::Other => self.link_and_touch(n)?,
                }
            }
            (MoveType::WallWalk | MoveType::SixDegrees | MoveType::Other(_), _) => {}
        }
        Ok(After::Stays)
    }

    /// `WPhys_RunNewmis`: a missile that a program of QuakeWorld's just made moves at once.
    pub(super) fn run_new_missile(&mut self) -> Result<(), RunError> {
        let missile = self.edict_of(self.global("newmis").as_i32());
        if missile == 0 || !self.is_on("sv_gameplayfix_multiplethinks") {
            return Ok(());
        }
        self.server.fteqw.frametime = NEW_MISSILE_TIME;
        let world = self.value_of(0);
        self.set_global("newmis", Slot::from_i32(world));
        self.run_entity_fteqw(missile)?;
        self.server.fteqw.frametime = f64::from(self.global("frametime").as_f32());
        Ok(())
    }

    /// `WPhys_CheckVelocity`: a velocity and an origin that are numbers, and a speed of
    /// `sv_maxvelocity` at most (FTEBI-21.19).
    pub(super) fn bound_velocity(&mut self, n: usize) {
        let sane = |v: Vec3| v.map(|part| if is_nan(part) { 0.0 } else { part });
        let origin = sane(self.vector(n, "origin"));
        let mut velocity = sane(self.vector(n, "velocity"));
        let most = self.setting(Setting::MaxVelocity);
        if self.has_quake_players() {
            velocity = velocity.map(|part| {
                if part > most {
                    most
                } else if part < -most {
                    -most
                } else {
                    part
                }
            });
        } else {
            velocity = held_to(velocity, most);
        }
        self.set_vector(n, "origin", origin);
        self.set_vector(n, "velocity", velocity);
    }

    /// `WPhys_RunThink`: the thinks of an entity that are due, one after the other
    /// (FTEBI-21.20).
    pub(super) fn think(&mut self, n: usize) -> Result<After, RunError> {
        for _ in 0..LIMIT_RUNAWAY {
            let nextthink = self.float(n, "nextthink");
            let now = self.clock();
            let end = now + self.server.fteqw.frametime;
            if nextthink <= 0.0 || f64::from(nextthink) > end {
                return Ok(After::Stays);
            }
            // "don't let things stay in the past"
            let time = if f64::from(nextthink) < now {
                double_to_float(now)
            } else {
                nextthink
            };
            self.set_float(n, "nextthink", 0.0);
            self.set_time(f64::from(time));
            self.run_think_function(n)?;
            if self.is_free(n) {
                return Ok(After::Gone);
            }
            if self.float(n, "nextthink") <= time || !self.is_on("sv_gameplayfix_multiplethinks") {
                return Ok(After::Stays);
            }
        }
        Err(self.vm.run_error(ErrorKind::Fatal {
            message: format!("WPhys_RunThink: more than {LIMIT_RUNAWAY} thinks in one move"),
        }))
    }

    /// `SVPR_Event_Think`.
    pub(super) fn run_think_function(&mut self, n: usize) -> Result<(), RunError> {
        let (value, world) = (self.value_of(n), self.value_of(0));
        self.set_global("self", Slot::from_i32(value));
        self.set_global("other", Slot::from_i32(world));
        let think = self.function(n, "think");
        if think != 0 {
            return self.run(think);
        }
        let class = self.string_text(self.entity_raw(n, "classname"));
        let message = [
            b"SSQC entity \"",
            &*class,
            b"\" has nextthink with no think function\n",
        ];
        self.server.con_printf(&message.concat());
        Ok(())
    }

    /// `SVPR_Event_Touch`: `toucher`'s touch, with what it touched and how they met.
    pub(super) fn run_touch(
        &mut self,
        toucher: usize,
        other: usize,
        impact: Option<&Impact>,
    ) -> Result<(), RunError> {
        let touch = self.function(toucher, "touch");
        if touch == 0 || self.solidity(toucher) == Solidity::Not {
            return Ok(());
        }
        let was = (self.global("self"), self.global("other"));
        if let Some(impact) = impact {
            self.set_impact_globals(impact)?;
        }
        let (toucher, other) = (self.value_of(toucher), self.value_of(other));
        self.set_global("self", Slot::from_i32(toucher));
        self.set_global("other", Slot::from_i32(other));
        self.set_time(self.clock());
        self.run(touch)?;
        self.set_global("self", was.0);
        self.set_global("other", was.1);
        Ok(())
    }

    /// `WPhys_Impact`: two entities have met, and each touches the other.
    fn meet(&mut self, n: usize, impact: &Impact) -> Result<(), RunError> {
        let Some(other) = impact.trace.ent else {
            return Ok(());
        };
        self.set_time(self.clock());
        self.run_touch(n, other, Some(impact))?;
        self.run_touch(other, n, Some(impact))
    }

    /// `WPhys_PortalTransform`: takes entity `n` through `portal`. `from` is where it is on this
    /// side, and `rest` the rest of its move; the same two on the other side are returned
    /// (FTEBI-21.21).
    fn through_portal(
        &mut self,
        n: usize,
        portal: usize,
        (from, rest): (Vec3, Vec3),
    ) -> Result<(Vec3, Vec3), RunError> {
        let was = self.global("self");
        let value = self.value_of(portal);
        self.set_global("self", Slot::from_i32(value));
        let transform = self.extra_raw(portal, "camera_transform");
        let mut gravity = self.extra_vector(n, "gravitydir");
        if gravity.is_zero() {
            gravity = gravity.with_z(-1.0);
        }
        let angles = Vec3::from(self.angles(n, "angles"));
        self.set_parms(&[from, angles]);
        self.set_global_vector("v_forward", self.vector(n, "velocity"));
        self.set_global_vector("v_right", rest);
        self.set_global_vector("v_up", gravity);
        self.run(transform)?;
        let from = self.returned_vector();
        let velocity = self.global_vector("v_forward");
        self.set_vector(n, "velocity", velocity);
        let rest = self.global_vector("v_right");
        // Its angles would not hold for a monster with no way down of its own.
        if self.flags(n) & FL_MONSTER != 0 && self.extra_vector(n, "gravitydir").is_zero() {
            self.set_extra_slots(n, "gravitydir", [0.0, 0.0, -1.0].map(Slot::from_f32));
        }
        let is_player = self.player_of(n).is_some();
        let mut angles = self.angles(n, "angles");
        if is_player {
            angles = self.angles(n, "v_angle");
        } else {
            angles[0] = -angles[0];
        }
        self.set_parms(&[from, Vec3::from(angles)]);
        let Axes([forward, left, up]) = Axes::of_angles(angles);
        self.set_global_vector("v_forward", Vec3::from(forward));
        self.set_global_vector("v_right", -Vec3::from(left));
        self.set_global_vector("v_up", Vec3::from(up));
        self.run(transform)?;
        let facing = |name| self.global_vector(name).get();
        let mut angles =
            Axes([facing("v_forward"), Vec3::ZERO.get(), facing("v_up")]).mesh_angles();
        self.set_angles(n, "angles", angles);
        if is_player {
            angles[0] = -angles[0];
            self.set_angles(n, "v_angle", angles);
            self.set_float(n, "fixangle", 1.0);
        }
        self.set_global("self", was);
        Ok((from, rest))
    }

    /// Sets the first parameters, each a vector, of a function the engine is about to run.
    pub(super) fn set_parms(&mut self, parms: &[Vec3]) {
        for (n, parm) in (0..).zip(parms) {
            let Some(first) = ofs_parm(n) else { continue };
            for (part, value) in (i32::from(first)..).zip(parm.get()) {
                // The parameters are always globals.
                let _written = self.vm.machine().set_global(part, Slot::from_f32(value));
            }
        }
    }

    /// The same, of parameters of any type, as each one's slots.
    pub(super) fn set_parm_slots(&mut self, parms: &[[Slot; PROGS_VECTOR_SLOTS]]) {
        for (n, parm) in (0..).zip(parms) {
            let Some(first) = ofs_parm(n) else { continue };
            for (part, value) in (i32::from(first)..).zip(parm) {
                // The parameters are always globals.
                let _written = self.vm.machine().set_global(part, *value);
            }
        }
    }

    /// `G_INT(OFS_RETURN)` after a function the engine ran.
    pub(super) fn returned(&self) -> Slot {
        let first = i32::from(PROGS_OFS_RETURN);
        let slot = self.vm.machine_view().global(first);
        slot.unwrap_or(Slot::ZERO)
    }

    /// `G_VECTOR(OFS_RETURN)` after a function the engine ran.
    pub(super) fn returned_vector(&self) -> Vec3 {
        let first = i32::from(PROGS_OFS_RETURN);
        Vec3::from([0, 1, 2].map(|part| {
            let slot = self.vm.machine_view().global(first.saturating_add(part));
            slot.map_or(0.0, Slot::as_f32)
        }))
    }

    /// The move of entity `n` from where it is to `end`, and on through a portal when it meets
    /// one. The `end` that was reached for, and how far along the first move the portal was.
    fn move_to(
        &mut self,
        n: usize,
        end: Vec3,
        flags: MoveFlags,
    ) -> Result<(Impact, Option<f32>), RunError> {
        let size = self.size_of(n);
        let origin = self.vector(n, "origin");
        let impact = self.world_move((origin, size.mins(), size.maxs(), end), flags, n)?;
        let Some(portal) = impact.trace.ent else {
            return Ok((impact, None));
        };
        if self.solidity(portal) != Solidity::Portal {
            return Ok((impact, None));
        }
        let at = impact.trace.endpos;
        let (from, rest) = self.through_portal(n, portal, (at, end - at))?;
        let line = (from, size.mins(), size.maxs(), from + rest);
        let beyond = self.world_move(line, flags, n)?;
        Ok((beyond, Some(impact.trace.fraction)))
    }

    /// `WPhys_FlyMove`: the move of a solid that slides along what it meets for `time`; what
    /// stopped it, and the last wall that it met (FTEBI-21.22).
    pub(super) fn slide(&mut self, n: usize, time: f32) -> Result<(i32, Option<Impact>), RunError> {
        let down = self.gravity_way(n);
        let touches_once = self.is_on("dpcompat_noretouchground");
        let mut blocked = 0;
        let mut wall = None;
        let mut original = self.vector(n, "velocity");
        let mut primal = original;
        let mut planes: Vec<Vec3> = Vec::new();
        let mut time_left = time;
        for _ in 0..BUMPS {
            let velocity = self.vector(n, "velocity");
            let end = self.vector(n, "origin").scaled_add(time_left, velocity);
            let (impact, portal) = self.move_to(n, end, MoveFlags::NORMAL)?;
            if let Some(fraction) = portal {
                time_left -= time_left * fraction;
                primal = self.vector(n, "velocity");
                original = primal;
                planes.clear();
            }
            let trace = impact.trace;
            if trace.allsolid {
                self.set_vector(n, "velocity", Vec3::ZERO);
                return Ok((BLOCKED_FLOOR | BLOCKED_WALL, wall));
            }
            if trace.fraction > 0.0 {
                self.set_vector(n, "origin", trace.endpos);
                original = self.vector(n, "velocity");
                planes.clear();
            }
            #[expect(
                clippy::float_cmp,
                reason = "spec FTEBI-21.22: FTE tests fraction == 1"
            )]
            let whole = trace.fraction == 1.0;
            if whole {
                break;
            }
            let met = trace.ent.ok_or_else(|| {
                self.vm.run_error(ErrorKind::Host {
                    message: "SV_FlyMove: !trace.ent".to_owned(),
                })
            })?;
            if touches_once {
                let stands_on = self.flags(n) & FL_ONGROUND != 0;
                if !stands_on || self.entity(n, "groundentity") != met {
                    self.meet(n, &impact)?;
                }
            }
            let normal = trace.plane.normal;
            if -down.dot(normal) > FLOOR_NORMAL {
                blocked |= BLOCKED_FLOOR;
                if touches_once || self.solidity(met) == Solidity::Bsp {
                    self.stand_on(n, met);
                }
            }
            if down.dot(normal) == 0.0 {
                blocked |= BLOCKED_WALL;
                wall = Some(impact);
            }
            if !touches_once {
                self.meet(n, &impact)?;
            }
            if self.is_free(n) {
                break;
            }
            time_left -= time_left * trace.fraction;
            if planes.len() >= MAX_CLIP_PLANES {
                self.set_vector(n, "velocity", Vec3::ZERO);
                return Ok((BLOCKED_FLOOR | BLOCKED_WALL, Some(impact)));
            }
            if let Some(first) = planes.first()
                && f64::from((*first - normal).length()) < SAME_PLANE
            {
                continue;
            }
            planes.push(normal);
            // The first of the planes that sliding off leaves the velocity off all the others.
            let slid = planes.iter().enumerate().find_map(|(i, plane)| {
                let slid = slid_off(original, *plane, 1.0);
                let clear = planes
                    .iter()
                    .enumerate()
                    .all(|(j, other)| j == i || slid.dot(*other) >= 0.0);
                clear.then_some(slid)
            });
            let velocity = match (slid, planes.as_slice()) {
                (Some(slid), _) => slid,
                (None, [first, second]) => {
                    let (crease, _) = first.cross(*second).normalize();
                    crease * crease.dot(self.vector(n, "velocity"))
                }
                (None, _) => {
                    self.set_vector(n, "velocity", Vec3::ZERO);
                    return Ok((BLOCKED_STUCK, wall));
                }
            };
            self.set_vector(n, "velocity", velocity);
            if velocity.dot(primal) <= 0.0 {
                self.set_vector(n, "velocity", Vec3::ZERO);
                return Ok((blocked, wall));
            }
        }
        Ok((blocked, wall))
    }

    /// Entity `n` is on the ground, which is entity `ground`.
    pub(super) fn stand_on(&mut self, n: usize, ground: usize) {
        let flags = self.flags(n) | FL_ONGROUND;
        self.set_flags(n, flags);
        self.set_entity(n, "groundentity", ground);
    }

    /// `WPhys_AddGravity`.
    pub(super) fn fall(&mut self, n: usize) {
        let mut scale = self.extra(n, "gravity");
        if scale == 0.0 {
            scale = match self.movetype(n) {
                MoveType::BounceMissile => BOUNCE_MISSILE_GRAVITY,
                _ => 1.0,
            };
        }
        let speed = f64::from(scale * self.setting(Setting::Gravity)) * self.server.fteqw.frametime;
        let velocity = moved_on(self.vector(n, "velocity"), speed, self.gravity_way(n));
        self.set_vector(n, "velocity", velocity);
    }

    /// `WPhys_PushEntity`: moves entity `n` by `push`, and has it touch what it meets
    /// (FTEBI-21.23).
    pub(super) fn push_fteqw(&mut self, n: usize, push: Vec3) -> Result<Impact, RunError> {
        let movetype = self.movetype(n);
        let solid = self.solidity(n);
        let flags = match (movetype, solid) {
            (MoveType::FlyMissile, _) => MoveFlags::MISSILE,
            (_, Solidity::Trigger | Solidity::Not) => MoveFlags::NO_MONSTERS,
            _ => MoveFlags::NORMAL,
        };
        let origin = self.vector(n, "origin");
        let end = origin + push;
        let (mut impact, portal) = self.move_to(n, end, flags)?;
        if let Some(first) = portal {
            impact.trace.fraction = first + (1.0 - first) * impact.trace.fraction;
        }
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-21.23: FTE tests fraction != 1"
        )]
        let stopped = impact.trace.fraction != 1.0;
        let phases = match self.game() {
            Game::Hexen2 => solid == Solidity::Corpse && stopped,
            Game::Quake | Game::QuakeWorld => false,
        };
        let is_alive = |call: &Self, met: usize| {
            call.flags(met) & FL_MONSTER != 0 || call.movetype(met) == MoveType::Walk
        };
        if movetype == MoveType::Swim {
            let liquid = Contents::WATER | Contents::SLIME | Contents::LAVA;
            if !self.map_contents(impact.trace.endpos)?.meets(liquid) {
                impact.trace.endpos = origin;
                impact.trace.fraction = 0.0;
                impact.trace.ent = Some(0);
            }
        } else if phases && impact.trace.ent.is_some_and(|met| is_alive(self, met)) {
            // It goes through the monster that it hits, and hits what is behind it too.
            let size = self.size_of(n);
            let line = (impact.trace.endpos, size.mins(), size.maxs(), end);
            let beyond = self.world_move(line, flags.with(MoveFlags::WORLD_ONLY), n)?;
            self.set_vector(n, "origin", impact.trace.endpos);
            self.link_and_touch(n)?;
            self.meet(n, &impact)?;
            if self.is_free(n) {
                return Ok(impact);
            }
            impact = beyond;
        }
        self.set_vector(n, "origin", impact.trace.endpos);
        self.link_and_touch(n)?;
        self.meet(n, &impact)?;
        Ok(impact)
    }

    /// `WPhys_Physics_Follow`: entity `n` stays where it is on its `aiment` (FTEBI-21.24).
    fn move_follower(&mut self, n: usize) -> Result<(), RunError> {
        if self.think(n)? == After::Gone {
            return Ok(());
        }
        let leader = self.entity(n, "aiment");
        let place = self.vector(n, "view_ofs");
        // The leader's angles when the two were joined.
        let joined = self.extra_vector(n, "punchangle").get();
        let angles = self.angles(leader, "angles");
        let turned = Vec3::from(joined) != Vec3::from(angles);
        let on_leader = if turned {
            let axes = |angles| Axes::of_mesh_angles(angles).0.map(Vec3::from);
            let [forward, left, up] = axes(joined);
            let along = forward * place.x() - left * place.y() + up * place.z();
            let [forward, left, up] = axes(angles);
            Vec3::new(along.dot(forward), -along.dot(left), along.dot(up))
        } else {
            place
        };
        self.set_vector(n, "origin", self.vector(leader, "origin") + on_leader);
        let angles = Vec3::from(angles) + Vec3::from(self.angles(n, "v_angle"));
        self.set_angles(n, "angles", angles.get());
        self.link_and_touch(n)
    }

    /// Turns entity `n` by its `avelocity`.
    fn spin(&mut self, n: usize) {
        let turning = Vec3::from(self.angles(n, "avelocity"));
        let frametime = self.server.fteqw.frametime;
        let angles = moved_on(Vec3::from(self.angles(n, "angles")), frametime, turning);
        self.set_angles(n, "angles", angles.get());
    }

    /// `WPhys_Physics_Noclip` (FTEBI-21.17).
    fn move_through(&mut self, n: usize, mover: Mover) -> Result<(), RunError> {
        if self.think(n)? == After::Gone {
            return Ok(());
        }
        self.spin(n);
        let (origin, velocity) = (self.vector(n, "origin"), self.vector(n, "velocity"));
        let mut end = moved_on(origin, self.server.fteqw.frametime, velocity);
        if mover == Mover::Player {
            let size = self.size_of(n);
            let line = (origin, size.mins(), size.maxs(), end);
            let trace = self.world_move(line, MoveFlags::NO_MONSTERS, n)?.trace;
            if let Some(portal) = trace.ent
                && self.solidity(portal) == Solidity::Portal
            {
                let rest = end - trace.endpos;
                let (from, rest) = self.through_portal(n, portal, (trace.endpos, rest))?;
                end = from + rest;
            }
        }
        self.set_vector(n, "origin", end);
        self.link(n)
    }

    /// `WPhys_CheckWaterTransition` (FTEBI-21.25).
    fn cross_water(&mut self, n: usize) -> Result<(), RunError> {
        let contents = self.map_contents(self.vector(n, "origin"))?;
        let now = contents.liquid();
        let was = self.float(n, "watertype");
        let (wet, dry) = (now.to_float(), LeafContents::Empty.to_float());
        if was == 0.0 {
            self.set_float(n, "watertype", wet);
            self.set_float(n, "waterlevel", 1.0);
            return Ok(());
        }
        #[expect(clippy::float_cmp, reason = "spec FTEBI-21.25: FTE compares watertype")]
        let (same, was_dry) = (was == wet, was == dry);
        let transition = self.extra_raw(n, "contentstransition");
        if !same && transition != 0 {
            let value = self.value_of(n);
            self.set_global("self", Slot::from_i32(value));
            self.set_time(self.clock());
            let old = int_to_float(float_to_int(was));
            self.set_parms(&[Vec3::new(old, 0.0, 0.0), Vec3::new(wet, 0.0, 0.0)]);
            self.run(transition)?;
            self.set_float(n, "watertype", wet);
            self.set_float(n, "waterlevel", 1.0);
            return Ok(());
        }
        let is_wet = now != LeafContents::Empty;
        if is_wet == was_dry {
            self.named_sound(n, "sv_sound_watersplash", "misc/h2ohit1.wav")?;
        }
        self.set_float(n, "watertype", wet);
        self.set_float(n, "waterlevel", if is_wet { 1.0 } else { wet });
        Ok(())
    }

    /// The sound that a setting names, or `otherwise` when the console has no such setting; none
    /// for an empty one.
    fn named_sound(&mut self, n: usize, name: &str, otherwise: &str) -> Result<(), RunError> {
        let cvars = &self.server.builtins.engine().cvars;
        let sample = cvars.text(name).unwrap_or(otherwise).to_owned();
        if sample.is_empty() {
            return Ok(());
        }
        self.sound(EdictNumber::new(n), &sample)
    }

    /// `WPhys_Physics_Toss`: what is thrown, flies or bounces (FTEBI-21.26).
    fn move_toss(&mut self, n: usize) -> Result<(), RunError> {
        self.bound_velocity(n);
        if self.think(n)? == After::Gone {
            return Ok(());
        }
        let down = self.gravity_way(n);
        if self.flags(n) & FL_ONGROUND != 0 {
            if -down.dot(self.vector(n, "velocity")) >= LEAVES_GROUND {
                self.set_flags(n, self.flags(n) & !FL_ONGROUND);
            } else {
                let ground = self.entity(n, "groundentity");
                let falls = self.setting_named("sv_gameplayfix_noairborncorpse", 0.0) != 0.0;
                if !falls || !self.is_free(ground) {
                    return Ok(());
                }
            }
        }
        if !matches!(
            self.movetype(n),
            MoveType::Fly
                | MoveType::FlyWorldOnly
                | MoveType::FlyMissile
                | MoveType::BounceMissile
                | MoveType::Swim
        ) {
            self.fall(n);
        }
        self.spin(n);
        let velocity = DVec3::from(self.vector(n, "velocity"));
        let push = (velocity * self.server.fteqw.frametime).to_f32();
        if push.dot(push) == 0.0 {
            // What a program moves with setorigin still meets the path corners it comes to.
            if self.float(n, "solid") != 0.0 && self.float(n, "nextthink") != 0.0 {
                self.link_and_touch(n)?;
            }
            return Ok(());
        }
        let mut trace = self.push_fteqw(n, push)?.trace;
        if trace.allsolid
            && self.is_on("sv_gameplayfix_trappedwithin")
            && !matches!(self.solidity(n), Solidity::Not | Solidity::Trigger)
        {
            trace.fraction = 0.0;
            trace.plane.normal = -down;
        }
        #[expect(
            clippy::float_cmp,
            reason = "spec FTEBI-21.26: FTE tests fraction == 1"
        )]
        let whole = trace.fraction == 1.0;
        let Some(met) = trace.ent.filter(|_| !whole && !self.is_free(n)) else {
            return Ok(());
        };
        let movetype = self.movetype(n);
        let kept = self.extra(n, "bouncefactor");
        let overbounce = match movetype {
            MoveType::Bounce | MoveType::BounceMissile if kept != 0.0 => 1.0 + kept,
            MoveType::Bounce => BOUNCE,
            MoveType::BounceMissile => BOUNCE_MISSILE,
            _ => 1.0,
        };
        let normal = trace.plane.normal;
        let velocity = if overbounce == 0.0 {
            self.vector(n, "velocity")
        } else {
            slid_off(self.vector(n, "velocity"), normal, overbounce)
        };
        self.set_vector(n, "velocity", velocity);
        if -down.dot(normal) > FLOOR_NORMAL && movetype != MoveType::BounceMissile {
            let stop = self.extra(n, "bouncestop");
            let lands = if stop == 0.0 {
                LANDS
            } else {
                let gravity = Some(self.extra(n, "gravity")).filter(|scale| *scale != 0.0);
                stop * (self.setting(Setting::Gravity) * gravity.unwrap_or(1.0))
            };
            let speed = if self.is_on("sv_gameplayfix_grenadebouncedownslopes") {
                normal.dot(velocity)
            } else {
                -down.dot(velocity)
            };
            if speed < lands || movetype != MoveType::Bounce {
                self.stand_on(n, met);
                self.set_vector(n, "velocity", Vec3::ZERO);
                self.set_angles(n, "avelocity", Vec3::ZERO.get());
            }
        }
        self.cross_water(n)
    }

    /// `WPhys_Physics_Step`: what stands, and falls when nothing holds it (FTEBI-21.27).
    fn move_step(&mut self, n: usize) -> Result<(), RunError> {
        let was = self.vector(n, "origin");
        let down = self.gravity_way(n);
        let mut flags = self.flags(n);
        let falling = down.dot(self.vector(n, "velocity"));
        if -falling >= LEAVES_GROUND && flags & FL_ONGROUND != 0 {
            flags &= !FL_ONGROUND;
            self.set_flags(n, flags);
        }
        let falls = if flags & FL_SWIM != 0 {
            self.float(n, "waterlevel") <= 0.0
        } else {
            flags & (FL_ONGROUND | FL_FLY) == 0
        };
        if falls {
            let gravity = f64::from(self.setting(Setting::Gravity));
            let hard = f64::from(-falling) < gravity * HARD_LANDING;
            self.fall(n);
            self.bound_velocity(n);
            let time = double_to_float(self.server.fteqw.frametime);
            self.slide(n, time)?;
            self.link_and_touch(n)?;
            let silent = match self.game() {
                Game::Hexen2 => self.flags(n) & FL_MONSTER != 0,
                Game::Quake | Game::QuakeWorld => false,
            };
            if self.flags(n) & FL_ONGROUND != 0 && hard && !silent {
                self.named_sound(n, "sv_sound_land", "demon/dland2.wav")?;
            }
        }
        self.think(n)?;
        if self.vector(n, "origin") != was {
            self.cross_water(n)?;
        }
        Ok(())
    }

    /// `WPhys_MoveChain`: what is chained to entity `n` moves and turns as it did
    /// (FTEBI-21.28).
    fn move_followers(
        &mut self,
        n: usize,
        first: usize,
        (origin, angles): (Vec3, [f32; 3]),
    ) -> Result<(), RunError> {
        let step = self.vector(n, "origin") - origin;
        let turn = Vec3::from(self.angles(n, "angles")) - Vec3::from(angles);
        let moved = step.dot(step) != 0.0;
        if !moved && turn.dot(turn) == 0.0 {
            return Ok(());
        }
        let mut next = first;
        for _ in 0..CHAIN {
            if next == 0 || self.is_free(next) {
                break;
            }
            if self.flags(next) & FL_MOVE_CHAIN_ANGLE != 0 {
                let angles = Vec3::from(self.angles(next, "angles")) + turn;
                self.set_angles(next, "angles", angles.get());
            }
            if moved {
                self.set_vector(next, "origin", self.vector(next, "origin") + step);
                self.link(next)?;
                let chainmoved = self.extra_raw(next, "chainmoved");
                if chainmoved != 0 {
                    let (value, leader) = (self.value_of(next), self.value_of(n));
                    self.set_global("self", Slot::from_i32(value));
                    self.set_global("other", Slot::from_i32(leader));
                    self.run(chainmoved)?;
                }
            }
            next = self.edict_of(self.extra_raw(next, "movechain"));
        }
        Ok(())
    }

    /// `WPhys_Trace_Toss`: where entity `n` would come down if it was thrown now, past entity
    /// `ignored` (FTEBI-21.29).
    pub(super) fn trace_toss(&mut self, n: usize, ignored: usize) -> Result<Impact, RunError> {
        let mut gravity = self.extra(n, "gravity");
        if gravity == 0.0 {
            gravity = 1.0;
        }
        let toss = Toss {
            gravity,
            most: self.setting(Setting::MaxVelocity),
            origin: self.vector(n, "origin"),
            velocity: self.vector(n, "velocity"),
        };
        self.bound_velocity(n);
        self.toss(n, ignored, toss)
    }

    /// A box thrown as entity `n` is, until it meets something but entity `ignored`.
    pub(super) fn toss(
        &mut self,
        n: usize,
        ignored: usize,
        toss: Toss,
    ) -> Result<Impact, RunError> {
        let Toss {
            gravity,
            most,
            mut origin,
            mut velocity,
        } = toss;
        let fall = f64::from(self.setting(Setting::Gravity)) * TOSS_TIME;
        let gravity = double_to_float(f64::from(gravity) * fall);
        let size = self.size_of(n);
        let mut impact = Impact::unmoved(origin);
        for _ in 0..TOSS_STEPS {
            velocity = velocity.with_z(velocity.z() - gravity);
            let end = moved_on(origin, TOSS_TIME, velocity);
            let line = (origin, size.mins(), size.maxs(), end);
            impact = self.world_move(line, MoveFlags::NORMAL, n)?;
            origin = impact.trace.endpos;
            if impact.trace.fraction < 1.0 && impact.trace.ent.is_some_and(|met| met != ignored) {
                break;
            }
            velocity = held_to(velocity, most);
        }
        impact.trace.fraction = 0.0;
        Ok(impact)
    }
}

/// How a thing is thrown: its share of the gravity, its top speed, and how it starts.
#[derive(Clone, Copy, Debug)]
pub(super) struct Toss {
    pub(super) gravity: f32,
    pub(super) most: f32,
    pub(super) origin: Vec3,
    pub(super) velocity: Vec3,
}

/// `velocity` at a speed of `most` at most.
fn held_to(velocity: Vec3, most: f32) -> Vec3 {
    let speed = velocity.length();
    if speed > most {
        velocity * (most / speed)
    } else {
        velocity
    }
}
