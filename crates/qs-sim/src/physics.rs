// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_phys.c, SV_Physics, SV_RunThink, SV_Physics_None, SV_Physics_Noclip, SV_PushEntity, SV_Physics_Toss, SV_CheckWaterTransition, SV_Physics_Step, SV_Impact, ClipVelocity, SV_CheckVelocity, SV_AddGravity, SV_FlyMove, SV_Physics_Client
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_phys.c, SV_Physics, SV_ProgStartFrame, SV_RunThink, SV_Physics_Toss, SV_AddGravity, SV_FlyMove
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_phys.c, SV_Physics, SV_CheckVelocity, SV_PushEntity, SV_Physics_Toss, SV_Physics_Step, SV_CheckWaterTransition
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_phys.c, WPhys_CheckVelocity, WPhys_RunThink, WPhys_Impact, WPhys_FlyMove, WPhys_AddGravity, WPhys_PushEntity, WPhys_Physics_Noclip, WPhys_CheckWaterTransition, WPhys_Physics_Toss, WPhys_Physics_Step, WPhys_RunEntity, World_Physics_Frame, SV_Physics

//! How everything but a player's own move is moved (`docs/spec/engine/physics.md`).
//! [`ServerCall::physics`] goes through the entities in order. Each one thinks when its time has
//! come, and moves by its `movetype`: a door pushes, a grenade bounces, an item falls. One frame
//! stands for every engine: where they differ it reads the server's
//! [`PhysicsRules`](rules::PhysicsRules).

use qc_edict::EdictNumber;
use qc_progs::{Game, QW_LIMIT_MAX_CLIENTS};
use qc_types::Slot;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{ErrorKind, LIMIT_RUNAWAY, RunError};
use qs_units::{Axis, Vec3};

use crate::collision::contents::Contents;
use crate::collision::{
    CONTENTS_EMPTY, CONTENTS_WATER, FL_MONSTER, Impact, MoveKind, Solid, Trace,
};
use crate::messages::{LERP_FINISH_STEPS, SoundStart, TENTH_STEPS, ThinkInterval, ThinkMark};
use crate::pmove::MoveRules;
use crate::protocol::{DEFAULT_SOUND_PACKET_VOLUME, q_rint};
use crate::server::{FL_ONGROUND, ServerCall};
use crate::settings::Setting;

pub(crate) mod fteqw;
pub(crate) mod hexen2;
mod portals;
mod pusher;
pub(crate) mod quakeworld;
pub(crate) mod rules;

use self::fteqw::held_by_parts;
pub(crate) use self::pusher::Pushed;
use self::rules::{
    Calls, EntityRun, FrameOrder, Gravity, MoveTypes, MoverSounds, Portals, Retouch, Rising, Slide,
    SpeedLimit, Step, StillSlide, Thinks, Toss,
};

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
/// Two planes of FTE's slide whose normals are this close are one (PRULE-2.11).
const SAME_PLANE: f64 = 0.01;
/// `gravity` of FTE's `MOVETYPE_BOUNCEMISSILE` that has none of its own (PRULE-2.4).
const BOUNCE_MISSILE_GRAVITY: f32 = 0.5;
/// Away from the ground at this speed or faster leaves it in FTE (PRULE-2.5).
const LEAVES_GROUND: f32 = 1.0 / 32.0;
/// The `flags` of what flies and what swims (PHYS-5.1).
const FL_FLY: i32 = 1;
const FL_SWIM: i32 = 2;
/// `sv_gravity*-0.1`: a fall faster than this lands with a sound (PHYS-5.1).
const HARD_LANDING: f64 = -0.1;

/// An entity's `movetype` (PHYS-1.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MoveType {
    /// `MOVETYPE_NONE`.
    None,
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
    /// FTE's `MOVETYPE_ANGLENOCLIP` (FTEBI-21.17).
    AngleNoclip,
    /// FTE's `MOVETYPE_6DOF`, a player's that flies and turns every way (FTEBI-21.17).
    SixDegrees,
    /// FTE's `MOVETYPE_WALLWALK`, a player's (FTEBI-21.17).
    WallWalk,
    /// FTE's `MOVETYPE_FLY_WORLDONLY` (FTEBI-21.17).
    FlyWorldOnly,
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
/// FTE's own `movetype` values (FTEBI-21.17).
const MOVETYPE_ANGLENOCLIP: f32 = 1.0;
const MOVETYPE_6DOF: f32 = 30.0;
const MOVETYPE_WALLWALK: f32 = 31.0;
const MOVETYPE_FLY_WORLDONLY: f32 = 33.0;

impl MoveType {
    pub(crate) fn from_float(value: f32) -> Self {
        let whole = |n: f32| value.to_bits() == n.to_bits();
        match () {
            () if whole(MOVETYPE_NONE) || whole(-MOVETYPE_NONE) => Self::None,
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
            () if whole(MOVETYPE_ANGLENOCLIP) => Self::AngleNoclip,
            () if whole(MOVETYPE_6DOF) => Self::SixDegrees,
            () if whole(MOVETYPE_WALLWALK) => Self::WallWalk,
            () if whole(MOVETYPE_FLY_WORLDONLY) => Self::FlyWorldOnly,
            () => Self::Other(value),
        }
    }

