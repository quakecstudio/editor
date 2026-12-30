// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_phys.c, SV_Physics, SV_RunThink, SV_Physics_None, SV_Physics_Noclip, SV_Physics_Pusher, SV_PushMove, SV_PushEntity, SV_Physics_Toss, SV_CheckWaterTransition, SV_Physics_Step, SV_Impact, ClipVelocity, SV_CheckVelocity, SV_AddGravity, SV_FlyMove, SV_Physics_Client

//! How everything but a player's own move is moved (`docs/spec/engine/physics.md`).
//! [`ServerCall::physics`] goes through the entities in order. Each one thinks when its time has
//! come, and moves by its `movetype`: a door pushes, a grenade bounces, an item falls.

use qc_builtins::engine_state::EngineProfile;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::convert::{double_to_float, float_to_int};
use qc_vm::{ErrorKind, LIMIT_RUNAWAY, RunError};
use qs_units::{Axis, Vec3};

use crate::collision::{CONTENTS_EMPTY, CONTENTS_WATER, FL_MONSTER, MoveKind, Solid, Trace};
use crate::messages::builtins::SoundStart;
use crate::messages::{LERP_FINISH_STEPS, TENTH_STEPS, ThinkInterval, ThinkMark};
use crate::protocol::{DEFAULT_SOUND_PACKET_VOLUME, q_rint};
use crate::server::{FL_ONGROUND, ServerCall};
use crate::settings::Setting;
use crate::world::SOLID_BSP;

pub(crate) mod hexen2;
pub(crate) mod quakeworld;

/// What stopped a move, a sum of these: a floor, a wall or a step, and two planes at once, which
/// leave it nowhere to go (PHYS-7).
pub(crate) const BLOCKED_FLOOR: i32 = 1;
pub(crate) const BLOCKED_WALL: i32 = 2;
/// Id's 7, a move that cannot go on (PHYS-7, PHYS-8.6).
pub(crate) const BLOCKED_STUCK: i32 = 7;
/// `STOP_EPSILON` (PHYS-6.2).
const STOP_EPSILON: f32 = 0.1;
/// `MAX_CLIP_PLANES` (PHYS-7.3).
const MAX_CLIP_PLANES: usize = 5;
/// `numbumps` (PHYS-7.1).
const BUMPS: usize = 4;
/// A plane is a floor when its normal's z is above this (PHYS-4.3, PHYS-7.2).
pub(crate) const FLOOR_NORMAL: f32 = 0.7;
/// `backoff = 1.5` for `MOVETYPE_BOUNCE` (PHYS-4.3).
const BOUNCE: f32 = 1.5;
/// `backoff = 2.0` for Hexen II's `MOVETYPE_BOUNCEMISSILE` (H2-12.7).
const H2_BOUNCE_MISSILE: f32 = 2.0;
/// A bouncer lands below this upward speed (PHYS-4.3).
const LAND_SPEED: f32 = 60.0;
/// `sv_gravity*-0.1`: a fall faster than this lands with a sound (PHYS-5.1).
pub(crate) const HARD_LANDING: f64 = -0.1;

/// An entity's `movetype` (PHYS-1.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MoveType {
    /// `MOVETYPE_NONE`.
    None,
    /// FTEQW's `MOVETYPE_ANGLENOCLIP`, which is `MOVETYPE_NOCLIP` to it (FTEBI-21.17).
    AngleNoclip,
    /// FTEQW's `MOVETYPE_FLY_WORLDONLY` (FTEBI-21.17).
    FlyWorldOnly,
    /// FTEQW's `MOVETYPE_WALLWALK` and `MOVETYPE_6DOF` (FTEBI-21.17).
    WallWalk,
    SixDegrees,
    /// `MOVETYPE_WALK`, the player's.
    Walk,
    /// `MOVETYPE_STEP`, a walking monster's.
    Step,
    /// `MOVETYPE_FLY`.
    Fly,
    /// `MOVETYPE_TOSS`.
    Toss,
    /// `MOVETYPE_PUSH`, a door's or a platform's.
    Push,
    /// `MOVETYPE_NOCLIP`.
    Noclip,
    /// `MOVETYPE_FLYMISSILE`.
    FlyMissile,
    /// `MOVETYPE_BOUNCE`.
    Bounce,
    /// Hexen II's `MOVETYPE_BOUNCEMISSILE`, "bounce w/o gravity" (H2-12.1); in Quake, a bad
    /// movetype.
    BounceMissile,
    /// Hexen II's `MOVETYPE_FOLLOW`, which its server calls a bad movetype (H2-12.1).
    Follow,
    /// Hexen II's `MOVETYPE_PUSHPULL`, "pushable/pullable object", moved as a step (H2-12.1).
    PushPull,
    /// Hexen II's `MOVETYPE_SWIM`, "should keep the object in water" (H2-12.1).
    Swim,
    /// Any other value.
    Other(f32),
}