    /// The `movetype` value that is this one.
    pub(crate) const fn to_float(self) -> f32 {
        match self {
            Self::None => MOVETYPE_NONE,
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
            Self::AngleNoclip => MOVETYPE_ANGLENOCLIP,
            Self::SixDegrees => MOVETYPE_6DOF,
            Self::WallWalk => MOVETYPE_WALLWALK,
            Self::FlyWorldOnly => MOVETYPE_FLY_WORLDONLY,
            Self::Other(value) => value,
        }
    }
}

/// What a move of an entity met.
struct Met {
    impact: Impact,
    /// Where the move was to end, on the side of a portal that it came to.
    end: Vec3,
    /// How far along it a portal was, for one that went on through it (PRULE-2.19).
    portal: Option<f32>,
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

    /// `SV_Physics` (PHYS-1): a frame, when it is time for one. QuakeWorld's waits for its own
    /// clock (QW-5.2), which FTE's catches up with (FTEBI-21.59).
    pub(crate) fn physics(&mut self, frametime: f64, clients: &[bool]) -> Result<(), RunError> {
        match self.server.rules.calls {
            Calls::Id => {}
            // "keep gravity tracking the cvar properly"
            Calls::Fteqw => self.server.movevars.gravity = self.setting(Setting::Gravity),
        }
        match self.server.rules.order {
            FrameOrder::EveryEdict => self.run_frame(frametime, clients),
            FrameOrder::ClientsByPacket => match self.begin_run() {
                Some(frametime) => self.run_frame(frametime, clients),
                None => Ok(()),
            },
            FrameOrder::UpToClock => self.catch_up(clients),
        }
    }

    /// One frame of `SV_Physics` (PHYS-1): `StartFrame`, then every edict in turn. QuakeWorld's
    /// leaves the clients to their packets (QW-5.3), and FTE's leaves it to each client's commands
    /// (FTEBI-21.16).
    pub(crate) fn run_frame(
        &mut self,
        mut frametime: f64,
        clients: &[bool],
    ) -> Result<(), RunError> {
        let order = self.server.rules.order;
        match self.server.rules.calls {
            Calls::Id => {}
            Calls::Fteqw => self.set_frametime(frametime),
        }
        self.prog_start_frame()?;
        // H2-12.6: `sv_player`, the last client `SV_RunClients` ran.
        let sv_player = clients
            .iter()
            .rposition(|&active| active)
            .map_or(0, |c| c.saturating_add(1));
        let (retouch, retouched_first) = (self.server.rules.retouch, self.is_retouched());
        self.server.frames.begin();
        let mut n = 0;
        while n < self.vm.machine_view().edicts().num_edicts() {
            if !self.is_free(n) {
                // H2-12.2: the chain is read before the entity moves. FTE reads it in the run.
                let chain = match self.server.rules.run {
                    EntityRun::InTurn | EntityRun::OncePerClock => self.chain_start(n),
                    EntityRun::OncePerFrame => None,
                };
                let touches = match retouch {
                    Retouch::WhileSet => self.is_retouched(),
                    Retouch::FromStart => retouched_first,
                };
                if touches {
                    self.link_and_touch(n)?;
                }
                match (self.server.rules.commands, order) {
                    (MoveRules::Fteqw, _) => {
                        frametime = match self.client_of(n) {
                            Some(id) => self.run_client_turn(id, frametime)?,
                            None => {
                                self.run_entity(n, frametime)?;
                                self.run_newmis(frametime)?
                            }
                        };
                    }
                    (MoveRules::QuakeWorld, FrameOrder::EveryEdict) => {
                        match n.checked_sub(1).and_then(|slot| clients.get(slot)) {
                            Some(true) => self.physics_client(n, frametime, sv_player)?,
                            // PHYS-8.1: an unconnected slot does nothing.
                            Some(false) => {}
                            None => self.run_entity(n, frametime)?,
                        }
                        frametime = self.run_newmis(frametime)?;
                    }
                    // "clients are run directly from packets"
                    (MoveRules::QuakeWorld, _) if (1..=QW_LIMIT_MAX_CLIENTS).contains(&n) => {}
                    (MoveRules::QuakeWorld, _) => {
                        self.run_entity(n, frametime)?;
                        frametime = self.run_newmis(frametime)?;
                    }
                }
                if let Some(chain) = chain {
                    self.move_chain(n, chain)?;
                }
                match order {
                    FrameOrder::EveryEdict => self.mark_send_interval(n),
                    // Only the datagram of Quake's own protocols reads it (NET-6.9).
                    FrameOrder::ClientsByPacket | FrameOrder::UpToClock => {}
                }
            }
            n = n.saturating_add(1);
        }
        let counts = match retouch {
            Retouch::WhileSet => self.is_retouched(),
            Retouch::FromStart => retouched_first,
        };
        if counts {
            let left = self.global("force_retouch").as_f32() - 1.0;
            self.set_global("force_retouch", Slot::from_f32(left));
        }
        match order {
            FrameOrder::EveryEdict | FrameOrder::UpToClock => {
                let clock = self.clock() + frametime;
                self.server.builtins.engine_mut().clock = clock;
            }
            // QW-5.1: `SV_Frame` has moved it on.
            FrameOrder::ClientsByPacket => {}
        }
        match self.server.rules.calls {
            Calls::Id => Ok(()),
            Calls::Fteqw => self.end_frame(),
        }
    }