/// The `movetype` values (EDICT-4.1).
const MOVETYPE_NONE: f32 = 0.0;
const MOVETYPE_WALK: f32 = 3.0;
const MOVETYPE_STEP: f32 = 4.0;
const MOVETYPE_FLY: f32 = 5.0;
const MOVETYPE_TOSS: f32 = 6.0;
const MOVETYPE_PUSH: f32 = 7.0;
const MOVETYPE_NOCLIP: f32 = 8.0;
const MOVETYPE_FLYMISSILE: f32 = 9.0;
const MOVETYPE_BOUNCE: f32 = 10.0;
/// Hexen II's `movetype` values (H2-12.1).
const MOVETYPE_BOUNCEMISSILE: f32 = 11.0;
const MOVETYPE_FOLLOW: f32 = 12.0;
const MOVETYPE_PUSHPULL: f32 = 13.0;
const MOVETYPE_SWIM: f32 = 14.0;
/// FTEQW's `movetype` values (FTEBI-21.17).
const MOVETYPE_ANGLENOCLIP: f32 = 1.0;
const MOVETYPE_FLY_WORLDONLY: f32 = 33.0;
const MOVETYPE_6DOF: f32 = 30.0;
const MOVETYPE_WALLWALK: f32 = 31.0;

impl MoveType {
    pub(crate) fn from_float(value: f32) -> Self {
        let whole = |n: f32| value.to_bits() == n.to_bits();
        match () {
            () if whole(MOVETYPE_NONE) || whole(-MOVETYPE_NONE) => Self::None,
            () if whole(MOVETYPE_ANGLENOCLIP) => Self::AngleNoclip,
            () if whole(MOVETYPE_FLY_WORLDONLY) => Self::FlyWorldOnly,
            () if whole(MOVETYPE_WALLWALK) => Self::WallWalk,
            () if whole(MOVETYPE_6DOF) => Self::SixDegrees,
            () if whole(MOVETYPE_WALK) => Self::Walk,
            () if whole(MOVETYPE_STEP) => Self::Step,
            () if whole(MOVETYPE_FLY) => Self::Fly,
            () if whole(MOVETYPE_TOSS) => Self::Toss,
            () if whole(MOVETYPE_PUSH) => Self::Push,
            () if whole(MOVETYPE_NOCLIP) => Self::Noclip,
            () if whole(MOVETYPE_FLYMISSILE) => Self::FlyMissile,
            () if whole(MOVETYPE_BOUNCE) => Self::Bounce,
            () if whole(MOVETYPE_BOUNCEMISSILE) => Self::BounceMissile,
            () if whole(MOVETYPE_FOLLOW) => Self::Follow,
            () if whole(MOVETYPE_PUSHPULL) => Self::PushPull,
            () if whole(MOVETYPE_SWIM) => Self::Swim,
            () => Self::Other(value),
        }
    }

    /// The `movetype` value that is this one.
    pub(crate) const fn to_float(self) -> f32 {
        match self {
            Self::None => MOVETYPE_NONE,
            Self::AngleNoclip => MOVETYPE_ANGLENOCLIP,
            Self::FlyWorldOnly => MOVETYPE_FLY_WORLDONLY,
            Self::WallWalk => MOVETYPE_WALLWALK,
            Self::SixDegrees => MOVETYPE_6DOF,
            Self::Walk => MOVETYPE_WALK,
            Self::Step => MOVETYPE_STEP,
            Self::Fly => MOVETYPE_FLY,
            Self::Toss => MOVETYPE_TOSS,
            Self::Push => MOVETYPE_PUSH,
            Self::Noclip => MOVETYPE_NOCLIP,
            Self::FlyMissile => MOVETYPE_FLYMISSILE,
            Self::Bounce => MOVETYPE_BOUNCE,
            Self::BounceMissile => MOVETYPE_BOUNCEMISSILE,
            Self::Follow => MOVETYPE_FOLLOW,
            Self::PushPull => MOVETYPE_PUSHPULL,
            Self::Swim => MOVETYPE_SWIM,
            Self::Other(value) => value,
        }
    }
}

/// A sound the server started, `SV_StartSound`: the entity and the sample's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sound {
    /// The entity it comes from.
    pub entity: usize,
    /// The sample, such as `misc/h2ohit1.wav`.
    pub sample: String,
}

impl ServerCall<'_, '_, '_> {
    pub(crate) fn movetype(&self, n: usize) -> MoveType {
        MoveType::from_float(self.float(n, "movetype"))
    }

    pub(crate) fn solid(&self, n: usize) -> Solid {
        Solid::from_float(self.float(n, "solid"))
    }

    pub(crate) fn is_free(&self, n: usize) -> bool {
        self.vm
            .machine_view()
            .edicts()
            .is_free(EdictNumber::new(n))
            .unwrap_or(true)
    }

    pub(crate) fn run(&mut self, function: i32) -> Result<(), RunError> {
        self.vm.execute_program(self.server, function)
    }

    pub(crate) fn function(&self, n: usize, name: &str) -> i32 {
        self.entity_raw(n, name)
    }

    pub(crate) fn set_time(&mut self, time: f64) {
        self.set_global("time", Slot::from_f32(double_to_float(time)));
    }

    pub(crate) fn clock(&self) -> f64 {
        self.server.builtins.engine().clock
    }

    /// `SV_Physics` (PHYS-1).
    pub(crate) fn physics(&mut self, frametime: f64, clients: &[bool]) -> Result<(), RunError> {
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => {}
            EngineProfile::Fteqw => return self.physics_fteqw(frametime),
        }
        let world = self.value_of(0);
        self.set_global("self", Slot::from_i32(world));
        self.set_global("other", Slot::from_i32(world));
        self.set_time(self.clock());
        let start = self.global("StartFrame").as_i32();
        self.run(start)?;
        self.run_threads()?;
        let hexen2 = match self.game() {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        // H2-12.6: `sv_player`, the last client `SV_RunClients` ran.
        let sv_player = clients
            .iter()
            .rposition(|&active| active)
            .map_or(0, |c| c.saturating_add(1));
        let mut n = 0;
        while n < self.vm.machine_view().edicts().num_edicts() {
            if !self.is_free(n) {
                // H2-12.2: the chain is read before the entity moves.
                let chain = if hexen2 { self.chain_start(n) } else { None };
                if self.global("force_retouch").as_f32() != 0.0 {
                    self.link_and_touch(n)?;
                }
                let client = n.checked_sub(1).filter(|&c| c < clients.len());
                match (client, self.movetype(n)) {
                    // PHYS-8.1: an unconnected slot does nothing.
                    (Some(slot), _) => {
                        if clients.get(slot).copied().unwrap_or(false) {
                            self.physics_client(n, frametime, sv_player)?;
                        }
                    }
                    (None, MoveType::Push) => self.physics_pusher(n, frametime)?,
                    (None, MoveType::None) => {
                        self.run_think(n, frametime)?;
                    }
                    (None, MoveType::Noclip) => self.physics_noclip(n, frametime)?,
                    (None, MoveType::Step) => self.physics_step(n, frametime)?,
                    (
                        None,
                        MoveType::Toss | MoveType::Bounce | MoveType::Fly | MoveType::FlyMissile,
                    ) => self.physics_toss(n, frametime)?,
                    // H2-12.1
                    (None, MoveType::PushPull) if hexen2 => self.physics_step(n, frametime)?,
                    (None, MoveType::BounceMissile | MoveType::Swim) if hexen2 => {
                        self.physics_toss(n, frametime)?;
                    }
                    (
                        None,
                        other @ (MoveType::Walk
                        | MoveType::AngleNoclip
                        | MoveType::FlyWorldOnly
                        | MoveType::WallWalk
                        | MoveType::SixDegrees
                        | MoveType::BounceMissile
                        | MoveType::Follow
                        | MoveType::PushPull
                        | MoveType::Swim
                        | MoveType::Other(_)),
                    ) => {
                        let value = float_to_int(other.to_float());
                        return Err(self.vm.run_error(ErrorKind::Fatal {
                            message: format!("SV_Physics: bad movetype {value}"),
                        }));
                    }
                }
                if let Some(chain) = chain {
                    self.move_chain(n, chain)?;
                }
                self.mark_send_interval(n);
            }
            n = n.saturating_add(1);
        }
        let retouch = self.global("force_retouch").as_f32();
        if retouch != 0.0 {
            self.set_global("force_retouch", Slot::from_f32(retouch - 1.0));
        }
        let clock = self.clock() + frametime;
        self.server.builtins.engine_mut().clock = clock;
        Ok(())
    }

    /// QuakeSpasm's `sendinterval` after an entity's physics (NET-6.9): "capture interval to
    /// nextthink here and send it to client for better lerp timing, but only if interval is
    /// not 0.1 (which client assumes)".
    fn mark_send_interval(&mut self, ent: usize) {
        let mark = self.server.messages.think(ent);
        let nextthink = self.float(ent, "nextthink");
        let movetype = self.movetype(ent);
        #[expect(
            clippy::float_cmp,
            reason = "spec NET-6.9: a frame that is not exactly the one before the think"
        )]
        let animated = self.float(ent, "frame") != mark.frame;
        let send = !self.is_free(ent)
            && f64::from(nextthink) > self.clock()
            && (matches!(movetype, MoveType::Step | MoveType::Walk) || animated)
            && {
                let steps = q_rint((nextthink - mark.time) * LERP_FINISH_STEPS);
                (0..=i32::from(u8::MAX)).contains(&steps) && !TENTH_STEPS.contains(&steps)
            };
        let interval = if send {
            ThinkInterval::Sent
        } else {
            ThinkInterval::Assumed
        };
        self.server.messages.set_send_interval(ent, interval);
    }

    /// `SV_RunThink`: whether the entity is still in use (PHYS-2.1), Hexen II's too
    /// (H2-12.10). QuakeWorld's thinks again
    /// while its next think still falls in the frame (QW-6.1), up to [`LIMIT_RUNAWAY`] thinks,
    /// past which the move fails where id's server would loop forever (QW-6.8).
    pub(crate) fn run_think(&mut self, ent: usize, frametime: f64) -> Result<bool, RunError> {
        for _ in 0..LIMIT_RUNAWAY {
            if !self.think_once(ent, frametime)? {
                return Ok(true);
            }
            if self.is_free(ent) {
                return Ok(false);
            }
            // H2-12.10: Hexen II's thinks once, as Quake's.
            match self.game() {
                Game::Quake | Game::Hexen2 => {
                    return Ok(true);
                }
                Game::QuakeWorld => {}
            }
        }
        Err(self.vm.run_error(ErrorKind::Fatal {
            message: format!("SV_RunThink: more than {LIMIT_RUNAWAY} thinks in one move"),
        }))
    }

    /// One think of `SV_RunThink`, when one is due this frame: whether it ran (PHYS-2.1).
    fn think_once(&mut self, ent: usize, frametime: f64) -> Result<bool, RunError> {
        let nextthink = self.float(ent, "nextthink");
        let now = self.clock();
        if nextthink <= 0.0 || f64::from(nextthink) > now + frametime {
            return Ok(false);
        }
        // "don't let things stay in the past"
        let time = if f64::from(nextthink) < now {
            double_to_float(now)
        } else {
            nextthink
        };
        // NET-6.9: QuakeSpasm keeps the think's time and the frame before it.
        let frame = self.float(ent, "frame");
        self.server
            .messages
            .set_think(ent, ThinkMark { time, frame });
        self.set_float(ent, "nextthink", 0.0);
        self.set_global("time", Slot::from_f32(time));
        let value = self.value_of(ent);
        let world = self.value_of(0);
        self.set_global("self", Slot::from_i32(value));
        self.set_global("other", Slot::from_i32(world));
        let think = self.function(ent, "think");
        self.run(think)?;
        Ok(true)
    }

    /// `SV_Physics_Noclip` (PHYS-2.3).
    fn physics_noclip(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        if !self.run_think(ent, frametime)? {
            return Ok(());
        }
        let t = double_to_float(frametime);
        let angles = turned(self.angles(ent, "angles"), t, self.angles(ent, "avelocity"));
        self.set_angles(ent, "angles", angles);
        let origin = self
            .vector(ent, "origin")
            .scaled_add(t, self.vector(ent, "velocity"));
        self.set_vector(ent, "origin", origin);
        self.link(ent)
    }

    /// `SV_Physics_Pusher` (PHYS-3.1).
    fn physics_pusher(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        let oldltime = self.float(ent, "ltime");
        let thinktime = self.float(ent, "nextthink");
        // PHYS-9.7: `thinktime < ent->v.ltime + host_frametime` is compared in double, and
        // `movetime = host_frametime` stored as a float.
        let movetime = if f64::from(thinktime) < f64::from(oldltime) + frametime {
            (thinktime - oldltime).max(0.0)
        } else {
            double_to_float(frametime)
        };
        // H2-12.5: a Hexen II pusher with an angular velocity turns.
        let turning = match self.game() {
            Game::Hexen2 => self.angles(ent, "avelocity").iter().any(|&v| v != 0.0),
            Game::Quake | Game::QuakeWorld => false,
        };
        if movetime != 0.0 {
            if turning {
                self.push_rotate(ent, movetime)?;
            } else {
                self.push_move(ent, movetime)?;
            }
        }
        if thinktime > oldltime && thinktime <= self.float(ent, "ltime") {
            self.set_float(ent, "nextthink", 0.0);
            self.set_time(self.clock());
            let value = self.value_of(ent);
            let world = self.value_of(0);
            self.set_global("self", Slot::from_i32(value));
            self.set_global("other", Slot::from_i32(world));
            let think = self.function(ent, "think");
            self.run(think)?;
        }
        Ok(())
    }

    /// The `solid` that `pusher` has once it has pushed something: `SOLID_BSP`, as id sets it, or
    /// what it has now when its model is no brush model (PHYS-3.7).
    fn solid_after_push(&self, pusher: usize) -> f32 {
        let model = self
            .server
            .collision
            .model(self.float(pusher, "modelindex"));
        model.map_or_else(|| self.float(pusher, "solid"), |_| SOLID_BSP)
    }

    /// `SV_PushMove` (PHYS-3.2 to PHYS-3.5).
    fn push_move(&mut self, pusher: usize, movetime: f32) -> Result<(), RunError> {
        let velocity = self.vector(pusher, "velocity");
        let ltime = self.float(pusher, "ltime");
        if velocity.is_zero() {
            self.set_float(pusher, "ltime", ltime + movetime);
            return Ok(());
        }
        let step = velocity * movetime;
        let mins = self.vector(pusher, "absmin") + step;
        let maxs = self.vector(pusher, "absmax") + step;
        let pushorig = self.vector(pusher, "origin");
        self.set_vector(pusher, "origin", pushorig + step);
        self.set_float(pusher, "ltime", ltime + movetime);
        self.link(pusher)?;
        let mut moved: Vec<(usize, Vec3)> = Vec::new();
        let mut check = 1;
        while check < self.vm.machine_view().edicts().num_edicts() {
            let n = check;
            check = check.saturating_add(1);
            if self.is_free(n)
                || matches!(
                    self.movetype(n),
                    MoveType::Push | MoveType::None | MoveType::Noclip
                )
            {
                continue;
            }
            let riding =
                self.flags(n) & FL_ONGROUND != 0 && self.entity(n, "groundentity") == pusher;
            if !riding {
                let (absmin, absmax) = (self.vector(n, "absmin"), self.vector(n, "absmax"));
                let apart = Axis::ALL.iter().any(|&axis| absmin[axis] >= maxs[axis])
                    || Axis::ALL.iter().any(|&axis| absmax[axis] <= mins[axis]);
                if apart || !self.is_stuck(n)? {
                    continue;
                }
            }
            if self.movetype(n) != MoveType::Walk {
                let flags = self.flags(n) & !FL_ONGROUND;
                self.set_flags(n, flags);
            }
            let entorig = self.vector(n, "origin");
            moved.push((n, entorig));
            let solid = self.solid_after_push(pusher);
            self.set_float(pusher, "solid", 0.0);
            self.push_entity(n, step)?;
            self.set_float(pusher, "solid", solid);
            if self.is_stuck(n)? {
                let (mins_n, maxs_n) = (self.vector(n, "mins"), self.vector(n, "maxs"));
                if mins_n.x().to_bits() == maxs_n.x().to_bits() {
                    continue;
                }
                if !self.solid(n).clips() {
                    // "corpse"
                    let flat = Vec3::new(0.0, 0.0, mins_n.z());
                    self.set_vector(n, "mins", flat);
                    self.set_vector(n, "maxs", flat);
                    continue;
                }
                self.set_vector(n, "origin", entorig);
                self.link_and_touch(n)?;
                self.set_vector(pusher, "origin", pushorig);
                self.link(pusher)?;
                let ltime = self.float(pusher, "ltime");
                self.set_float(pusher, "ltime", ltime - movetime);
                let blocked = self.function(pusher, "blocked");
                if blocked != 0 {
                    let (p, o) = (self.value_of(pusher), self.value_of(n));
                    self.set_global("self", Slot::from_i32(p));
                    self.set_global("other", Slot::from_i32(o));
                    self.run(blocked)?;
                }
                for (m, from) in moved {
                    self.set_vector(m, "origin", from);
                    self.link(m)?;
                }
                return Ok(());
            }
        }
        Ok(())
    }

    /// `SV_PushEntity` (PHYS-3.6), Hexen II's its own (H2-12.4).
    pub(crate) fn push_entity(&mut self, ent: usize, push: Vec3) -> Result<Trace, RunError> {
        match self.game() {
            Game::Hexen2 => {
                return self.push_entity_hexen2(ent, push);
            }
            Game::Quake | Game::QuakeWorld => {}
        }
        let origin = self.vector(ent, "origin");
        let end = origin + push;
        let kind = if self.movetype(ent) == MoveType::FlyMissile {
            MoveKind::Missile
        } else if !self.solid(ent).clips() {
            MoveKind::NoMonsters
        } else {
            MoveKind::Normal
        };
        let line = (
            origin,
            self.vector(ent, "mins"),
            self.vector(ent, "maxs"),
            end,
        );
        let trace = self.trace(line, kind, ent)?;
        self.set_vector(ent, "origin", trace.endpos);
        self.link_and_touch(ent)?;
        if let Some(hit) = trace.ent {
            self.impact(ent, hit)?;
        }
        Ok(trace)
    }

    /// `SV_Impact` (PHYS-6.1).
    fn impact(&mut self, e1: usize, e2: usize) -> Result<(), RunError> {
        let (old_self, old_other) = (self.global("self"), self.global("other"));
        self.set_time(self.clock());
        for (a, b) in [(e1, e2), (e2, e1)] {
            let touch = self.function(a, "touch");
            if touch != 0 && self.solid(a) != Solid::Not {
                let (va, vb) = (self.value_of(a), self.value_of(b));
                self.set_global("self", Slot::from_i32(va));
                self.set_global("other", Slot::from_i32(vb));
                self.run(touch)?;
            }
        }
        self.set_global("self", old_self);
        self.set_global("other", old_other);
        Ok(())
    }

    /// `SV_Physics_Toss` (PHYS-4).
    pub(crate) fn physics_toss(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        if !self.run_think(ent, frametime)? {
            return Ok(());
        }
        // QW-6.3: QuakeWorld's leaves the ground when it moves up.
        match self.game() {
            Game::QuakeWorld if self.vector(ent, "velocity").z() > 0.0 => {
                let flags = self.flags(ent) & !FL_ONGROUND;
                self.set_flags(ent, flags);
            }
            Game::QuakeWorld | Game::Quake | Game::Hexen2 => {}
        }
        if self.flags(ent) & FL_ONGROUND != 0 {
            return Ok(());
        }
        self.check_velocity(ent);
        let movetype = self.movetype(ent);
        // H2-12.7: nor do Hexen II's bouncing missiles and swimmers fall.
        if !matches!(
            movetype,
            MoveType::Fly | MoveType::FlyMissile | MoveType::BounceMissile | MoveType::Swim
        ) {
            self.add_gravity(ent, frametime);
        }
        let t = double_to_float(frametime);
        let angles = turned(self.angles(ent, "angles"), t, self.angles(ent, "avelocity"));
        self.set_angles(ent, "angles", angles);
        let push = self.vector(ent, "velocity") * t;
        let trace = self.push_entity(ent, push)?;
        #[expect(
            clippy::float_cmp,
            reason = "spec PHYS-4.3: id tests trace.fraction == 1"
        )]
        let whole = trace.fraction == 1.0;
        if whole || self.is_free(ent) {
            return Ok(());
        }
        let overbounce = match movetype {
            MoveType::Bounce => BOUNCE,
            // H2-12.7: "Solid phased missiles don't bounce on monsters or players".
            MoveType::BounceMissile => {
                let through = trace.ent.is_some_and(|hit| {
                    self.flags(hit) & FL_MONSTER != 0 || self.movetype(hit) == MoveType::Walk
                });
                if self.solid(ent) == Solid::Other(hexen2::H2_SOLID_PHASE) && through {
                    return Ok(());
                }
                H2_BOUNCE_MISSILE
            }
            _ => 1.0,
        };
        let (velocity, _) =
            clip_velocity(self.vector(ent, "velocity"), trace.plane.normal, overbounce);
        self.set_vector(ent, "velocity", velocity);
        if trace.plane.normal.z() > FLOOR_NORMAL
            && movetype != MoveType::BounceMissile
            && (velocity.z() < LAND_SPEED || movetype != MoveType::Bounce)
        {
            let flags = self.flags(ent) | FL_ONGROUND;
            self.set_flags(ent, flags);
            self.set_entity(ent, "groundentity", trace.ent.unwrap_or(0));
            self.set_vector(ent, "velocity", Vec3::ZERO);
            self.set_angles(ent, "avelocity", Vec3::ZERO.get());
        }
        self.check_water_transition(ent)
    }

    /// `SV_CheckWaterTransition` (PHYS-4.4).
    pub(crate) fn check_water_transition(&mut self, ent: usize) -> Result<(), RunError> {
        let cont = self.point_contents(self.vector(ent, "origin"))?;
        let cont_f = f32::from(i16::try_from(cont).unwrap_or(i16::MIN));
        let watertype = self.float(ent, "watertype");
        if watertype == 0.0 {
            // "just spawned here"
            self.set_float(ent, "watertype", cont_f);
            self.set_float(ent, "waterlevel", 1.0);
            return Ok(());
        }
        let empty = f32::from(i16::try_from(CONTENTS_EMPTY).unwrap_or(-1));
        #[expect(
            clippy::float_cmp,
            reason = "spec PHYS-4.4: id compares watertype as a float"
        )]
        let was_empty = watertype == empty;
        // H2-12.8
        let splash = match self.game() {
            Game::Quake | Game::QuakeWorld => "misc/h2ohit1.wav",
            Game::Hexen2 => "misc/hith2o.wav",
        };
        if cont <= CONTENTS_WATER {
            if was_empty {
                self.sound(EdictNumber::new(ent), splash)?;
            }
            self.set_float(ent, "watertype", cont_f);
            self.set_float(ent, "waterlevel", 1.0);
        } else {
            if !was_empty {
                self.sound(EdictNumber::new(ent), splash)?;
            }
            self.set_float(ent, "watertype", empty);
            self.set_float(ent, "waterlevel", cont_f);
        }
        Ok(())
    }

    /// A sound the server itself starts, `SV_StartSound (ent, 0, sample, 255, 1)`.
    pub(crate) fn sound(&mut self, entity: EdictNumber, sample: &str) -> Result<(), RunError> {
        self.start_sound(&SoundStart {
            entity,
            channel: 0,
            sample: sample.as_bytes().to_vec(),
            volume: DEFAULT_SOUND_PACKET_VOLUME,
            attenuation: 1.0,
        })?;
        let sample = sample.to_owned();
        self.server.sounds.push(Sound {
            entity: entity.index(),
            sample,
        });
        Ok(())
    }

    /// `SV_Physics_Step` (PHYS-5).
    fn physics_step(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        const SUPPORTED: i32 = FL_ONGROUND | 1 | 2;
        if self.flags(ent) & SUPPORTED == 0 {
            // PHYS-5.1, QW-6.2: `sv_gravity.value*-0.1`, a float by a double, compared in double.
            let hitsound = f64::from(self.vector(ent, "velocity").z())
                < f64::from(self.gravity()) * HARD_LANDING;
            self.add_gravity(ent, frametime);
            self.check_velocity(ent);
            self.fly_move(ent, double_to_float(frametime), &mut None)?;
            self.link_and_touch(ent)?;
            // H2-12.9: Hexen II's lands with its own sound, and a monster lands silently.
            let landing = match self.game() {
                Game::Quake | Game::QuakeWorld => Some("demon/dland2.wav"),
                Game::Hexen2 => (self.flags(ent) & FL_MONSTER == 0).then_some("fx/thngland.wav"),
            };
            if let Some(landing) = landing
                && self.flags(ent) & FL_ONGROUND != 0
                && hitsound
            {
                self.sound(EdictNumber::new(ent), landing)?;
            }
        }
        self.run_think(ent, frametime)?;
        self.check_water_transition(ent)
    }

    /// The gravity: `sv_gravity` in Quake's (PHYS-6.4), the level's `movevars.gravity` in
    /// QuakeWorld's (QW-6.2).
    fn gravity(&self) -> f32 {
        match self.game() {
            Game::Quake | Game::Hexen2 => self.setting(Setting::Gravity),
            Game::QuakeWorld => self.server.quakeworld.movevars.gravity,
        }
    }

    /// `SV_CheckVelocity` (PHYS-6.3), Hexen II's its own (H2-12.3).
    pub(crate) fn check_velocity(&mut self, ent: usize) {
        match self.game() {
            Game::Hexen2 => {
                self.check_velocity_hexen2(ent);
                return;
            }
            Game::Quake | Game::QuakeWorld => {}
        }
        let velocity = self.vector(ent, "velocity");
        let origin = self.vector(ent, "origin");
        let max = self.setting(Setting::MaxVelocity);
        // PHYS-6.6: `IS_NAN` zeroes a component first, then id's two comparisons bound it, not
        // a clamp: a progs may set sv_maxvelocity below 0.
        let velocity = velocity.map(|v| {
            let v = if is_nan(v) { 0.0 } else { v };
            if v > max {
                max
            } else if v < -max {
                -max
            } else {
                v
            }
        });
        let origin = origin.map(|v| if is_nan(v) { 0.0 } else { v });
        self.set_vector(ent, "velocity", velocity);
        self.set_vector(ent, "origin", origin);
    }

    /// `SV_AddGravity` (PHYS-6.4): QuakeWorld's has no `gravity` field, `scale` is 1, and the
    /// gravity is the level's (QW-6.2).
    pub(crate) fn add_gravity(&mut self, ent: usize, frametime: f64) {
        let scale = match self.game() {
            Game::Quake | Game::Hexen2 => self
                .progs_field(ent, "gravity")
                .map(Slot::as_f32)
                .filter(|g| *g != 0.0)
                .unwrap_or(1.0),
            Game::QuakeWorld => 1.0,
        };
        let mut velocity = self.vector(ent, "velocity");
        // PHYS-6.5: the float product `gravity * sv_gravity`, then the rest in double and one
        // rounding to float, as C evaluates `velocity[2] -= ... * host_frametime`.
        let fall = f64::from(scale * self.gravity()) * frametime;
        velocity[Axis::Z] = double_to_float(f64::from(velocity.z()) - fall);
        self.set_vector(ent, "velocity", velocity);
    }

    /// `SV_FlyMove` (PHYS-7): what blocked the move.
    pub(crate) fn fly_move(
        &mut self,
        ent: usize,
        time: f32,
        steptrace: &mut Option<Trace>,
    ) -> Result<i32, RunError> {
        let mut blocked = 0;
        let mut original = self.vector(ent, "velocity");
        let primal = original;
        let mut planes: Vec<Vec3> = Vec::new();
        let mut time_left = time;
        for _ in 0..BUMPS {
            let velocity = self.vector(ent, "velocity");
            // QW-6: QuakeWorld's traces on with no velocity, which no program sees.
            match self.game() {
                Game::Quake if velocity.is_zero() => break,
                Game::Quake | Game::QuakeWorld | Game::Hexen2 => {}
            }
            let origin = self.vector(ent, "origin");
            let end = origin.scaled_add(time_left, velocity);
            let line = (
                origin,
                self.vector(ent, "mins"),
                self.vector(ent, "maxs"),
                end,
            );
            let trace = self.trace(line, MoveKind::Normal, ent)?;
            if trace.allsolid {
                // "entity is trapped in another solid"
                self.set_vector(ent, "velocity", Vec3::ZERO);
                return Ok(BLOCKED_FLOOR | BLOCKED_WALL);
            }
            if trace.fraction > 0.0 {
                self.set_vector(ent, "origin", trace.endpos);
                original = self.vector(ent, "velocity");
                planes.clear();
            }
            #[expect(
                clippy::float_cmp,
                reason = "spec PHYS-7.1: id tests trace.fraction == 1"
            )]
            let whole = trace.fraction == 1.0;
            if whole {
                break;
            }
            let Some(hit) = trace.ent else {
                return Err(self.vm.run_error(ErrorKind::Fatal {
                    message: "SV_FlyMove: !trace.ent".to_owned(),
                }));
            };
            let normal = trace.plane.normal;
            if normal.z() > FLOOR_NORMAL {
                blocked |= BLOCKED_FLOOR;
                if self.solid(hit) == Solid::Bsp {
                    let flags = self.flags(ent) | FL_ONGROUND;
                    self.set_flags(ent, flags);
                    self.set_entity(ent, "groundentity", hit);
                }
            }
            if normal.z() == 0.0 {
                blocked |= BLOCKED_WALL;
                // "save for player extrafriction"
                *steptrace = Some(trace);
            }
            self.impact(ent, hit)?;
            if self.is_free(ent) {
                break;
            }
            time_left -= time_left * trace.fraction;
            if planes.len() >= MAX_CLIP_PLANES {
                // "this shouldn't really happen"
                self.set_vector(ent, "velocity", Vec3::ZERO);
                return Ok(BLOCKED_FLOOR | BLOCKED_WALL);
            }
            planes.push(normal);
            // Parallel to every plane, if one clip is.
            let along = planes.iter().enumerate().find_map(|(i, plane)| {
                let (clipped, _) = clip_velocity(original, *plane, 1.0);
                let fits = planes
                    .iter()
                    .enumerate()
                    .all(|(j, other)| j == i || clipped.dot(*other) >= 0.0);
                fits.then_some(clipped)
            });
            let velocity = match (along, planes.as_slice()) {
                (Some(v), _) => v,
                (None, [a, b]) => {
                    // "go along the crease"
                    let dir = a.cross(*b);
                    let d = dir.dot(self.vector(ent, "velocity"));
                    dir * d
                }
                (None, _) => {
                    self.set_vector(ent, "velocity", Vec3::ZERO);
                    return Ok(BLOCKED_STUCK);
                }
            };
            self.set_vector(ent, "velocity", velocity);
            // "stop dead to avoid tiny occilations in sloping corners"
            if velocity.dot(primal) <= 0.0 {
                self.set_vector(ent, "velocity", Vec3::ZERO);
                return Ok(blocked);
            }
        }
        Ok(blocked)
    }
}