    /// Whether `force_retouch` has the entities touch the triggers they are in (PHYS-1.1,
    /// PRULE-2.15).
    fn is_retouched(&self) -> bool {
        let left = self.global("force_retouch").as_f32();
        match self.server.rules.retouch {
            Retouch::WhileSet => left != 0.0,
            Retouch::FromStart => left >= 1.0,
        }
    }

    /// `SV_ProgStartFrame` (PHYS-1.1, QW-5.3): `StartFrame` with `self` and `other` the world.
    pub(crate) fn prog_start_frame(&mut self) -> Result<(), RunError> {
        let world = self.value_of(0);
        self.set_global("self", Slot::from_i32(world));
        self.set_global("other", Slot::from_i32(world));
        self.set_time(self.clock());
        let start = self.global("StartFrame").as_i32();
        match self.server.rules.calls {
            Calls::Fteqw if start == 0 => Ok(()),
            Calls::Id | Calls::Fteqw => self.run(start),
        }
    }

    /// An entity that is no client, when the engine has it run now.
    fn run_entity(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        match self.server.rules.run {
            EntityRun::InTurn => self.move_entity(ent, frametime).map(drop),
            EntityRun::OncePerClock => self.run_once_a_clock(ent, frametime),
            EntityRun::OncePerFrame => self.run_once_a_frame(ent, frametime),
        }
    }