/// `ClipVelocity` (PHYS-6.2): the velocity slid off the plane, and the blocked bits.
fn clip_velocity(velocity: Vec3, normal: Vec3, overbounce: f32) -> (Vec3, i32) {
    let mut blocked = 0;
    if normal.z() > 0.0 {
        blocked |= BLOCKED_FLOOR;
    }
    if normal.z() == 0.0 {
        blocked |= BLOCKED_WALL;
    }
    let backoff = velocity.dot(normal) * overbounce;
    let out = (velocity - normal * backoff).map(|value| {
        if value > -STOP_EPSILON && value < STOP_EPSILON {
            0.0
        } else {
            value
        }
    });
    (out, blocked)
}

/// `VectorMA (angles, time, avelocity, angles)`: `angles` turned by `avelocity` for `time`.
/// id moves the angles with the vector macro, so they are added as a [`Vec3`] is.
fn turned(angles: [f32; 3], time: f32, avelocity: [f32; 3]) -> [f32; 3] {
    Vec3::from(angles)
        .scaled_add(time, Vec3::from(avelocity))
        .get()
}

/// id's `IS_NAN(x)`, `((*(int *)&x) & nanmask) == nanmask` with `nanmask` `255<<23`: every
/// exponent bit set, so an infinity is one too (PHYS-6.6).
pub(crate) const fn is_nan(x: f32) -> bool {
    const NANMASK: u32 = 255 << 23;
    x.to_bits() & NANMASK == NANMASK
}

#[cfg(test)]
mod tests {
    use qs_units::Vec3;

    use super::{MoveType, clip_velocity, turned};

    // spec PHYS-6.2: out is in less normal * dot * overbounce, components within 0.1 of 0
    // made 0; bit 1 for a floor, bit 2 for a wall
    #[test]
    fn clip_velocity_slides_off_the_plane() {
        let clip = |v: [f32; 3], n: [f32; 3], overbounce| {
            let (out, bits) = clip_velocity(Vec3::from(v), Vec3::from(n), overbounce);
            (out.get(), bits)
        };
        assert_eq!(
            clip([100.0, 50.0, -200.0], [0.0, 0.0, 1.0], 1.0),
            ([100.0, 50.0, 0.0], 1)
        );
        assert_eq!(
            clip([100.0, 50.0, -200.0], [-1.0, 0.0, 0.0], 1.5),
            ([-50.0, 50.0, -200.0], 2)
        );
        let ([x, y, z], bits) = clip([100.0, 0.05, 0.0], [0.6, 0.0, -0.8], 1.0);
        assert!(
            (x - 64.0).abs() < 1e-4 && (z - 48.0).abs() < 1e-4,
            "{x} {z}"
        );
        assert_eq!((y, bits), (0.0, 0));
        // 0.1 itself is kept, either side.
        assert_eq!(
            clip([0.1, -0.1, 0.099], [0.0, 0.0, 1.0], 1.0),
            ([0.1, -0.1, 0.0], 1)
        );
    }

    // spec PHYS-2.3: the angles move by avelocity times the frame time, VectorMA
    #[test]
    fn angles_turn_by_their_velocity() {
        assert_eq!(
            turned([10.0, 90.0, 0.0], 0.5, [4.0, -20.0, 2.0]),
            [12.0, 80.0, 1.0]
        );
    }

    // spec PHYS-1.2: the movetype is read as id's switch on its int
    #[test]
    fn movetypes_from_their_floats() {
        assert_eq!(MoveType::from_float(-0.0), MoveType::None);
        assert_eq!(MoveType::from_float(9.0), MoveType::FlyMissile);
        assert_eq!(MoveType::from_float(10.0), MoveType::Bounce);
        assert_eq!(MoveType::from_float(-1.0), MoveType::Other(-1.0));
    }
}