    /// Moves an entity that is no client by its movetype (PHYS-1.2, QW-5.4, H2-12.1, FTEBI-21.17);
    /// whether it is still there, for one that the engine ends the run of when its think removes
    /// it.
    pub(crate) fn move_entity(&mut self, ent: usize, frametime: f64) -> Result<bool, RunError> {
        let movetypes = self.server.rules.movetypes;
        let movetype = match movetypes {
            MoveTypes::Id | MoveTypes::Hexen2 => self.movetype(ent),
            MoveTypes::Fteqw => {
                let whole = float_to_int(self.float(ent, "movetype"));
                MoveType::from_float(int_to_float(whole))
            }
        };
        match (movetype, movetypes) {
            (MoveType::Push, _) => self.physics_pusher(ent, frametime)?,
            (MoveType::None, _) => return self.run_think(ent, frametime),
            (MoveType::Noclip, _) | (MoveType::AngleNoclip, MoveTypes::Fteqw) => {
                self.physics_noclip(ent, frametime)?;
            }
            (MoveType::Step, _) | (MoveType::PushPull, MoveTypes::Hexen2) => {
                self.physics_step(ent, frametime)?;
            }
            (MoveType::PushPull, MoveTypes::Fteqw) => match self.game() {
                Game::Hexen2 => self.physics_step(ent, frametime)?,
                Game::Quake | Game::QuakeWorld => self.physics_pusher(ent, frametime)?,
            },
            (MoveType::Toss | MoveType::Bounce | MoveType::Fly | MoveType::FlyMissile, _)
            | (MoveType::BounceMissile | MoveType::Swim, MoveTypes::Hexen2 | MoveTypes::Fteqw)
            | (MoveType::FlyWorldOnly, MoveTypes::Fteqw) => self.physics_toss(ent, frametime)?,
            (MoveType::Follow, MoveTypes::Fteqw) => self.physics_follow(ent, frametime)?,
            (MoveType::Walk, MoveTypes::Fteqw) => {
                if !self.run_think(ent, frametime)? {
                    return Ok(false);
                }
                self.walk(ent, frametime)?;
                self.link_and_touch(ent)?;
            }
            // A command moves a player of the first two, and nothing moves anything else.
            (MoveType::SixDegrees | MoveType::WallWalk | MoveType::Other(_), MoveTypes::Fteqw) => {}
            (other, MoveTypes::Id | MoveTypes::Hexen2) => {
                let value = float_to_int(other.to_float());
                return Err(self.vm.run_error(ErrorKind::Fatal {
                    message: format!("SV_Physics: bad movetype {value}"),
                }));
            }
        }
        Ok(true)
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
    /// past which the move fails where id's server would loop forever (QW-6.8). FTE's does too,
    /// until a think sets one that is no later than itself (FTEBI-21.20).
    pub(crate) fn run_think(&mut self, ent: usize, frametime: f64) -> Result<bool, RunError> {
        for _ in 0..LIMIT_RUNAWAY {
            let Some(time) = self.think_once(ent, frametime)? else {
                return Ok(true);
            };
            if self.is_free(ent) {
                return Ok(false);
            }
            match self.server.rules.thinks {
                Thinks::Once => return Ok(true),
                Thinks::UntilNotLater
                    if self.float(ent, "nextthink") <= time
                        || !self.is_on("sv_gameplayfix_multiplethinks") =>
                {
                    return Ok(true);
                }
                Thinks::UntilFrameEnds | Thinks::UntilNotLater => {}
            }
        }
        Err(self.vm.run_error(ErrorKind::Fatal {
            message: format!("SV_RunThink: more than {LIMIT_RUNAWAY} thinks in one move"),
        }))
    }

    /// One think of `SV_RunThink`, when one is due this frame: the time it ran at (PHYS-2.1).
    fn think_once(&mut self, ent: usize, frametime: f64) -> Result<Option<f32>, RunError> {
        let nextthink = self.float(ent, "nextthink");
        let now = self.clock();
        if nextthink <= 0.0 || f64::from(nextthink) > now + frametime {
            return Ok(None);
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
        self.run_entity_think(ent, time)?;
        Ok(Some(time))
    }

    /// Runs the entity's `think` at `time`, with `other` the world (PHYS-2.1, PHYS-3.1).
    fn run_entity_think(&mut self, ent: usize, time: f32) -> Result<(), RunError> {
        self.set_global("time", Slot::from_f32(time));
        let value = self.value_of(ent);
        let world = self.value_of(0);
        self.set_global("self", Slot::from_i32(value));
        self.set_global("other", Slot::from_i32(world));
        let think = self.function(ent, "think");
        match self.server.rules.calls {
            Calls::Fteqw if think == 0 => {
                self.say_no_think(ent);
                Ok(())
            }
            Calls::Id | Calls::Fteqw => self.run(think),
        }
    }

    /// Turns `ent` by its `avelocity`, `VectorMA (angles, time, avelocity, angles)`. id moves the
    /// angles with the vector macro, so they are added as a [`Vec3`] is.
    fn turn(&mut self, ent: usize, frametime: f64) {
        let angles = Vec3::from(self.angles(ent, "angles"));
        let avelocity = Vec3::from(self.angles(ent, "avelocity"));
        let angles = self.server.rules.moved_on(angles, frametime, avelocity);
        self.set_angles(ent, "angles", angles.get());
    }

    /// `SV_Physics_Noclip` (PHYS-2.3).
    fn physics_noclip(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        if !self.run_think(ent, frametime)? {
            return Ok(());
        }
        self.turn(ent, frametime);
        let (origin, velocity) = (self.vector(ent, "origin"), self.vector(ent, "velocity"));
        let origin = self.server.rules.moved_on(origin, frametime, velocity);
        self.set_vector(ent, "origin", origin);
        self.link(ent)
    }

    /// The move of `ent` from where it is to `end`, and on through a portal in an engine that has
    /// them.
    fn move_to(&mut self, ent: usize, end: Vec3, kind: MoveKind) -> Result<Met, RunError> {
        match self.server.rules.portals {
            Portals::None => {
                let (mins, maxs) = (self.vector(ent, "mins"), self.vector(ent, "maxs"));
                let line = (self.vector(ent, "origin"), mins, maxs, end);
                Ok(Met {
                    impact: Impact {
                        trace: self.trace(line, kind, ent)?,
                        contents: Contents::EMPTY,
                    },
                    end,
                    portal: None,
                })
            }
            Portals::Pass => self.move_through_portals(ent, end, kind),
        }
    }

    /// `SV_PushEntity` (PHYS-3.6). In Hexen II's a bouncing missile is traced as a missile and a
    /// swimmer kept in water. A bouncer that starts in solid stays put, and a phased entity passes
    /// through a monster or a walker, touching it on the way (H2-12.4). FTE's keeps a swimmer in
    /// water in every game, and a phased entity goes on to meet what is behind (FTEBI-21.23).
    pub(crate) fn push_entity(&mut self, ent: usize, push: Vec3) -> Result<Trace, RunError> {
        let movetypes = self.server.rules.movetypes;
        let origin = self.vector(ent, "origin");
        let end = origin + push;
        let (movetype, solid) = (self.movetype(ent), self.solid(ent));
        let kind = match movetypes {
            MoveTypes::Hexen2 if movetype == MoveType::BounceMissile => MoveKind::Missile,
            MoveTypes::Hexen2 if movetype == MoveType::Swim && solid.clips() => MoveKind::Water,
            MoveTypes::Hexen2 | MoveTypes::Id | MoveTypes::Fteqw => match movetype {
                MoveType::FlyMissile => MoveKind::Missile,
                _ if !solid.clips() => MoveKind::NoMonsters,
                _ => MoveKind::Normal,
            },
        };
        let Met {
            mut impact,
            end: far_end,
            portal,
        } = self.move_to(ent, end, kind)?;
        if let Some(first) = portal {
            impact.trace.fraction = first + (1.0 - first) * impact.trace.fraction;
        }
        match movetypes {
            MoveTypes::Hexen2 if solid == Solid::Corpse => {
                let walker = impact.trace.ent.filter(|&hit| self.is_walker(hit));
                if walker.is_some() {
                    // The whole move again, from where it began.
                    let beyond = self.move_to(ent, end, MoveKind::Phase)?;
                    self.set_vector(ent, "origin", impact.trace.endpos);
                    self.impact(ent, &impact)?;
                    impact = beyond.impact;
                }
            }
            MoveTypes::Hexen2
                if movetype == MoveType::Bounce
                    && (impact.trace.allsolid || impact.trace.startsolid) =>
            {
                impact.trace.fraction = 0.0;
                return Ok(impact.trace);
            }
            MoveTypes::Fteqw if movetype == MoveType::Swim => {
                if self.map_liquid(impact.trace.endpos)? == CONTENTS_EMPTY {
                    impact.trace.endpos = origin;
                    impact.trace.fraction = 0.0;
                    impact.trace.ent = Some(0);
                }
            }
            MoveTypes::Fteqw if self.is_phased_at(ent, &impact.trace) => {
                let beyond = self.beyond(ent, impact.trace.endpos, far_end)?;
                self.set_vector(ent, "origin", impact.trace.endpos);
                self.link_and_touch(ent)?;
                self.impact(ent, &impact)?;
                if self.is_free(ent) {
                    return Ok(impact.trace);
                }
                impact = beyond;
            }
            MoveTypes::Hexen2 | MoveTypes::Id | MoveTypes::Fteqw => {}
        }
        self.set_vector(ent, "origin", impact.trace.endpos);
        self.link_and_touch(ent)?;
        self.impact(ent, &impact)?;
        Ok(impact.trace)
    }

    /// Whether `ent` is a monster or walks as a player does, which a phased missile passes
    /// (H2-12.4, H2-12.7).
    fn is_walker(&self, ent: usize) -> bool {
        self.flags(ent) & FL_MONSTER != 0 || self.movetype(ent) == MoveType::Walk
    }

    /// `SV_Impact` (PHYS-6.1): `ent` and what its move met touch each other. FTE tells each of how
    /// they met (FTEBI-21.23).
    fn impact(&mut self, ent: usize, met: &Impact) -> Result<(), RunError> {
        let Some(other) = met.trace.ent else {
            return Ok(());
        };
        let (old_self, old_other) = (self.global("self"), self.global("other"));
        self.set_time(self.clock());
        for (a, b) in [(ent, other), (other, ent)] {
            let touch = self.function(a, "touch");
            if touch != 0 && self.solid(a) != Solid::Not {
                match self.server.rules.calls {
                    Calls::Id => {}
                    Calls::Fteqw => {
                        self.set_impact_globals(met);
                        self.set_time(self.clock());
                    }
                }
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

    /// `SV_Physics_Toss` (PHYS-4, FTEBI-21.26).
    pub(crate) fn physics_toss(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        let rule = self.server.rules.toss;
        match rule {
            Toss::Id => {}
            Toss::Fteqw => self.check_velocity(ent),
        }
        if !self.run_think(ent, frametime)? {
            return Ok(());
        }
        self.leave_ground(ent);
        if self.flags(ent) & FL_ONGROUND != 0 {
            match rule {
                Toss::Fteqw if self.is_ground_gone(ent) => {}
                Toss::Id | Toss::Fteqw => return Ok(()),
            }
        }
        match rule {
            Toss::Id => self.check_velocity(ent),
            Toss::Fteqw => {}
        }
        // H2-12.7: nor do Hexen II's bouncing missiles and swimmers fall.
        let falls = match (self.movetype(ent), rule) {
            (MoveType::Fly | MoveType::FlyWorldOnly | MoveType::FlyMissile | MoveType::Swim, _)
            | (MoveType::BounceMissile, Toss::Id) => false,
            (MoveType::BounceMissile, Toss::Fteqw) => self.is_rerelease(),
            _ => true,
        };
        if falls {
            self.add_gravity(ent, frametime);
        }
        self.turn(ent, frametime);
        let push = (self.server.rules).way(frametime, self.vector(ent, "velocity"));
        match rule {
            Toss::Fteqw if push.dot(push) == 0.0 => {
                // What a program moves with setorigin still meets the path corners it comes to.
                if self.float(ent, "solid") != 0.0 && self.float(ent, "nextthink") != 0.0 {
                    self.link_and_touch(ent)?;
                }
                return Ok(());
            }
            Toss::Id | Toss::Fteqw => {}
        }
        let mut trace = self.push_entity(ent, push)?;
        match rule {
            Toss::Fteqw
                if trace.allsolid
                    && self.is_on("sv_gameplayfix_trappedwithin")
                    && self.solid(ent).clips() =>
            {
                trace.fraction = 0.0;
                trace.plane.normal = -self.gravity_way(ent);
            }
            Toss::Fteqw if trace.ent.is_none() => return Ok(()),
            Toss::Id | Toss::Fteqw => {}
        }
        #[expect(
            clippy::float_cmp,
            reason = "spec PHYS-4.3: id tests trace.fraction == 1"
        )]
        let whole = trace.fraction == 1.0;
        if whole || self.is_free(ent) {
            return Ok(());
        }
        // PHYS-4.3: a touch may have changed it.
        let movetype = match (self.movetype(ent), rule) {
            (MoveType::BounceMissile, Toss::Fteqw) if self.is_rerelease() => MoveType::Bounce,
            (movetype, _) => movetype,
        };
        let overbounce = match (movetype, rule) {
            // H2-12.7: "Solid phased missiles don't bounce on monsters or players".
            (MoveType::BounceMissile, Toss::Id)
                if self.solid(ent) == Solid::Corpse
                    && trace.ent.is_some_and(|hit| self.is_walker(hit)) =>
            {
                return Ok(());
            }
            (MoveType::Bounce | MoveType::BounceMissile, Toss::Fteqw)
                if self.progs_float(ent, "bouncefactor") != 0.0 =>
            {
                1.0 + self.progs_float(ent, "bouncefactor")
            }
            (MoveType::Bounce, _) => BOUNCE,
            (MoveType::BounceMissile, _) => H2_BOUNCE_MISSILE,
            _ => 1.0,
        };
        let normal = trace.plane.normal;
        let mut velocity = self.vector(ent, "velocity");
        // FTE's `if (backoff)`.
        if overbounce != 0.0 {
            (velocity, _) = clip_velocity(velocity, normal, overbounce);
            self.set_vector(ent, "velocity", velocity);
        }
        if self.rise(ent, normal) > FLOOR_NORMAL
            && movetype != MoveType::BounceMissile
            && (movetype != MoveType::Bounce || self.stops_bouncing(ent, velocity, normal))
        {
            self.stand_on(ent, trace.ent.unwrap_or(0));
            self.set_vector(ent, "velocity", Vec3::ZERO);
            self.set_angles(ent, "avelocity", Vec3::ZERO.get());
        }
        self.check_water_transition(ent)
    }

    /// Takes what rises off the ground, where the engine does (PRULE-1.1, PRULE-2.5).
    fn leave_ground(&mut self, ent: usize) {
        let rise = self.rise(ent, self.vector(ent, "velocity"));
        let leaves = match self.server.rules.rising {
            Rising::Leaves => rise > 0.0,
            Rising::LeavesFaster => rise >= LEAVES_GROUND && self.flags(ent) & FL_ONGROUND != 0,
            Rising::Stays => false,
        };
        if leaves {
            let flags = self.flags(ent) & !FL_ONGROUND;
            self.set_flags(ent, flags);
        }
    }

    /// `ent` is on the ground, which is entity `ground`.
    pub(crate) fn stand_on(&mut self, ent: usize, ground: usize) {
        let flags = self.flags(ent) | FL_ONGROUND;
        self.set_flags(ent, flags);
        self.set_entity(ent, "groundentity", ground);
    }

    /// Whether what bounces off a floor at `velocity` is slow enough to lie still (PHYS-4.3,
    /// FTEBI-21.26).
    fn stops_bouncing(&self, ent: usize, velocity: Vec3, normal: Vec3) -> bool {
        match self.server.rules.toss {
            Toss::Id => velocity.z() < LAND_SPEED,
            Toss::Fteqw => {
                let stop = self.progs_float(ent, "bouncestop");
                let lands = if stop == 0.0 {
                    LAND_SPEED
                } else {
                    let own = self.progs_float(ent, "gravity");
                    stop * (self.gravity() * if own == 0.0 { 1.0 } else { own })
                };
                let speed = if self.is_on("sv_gameplayfix_grenadebouncedownslopes") {
                    normal.dot(velocity)
                } else {
                    self.rise(ent, velocity)
                };
                speed < lands
            }
        }
    }

    /// `SV_CheckWaterTransition` (PHYS-4.4). FTE knows the map's liquids alone, and runs the
    /// entity's `contentstransition` in place of the sound (FTEBI-21.25).
    pub(crate) fn check_water_transition(&mut self, ent: usize) -> Result<(), RunError> {
        let rule = self.server.rules.sounds;
        let origin = self.vector(ent, "origin");
        let cont = match rule {
            MoverSounds::Quake | MoverSounds::Hexen2 => self.point_contents(origin)?,
            MoverSounds::Settings => self.map_liquid(origin)?,
        };
        let cont_f = int_to_float(cont);
        let watertype = self.float(ent, "watertype");
        if watertype == 0.0 {
            // "just spawned here"
            self.set_float(ent, "watertype", cont_f);
            self.set_float(ent, "waterlevel", 1.0);
            return Ok(());
        }
        match rule {
            MoverSounds::Settings if self.run_contents_transition(ent, cont)? => {
                self.set_float(ent, "watertype", cont_f);
                self.set_float(ent, "waterlevel", 1.0);
                return Ok(());
            }
            MoverSounds::Quake | MoverSounds::Hexen2 | MoverSounds::Settings => {}
        }
        let empty = int_to_float(CONTENTS_EMPTY);
        #[expect(
            clippy::float_cmp,
            reason = "spec PHYS-4.4: id compares watertype as a float"
        )]
        let was_empty = watertype == empty;
        let is_wet = cont <= CONTENTS_WATER;
        if is_wet == was_empty {
            let splash = match rule {
                MoverSounds::Quake => "misc/h2ohit1.wav".to_owned(),
                MoverSounds::Hexen2 => "misc/hith2o.wav".to_owned(),
                MoverSounds::Settings => self.setting_text("sv_sound_watersplash"),
            };
            self.sound(ent, splash)?;
        }
        if is_wet {
            self.set_float(ent, "watertype", cont_f);
            self.set_float(ent, "waterlevel", 1.0);
        } else {
            self.set_float(ent, "watertype", empty);
            self.set_float(ent, "waterlevel", cont_f);
        }
        Ok(())
    }

    /// Starts a sound. A setting may name none.
    fn sound(&mut self, entity: usize, sample: String) -> Result<(), RunError> {
        if sample.is_empty() {
            return Ok(());
        }
        let start = SoundStart {
            entity: EdictNumber::new(entity),
            channel: 0,
            sample: sample.into_bytes(),
            volume: DEFAULT_SOUND_PACKET_VOLUME,
            attenuation: 1.0,
        };
        self.start_sound(&start)
    }

    /// `SV_Physics_Step` (PHYS-5, FTEBI-21.27).
    fn physics_step(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        let rule = self.server.rules.step;
        let was = self.vector(ent, "origin");
        match rule {
            Step::Id => {}
            Step::Fteqw => self.leave_ground(ent),
        }
        let flags = self.flags(ent);
        let falls = match rule {
            Step::Id => flags & (FL_ONGROUND | FL_FLY | FL_SWIM) == 0,
            Step::Fteqw if flags & FL_SWIM != 0 => self.float(ent, "waterlevel") <= 0.0,
            Step::Fteqw => flags & (FL_ONGROUND | FL_FLY) == 0,
        };
        if falls {
            // PHYS-5.1, QW-6.2: `sv_gravity.value*-0.1`, a float by a double, compared in double.
            let hitsound = f64::from(self.rise(ent, self.vector(ent, "velocity")))
                < f64::from(self.gravity()) * HARD_LANDING;
            self.add_gravity(ent, frametime);
            self.check_velocity(ent);
            self.fly_move(ent, double_to_float(frametime), &mut None)?;
            self.link_and_touch(ent)?;
            if self.flags(ent) & FL_ONGROUND != 0 && hitsound {
                let landing = self.landing_sound(ent);
                self.sound(ent, landing)?;
            }
        }
        self.run_think(ent, frametime)?;
        match rule {
            Step::Fteqw if self.vector(ent, "origin") == was => Ok(()),
            Step::Id | Step::Fteqw => self.check_water_transition(ent),
        }
    }

    /// The sound of a hard landing, empty for none: Hexen II's monsters land silently (H2-12.9).
    fn landing_sound(&self, ent: usize) -> String {
        let is_silent = match self.game() {
            Game::Hexen2 => self.flags(ent) & FL_MONSTER != 0,
            Game::Quake | Game::QuakeWorld => false,
        };
        if is_silent {
            return String::new();
        }
        match self.server.rules.sounds {
            MoverSounds::Quake => "demon/dland2.wav".to_owned(),
            MoverSounds::Hexen2 => "fx/thngland.wav".to_owned(),
            MoverSounds::Settings => self.setting_text("sv_sound_land"),
        }
    }

    /// The gravity: `sv_gravity` in Quake's (PHYS-6.4), the level's `movevars.gravity` in
    /// QuakeWorld's (QW-6.2).
    fn gravity(&self) -> f32 {
        match self.server.rules.gravity {
            Gravity::Scaled | Gravity::Directed => self.setting(Setting::Gravity),
            Gravity::Level => self.server.movevars.gravity,
        }
    }

    /// How much of `v` goes away from the way that `ent` falls: its z, but in FTE (PRULE-2.4).
    fn rise(&self, ent: usize, v: Vec3) -> f32 {
        match self.server.rules.gravity {
            Gravity::Scaled | Gravity::Level => v.z(),
            Gravity::Directed => -self.gravity_way(ent).dot(v),
        }
    }

    /// `SV_CheckVelocity` (PHYS-6.3, H2-12.3, FTEBI-21.19): a component that is no number made 0,
    /// then the velocity held to `sv_maxvelocity`.
    pub(crate) fn check_velocity(&mut self, ent: usize) {
        // PHYS-6.6
        let number = |v: f32| if is_nan(v) { 0.0 } else { v };
        let velocity = self.vector(ent, "velocity").map(number);
        let origin = self.vector(ent, "origin").map(number);
        let max = self.setting(Setting::MaxVelocity);
        // id's two comparisons, not a clamp: a progs may set sv_maxvelocity below 0.
        let each_part = |v: f32| {
            if v > max {
                max
            } else if v < -max {
                -max
            } else {
                v
            }
        };
        let limit = self.server.rules.speed_limit;
        let velocity = match limit {
            SpeedLimit::EachPart => velocity.map(each_part),
            SpeedLimit::Length => held_to(velocity, max),
            SpeedLimit::AsPlayers if self.has_quake_players() => velocity.map(each_part),
            SpeedLimit::AsPlayers => held_by_parts(velocity, max),
        };
        self.set_vector(ent, "velocity", velocity);
        self.set_vector(ent, "origin", origin);
    }

    /// `SV_AddGravity` (PHYS-6.4): QuakeWorld's has no `gravity` field, `scale` is 1, and the
    /// gravity is the level's (QW-6.2). FTE's pulls the way that the entity falls (PRULE-2.4).
    pub(crate) fn add_gravity(&mut self, ent: usize, frametime: f64) {
        let rule = self.server.rules.gravity;
        let scale = match rule {
            Gravity::Scaled | Gravity::Directed => self.gravity_scale(ent),
            Gravity::Level => 1.0,
        };
        let mut velocity = self.vector(ent, "velocity");
        // PHYS-6.5: the float product `gravity * sv_gravity`, then the rest in double and one
        // rounding to float, as C evaluates `velocity[2] -= ... * host_frametime`.
        let fall = f64::from(scale * self.gravity()) * frametime;
        match rule {
            Gravity::Scaled | Gravity::Level => {
                velocity[Axis::Z] = double_to_float(f64::from(velocity.z()) - fall);
            }
            Gravity::Directed => {
                let way = self.gravity_way(ent);
                velocity = self.server.rules.moved_on(velocity, fall, way);
            }
        }
        self.set_vector(ent, "velocity", velocity);
    }

    /// The share of the gravity that pulls `ent`: its `gravity`, or 1 when that is 0. It is a half
    /// for FTE's `MOVETYPE_BOUNCEMISSILE` (PRULE-2.4).
    fn gravity_scale(&self, ent: usize) -> f32 {
        let own = self.progs_float(ent, "gravity");
        if own != 0.0 {
            return own;
        }
        match (self.server.rules.gravity, self.movetype(ent)) {
            (Gravity::Directed, MoveType::BounceMissile) => BOUNCE_MISSILE_GRAVITY,
            _ => 1.0,
        }
    }

    /// `SV_FlyMove` (PHYS-7, FTEBI-21.22): what blocked the move.
    pub(crate) fn fly_move(
        &mut self,
        ent: usize,
        time: f32,
        steptrace: &mut Option<Trace>,
    ) -> Result<i32, RunError> {
        let rule = self.server.rules.slide;
        let touches_once = match rule {
            Slide::Id => false,
            Slide::Fteqw => self.is_on("dpcompat_noretouchground"),
        };
        let mut blocked = 0;
        let mut original = self.vector(ent, "velocity");
        let mut primal = original;
        let mut planes: Vec<Vec3> = Vec::new();
        let mut time_left = time;
        for _ in 0..BUMPS {
            let velocity = self.vector(ent, "velocity");
            match self.server.rules.still_slide {
                StillSlide::Ends if velocity.is_zero() => break,
                StillSlide::Ends | StillSlide::Traces => {}
            }
            let end = self.vector(ent, "origin").scaled_add(time_left, velocity);
            let Met { impact, portal, .. } = self.move_to(ent, end, MoveKind::Normal)?;
            if let Some(first) = portal {
                // The portal has turned it, and the slide begins again on the other side.
                time_left -= time_left * first;
                primal = self.vector(ent, "velocity");
                original = primal;
                planes.clear();
            }
            let trace = impact.trace;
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
            if touches_once
                && (self.flags(ent) & FL_ONGROUND == 0 || self.entity(ent, "groundentity") != hit)
            {
                self.impact(ent, &impact)?;
            }
            let normal = trace.plane.normal;
            let rise = self.rise(ent, normal);
            if rise > FLOOR_NORMAL {
                blocked |= BLOCKED_FLOOR;
                if touches_once || self.solid(hit) == Solid::Bsp {
                    self.stand_on(ent, hit);
                }
            }
            if rise == 0.0 {
                blocked |= BLOCKED_WALL;
                // "save for player extrafriction"
                *steptrace = Some(trace);
            }
            if !touches_once {
                self.impact(ent, &impact)?;
            }
            if self.is_free(ent) {
                break;
            }
            time_left -= time_left * trace.fraction;
            if planes.len() >= MAX_CLIP_PLANES {
                // "this shouldn't really happen"
                self.set_vector(ent, "velocity", Vec3::ZERO);
                match rule {
                    Slide::Id => {}
                    Slide::Fteqw => *steptrace = Some(trace),
                }
                return Ok(BLOCKED_FLOOR | BLOCKED_WALL);
            }
            match (rule, planes.first()) {
                (Slide::Fteqw, Some(first))
                    if f64::from((*first - normal).length()) < SAME_PLANE =>
                {
                    continue;
                }
                (Slide::Id | Slide::Fteqw, _) => {}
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
                    let crease = a.cross(*b);
                    let dir = match rule {
                        Slide::Id => crease,
                        Slide::Fteqw => crease.normalize().0,
                    };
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

/// `velocity` at a speed of `max` at most: `VectorLength`, the square root of the float dot product
/// taken in double (H2-12.3).
fn held_to(velocity: Vec3, max: f32) -> Vec3 {
    let length = velocity.length();
    if length > max {
        velocity * (max / length)
    } else {
        velocity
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

/// id's `IS_NAN(x)`, `((*(int *)&x) & nanmask) == nanmask` with `nanmask` `255<<23`: every
/// exponent bit set, so an infinity is one too (PHYS-6.6).
const fn is_nan(x: f32) -> bool {
    const NANMASK: u32 = 255 << 23;
    x.to_bits() & NANMASK == NANMASK
}

#[cfg(test)]
mod tests {
    use qs_units::Vec3;

    use super::{MoveType, clip_velocity};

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

    // spec PHYS-1.2: the movetype is read as id's switch on its int
    #[test]
    fn movetypes_from_their_floats() {
        assert_eq!(MoveType::from_float(-0.0), MoveType::None);
        assert_eq!(MoveType::from_float(9.0), MoveType::FlyMissile);
        assert_eq!(MoveType::from_float(10.0), MoveType::Bounce);
        assert_eq!(MoveType::from_float(-1.0), MoveType::Other(-1.0));
    }
}
