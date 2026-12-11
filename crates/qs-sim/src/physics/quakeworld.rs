// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_phys.c, SV_Physics, SV_ProgStartFrame, SV_RunEntity, SV_RunNewmis, SV_Push, SV_PushMove, SV_Physics_Pusher, SV_SetMoveVars

//! QuakeWorld's server frame (`docs/spec/quakeworld.md`, QW-5 and QW-6): the physics run on the
//! server's own clock, once enough time has passed, and the clients are moved from their packets
//! instead. What QuakeWorld's movers share with Quake's is in the parent module, with each
//! difference there.

use qc_progs::QW_LIMIT_MAX_CLIENTS;
use qc_types::Slot;
use qc_vm::convert::{double_to_float, float_to_int};
use qc_vm::{ErrorKind, RunError};

use super::{MoveType, Solid, add, is_zero, subtract, test_entity_position};
use crate::builtins::{FL_ONGROUND, SimCall};
use qs_bytes::crc::crc_block;

use qs_bsp::MapChecksums;

use crate::builtins::ModelFiles;
use crate::clients::connection::{Datagram, NetAdr};
use crate::messages::Redirect;
use crate::pmove::{MoveVars, PmoveGlobals};
use crate::settings::Setting;
use crate::world::WorldError;
use crate::world::quakeworld::operator::GameDir;
use crate::world::quakeworld::{
    Challenges, Cheats, Files, FloodProt, FrameStats, IpFilters, Masters, ServerLog,
};

/// `SV_RunNewmis`'s `host_frametime = 0.05;` (QW-5.5).
const NEWMIS_FRAMETIME: f64 = 0.05;
/// `SV_Physics_Pusher`'s `if (l > 1.0/64)`: a think that moved its pusher further is pushed
/// (QW-6.6).
const SNAP_LENGTH: f64 = 1.0 / 64.0;
/// `SOLID_BSP`, the pusher's solid while `SV_Push` tests the others (QW-6.4).
const SOLID_BSP: f32 = 4.0;

/// QuakeWorld's server state the physics read: its clocks and the level's movement settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct QuakeWorldServer {
    /// `realtime`, the time the server has run, which `SV_Frame` advances unless paused (QW-5.1).
    pub(crate) realtime: f64,
    /// `SV_Physics`'s `static double old_time`, the `realtime` of its last run (QW-5.2).
    pub(crate) old_time: f64,
    /// `movevars`, set when the level spawns (QW-7.3).
    pub(crate) movevars: MoveVars,
    /// `svs.spawncount`, which each level's spawn counts up from 0, and `spawn` and `begin`
    /// name (QW-8.2, QW-8.3).
    pub(crate) spawncount: i32,
    /// `SV_CheckVars`' `static char *pw, *spw`, the `password` and `spectator_password` it last
    /// saw, as how many times each had been set (QW-9.4); `None` before its first check.
    pub(crate) checked_passwords: Option<(Option<u32>, Option<u32>)>,
    /// pmove.c's globals as the last move left them, which no level clears (QW-10.13,
    /// QW-11.3).
    pub(crate) pmove: PmoveGlobals,
    /// `sv_redirected` and `outputbuf`: the client whose user command is running, whose prints
    /// it gathers (QW-13.2).
    pub(crate) redirect: Option<Redirect>,
    /// `sv.model_player_checksum` and `sv.eyes_player_checksum`, read when the level spawns.
    pub(crate) model_checks: ModelChecks,
    /// `sv.worldmodel->checksum` and `checksum2`, the map's (QW-7.5).
    pub(crate) map_checksums: MapChecksums,
    /// `SVC_DirectConnect`'s `static int userid`, counted up for each connect that gets past
    /// the passwords, which no level clears (QW-13.5).
    pub(crate) userid: i32,
    /// The game directory the console's `gamedir` last chose, kept from level to level
    /// (QW-15.2).
    pub(crate) gamedir: GameDir,
    /// The host's files the server writes (QW-18.2, QW-20).
    pub(crate) files: Files,
    /// The frag log and the console log (QW-20).
    pub(crate) log: ServerLog,
    /// `svs.challenges`, a challenge for each address that asked (QW-21.5).
    pub(crate) challenges: Challenges,
    /// The out-of-band packets sent to the server, oldest first, which the next frame reads
    /// (QW-21.2).
    pub(crate) connectionless: Vec<(NetAdr, Vec<u8>)>,
    /// The packets sent outside a link to the world's own clients and other addresses,
    /// oldest first: the server's, and one client's to another (QW-21.2, QW-21.14).
    pub(crate) out_of_band: Vec<Datagram>,
    /// `svs.stats`, the frames' times and the packets read (QW-23.1).
    pub(crate) stats: FrameStats,
    /// The master servers and their heartbeats (QW-23.2).
    pub(crate) masters: Masters,
    /// `ipfilters`, the addresses the server bans or lets in (QW-23.3).
    pub(crate) filters: IpFilters,
    /// `sv_allow_cheats`, `-cheats`' (QW-23.4).
    pub(crate) cheats: Cheats,
    /// `say`'s flood protection (QW-13.11, QW-23.8).
    pub(crate) floodprot: FloodProt,
}

/// `SV_CheckModel`'s CRCs of `progs/player.mdl` and `progs/eyes.mdl` (QW-13.8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModelChecks {
    pub(crate) player: u16,
    pub(crate) eyes: u16,
}

/// The models `SV_SpawnServer` checks, `sv.model_player_checksum` and
/// `sv.eyes_player_checksum`'s.
const CHECKED_MODELS: [&str; 2] = ["progs/player.mdl", "progs/eyes.mdl"];

impl ModelChecks {
    /// `SV_CheckModel ("progs/player.mdl")` and `"progs/eyes.mdl"`'s, `crc = CRC_Block(buf,
    /// com_filesize);`, from the game's files.
    ///
    /// # Errors
    ///
    /// [`WorldError::MissingModel`] for a model the game does not have: id's `CRC_Block (NULL,
    /// -1)` reads through the null pointer and the server crashes (QW-13.8).
    pub(crate) fn read(files: &ModelFiles) -> Result<Self, WorldError> {
        let check = |name: &'static str| {
            files(name)
                .map(|bytes| crc_block(&bytes))
                .ok_or(WorldError::MissingModel(name))
        };
        let [player, eyes] = CHECKED_MODELS;
        Ok(Self {
            player: check(player)?,
            eyes: check(eyes)?,
        })
    }
}

impl QuakeWorldServer {
    /// The server as `SV_SpawnServer` starts a level on it (QW-7.1): `svs.spawncount++`, with
    /// `realtime` and `SV_Physics`'s `old_time` going on, and `movevars` set again once the
    /// entities spawn (QW-7.3).
    pub(crate) fn next_level(self) -> Self {
        Self {
            spawncount: self.spawncount.wrapping_add(1),
            movevars: MoveVars::default(),
            ..self
        }
    }
}

impl SimCall<'_, '_, '_> {
    /// `SV_SetMoveVars` (QW-7.3): the movement settings, read once when the level spawns,
    /// `entgravity` 1.
    pub(crate) fn set_move_vars(&mut self) {
        self.sim.quakeworld.movevars = MoveVars {
            gravity: self.setting(Setting::Gravity),
            stopspeed: self.setting(Setting::StopSpeed),
            maxspeed: self.setting(Setting::MaxSpeed),
            spectatormaxspeed: self.setting(Setting::SpectatorMaxSpeed),
            accelerate: self.setting(Setting::Accelerate),
            airaccelerate: self.setting(Setting::AirAccelerate),
            wateraccelerate: self.setting(Setting::WaterAccelerate),
            friction: self.setting(Setting::Friction),
            waterfriction: self.setting(Setting::WaterFriction),
            entgravity: 1.0,
        };
    }

    /// QuakeWorld's `SV_Physics` (QW-5.2, QW-5.3): nothing until `sv_mintic` has passed since
    /// the last run, then `StartFrame` and every edict but the clients', in order.
    pub(crate) fn physics_quakeworld(&mut self) -> Result<(), RunError> {
        let realtime = self.sim.quakeworld.realtime;
        let mut frametime = realtime - self.sim.quakeworld.old_time;
        if frametime < f64::from(self.setting(Setting::MinTic)) {
            return Ok(());
        }
        let maxtic = f64::from(self.setting(Setting::MaxTic));
        if frametime > maxtic {
            frametime = maxtic;
        }
        self.sim.quakeworld.old_time = realtime;
        self.set_global("frametime", Slot::from_f32(double_to_float(frametime)));
        self.prog_start_frame()?;
        let mut n = 0;
        while n < self.context.machine_view().edicts().num_edicts() {
            if !self.is_free(n) {
                if self.global("force_retouch").as_f32() != 0.0 {
                    self.link(n, true)?;
                }
                // "clients are run directly from packets"
                if n == 0 || n > QW_LIMIT_MAX_CLIENTS {
                    self.run_entity(n, frametime)?;
                    frametime = self.run_newmis(frametime)?;
                }
            }
            n = n.saturating_add(1);
        }
        let retouch = self.global("force_retouch").as_f32();
        if retouch != 0.0 {
            self.set_global("force_retouch", Slot::from_f32(retouch - 1.0));
        }
        Ok(())
    }

    /// `SV_ProgStartFrame` (QW-5.3): `StartFrame` with `self` and `other` the world.
    pub(crate) fn prog_start_frame(&mut self) -> Result<(), RunError> {
        let world = self.value_of(0);
        self.set_global("self", Slot::from_i32(world));
        self.set_global("other", Slot::from_i32(world));
        self.set_time(self.clock());
        let start = self.global("StartFrame").as_i32();
        self.run(start)
    }

    /// `SV_RunEntity` (QW-5.4): an entity runs once for each `realtime`.
    fn run_entity(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        let now = double_to_float(self.sim.quakeworld.realtime);
        #[expect(
            clippy::float_cmp,
            reason = "spec QW-5.4: id compares lastruntime == (float)realtime"
        )]
        let ran = self.float(ent, "lastruntime") == now;
        if ran {
            return Ok(());
        }
        self.set_float(ent, "lastruntime", now);
        match self.movetype(ent) {
            MoveType::Push => self.physics_pusher_quakeworld(ent, frametime),
            MoveType::None => self.run_think(ent, frametime).map(drop),
            MoveType::Noclip => self.physics_noclip(ent, frametime),
            MoveType::Step => self.physics_step(ent, frametime),
            MoveType::Toss | MoveType::Bounce | MoveType::Fly | MoveType::FlyMissile => {
                self.physics_toss(ent, frametime)
            }
            other @ (MoveType::Walk
            | MoveType::BounceMissile
            | MoveType::Follow
            | MoveType::PushPull
            | MoveType::Swim
            | MoveType::Other(_)) => {
                let value = float_to_int(other.to_float());
                Err(self.context.run_error(ErrorKind::Fatal {
                    message: format!("SV_Physics: bad movetype {value}"),
                }))
            }
        }
    }

    /// `SV_RunNewmis` (QW-5.5): the entity `newmis` names runs at once, a twentieth of a second,
    /// which stays the frame time for the rest of the frame's entities. Returns the frame time.
    pub(crate) fn run_newmis(&mut self, frametime: f64) -> Result<f64, RunError> {
        let newmis = self.global("newmis").as_i32();
        if newmis == 0 {
            return Ok(frametime);
        }
        let ent = self.edict_of(newmis);
        self.set_global("newmis", Slot::from_i32(0));
        self.run_entity(ent, NEWMIS_FRAMETIME)?;
        Ok(NEWMIS_FRAMETIME)
    }

    /// QuakeWorld's `SV_Physics_Pusher` (QW-6.6): Quake's (PHYS-3.1) with QuakeWorld's push,
    /// and a think that moved its pusher pushes the others along that move.
    fn physics_pusher_quakeworld(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        let oldltime = self.float(ent, "ltime");
        let thinktime = self.float(ent, "nextthink");
        // PHYS-9.7: `thinktime < ent->v.ltime + host_frametime` is compared in double, and
        // `movetime = host_frametime` stored as a float.
        let movetime = if f64::from(thinktime) < f64::from(oldltime) + frametime {
            let movetime = thinktime - oldltime;
            if movetime < 0.0 { 0.0 } else { movetime }
        } else {
            double_to_float(frametime)
        };
        if movetime != 0.0 {
            self.push_move_quakeworld(ent, movetime)?;
        }
        if thinktime > oldltime && thinktime <= self.float(ent, "ltime") {
            let oldorg = self.vector(ent, "origin");
            self.set_float(ent, "nextthink", 0.0);
            self.set_time(self.clock());
            let value = self.value_of(ent);
            let world = self.value_of(0);
            self.set_global("self", Slot::from_i32(value));
            self.set_global("other", Slot::from_i32(world));
            let think = self.function(ent, "think");
            self.run(think)?;
            if self.is_free(ent) {
                return Ok(());
            }
            let origin = self.vector(ent, "origin");
            let moved = subtract(origin, oldorg);
            if f64::from(length(moved)) > SNAP_LENGTH {
                self.set_vector(ent, "origin", oldorg);
                self.push(ent, moved)?;
            }
        }
        Ok(())
    }

    /// QuakeWorld's `SV_PushMove` (QW-6.5): the pusher's `ltime` advances only when its push
    /// was not blocked.
    fn push_move_quakeworld(&mut self, pusher: usize, movetime: f32) -> Result<(), RunError> {
        let velocity = self.vector(pusher, "velocity");
        if is_zero(velocity) {
            let ltime = self.float(pusher, "ltime");
            self.set_float(pusher, "ltime", ltime + movetime);
            return Ok(());
        }
        let step = velocity.map(|v| v * movetime);
        if self.push(pusher, step)? {
            let ltime = self.float(pusher, "ltime");
            self.set_float(pusher, "ltime", ltime + movetime);
        }
        Ok(())
    }

    /// `SV_Push` (QW-6.4): moves `pusher` by `step` and each entity in its way or riding it,
    /// none by a trace; whether nothing blocked it.
    fn push(&mut self, pusher: usize, step: [f32; 3]) -> Result<bool, RunError> {
        let mins = add(self.vector(pusher, "absmin"), step);
        let maxs = add(self.vector(pusher, "absmax"), step);
        let pushorig = self.vector(pusher, "origin");
        self.set_vector(pusher, "origin", add(pushorig, step));
        self.link(pusher, false)?;
        let mut moved: Vec<(usize, [f32; 3])> = Vec::new();
        let mut check = 1;
        while check < self.context.machine_view().edicts().num_edicts() {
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
            // Already stuck with the pusher out of the way: left where it is.
            self.set_float(pusher, "solid", 0.0);
            let block = self.stuck(n)?;
            self.set_float(pusher, "solid", SOLID_BSP);
            if block {
                continue;
            }
            let riding =
                self.flags(n) & FL_ONGROUND != 0 && self.entity(n, "groundentity") == pusher;
            if !riding {
                let (absmin, absmax) = (self.vector(n, "absmin"), self.vector(n, "absmax"));
                let apart = absmin.iter().zip(maxs).any(|(a, m)| *a >= m)
                    || absmax.iter().zip(mins).any(|(a, m)| *a <= m);
                if apart || !self.stuck(n)? {
                    continue;
                }
            }
            let from = self.vector(n, "origin");
            moved.push((n, from));
            self.set_vector(n, "origin", add(from, step));
            if !self.stuck(n)? {
                // "pushed ok"
                self.link(n, false)?;
                continue;
            }
            // "if it is ok to leave in the old position, do it"
            let origin = self.vector(n, "origin");
            self.set_vector(n, "origin", subtract(origin, step));
            if !self.stuck(n)? {
                moved.pop();
                continue;
            }
            let (mins_n, maxs_n) = (self.vector(n, "mins"), self.vector(n, "maxs"));
            #[expect(clippy::float_cmp, reason = "spec QW-6.4: id tests mins[0] == maxs[0]")]
            let flat = mins_n[0] == maxs_n[0];
            if flat {
                self.link(n, false)?;
                continue;
            }
            if matches!(self.solid(n), Solid::Not | Solid::Trigger) {
                // "corpse"
                let corpse = [0.0, 0.0, mins_n[2]];
                self.set_vector(n, "mins", corpse);
                self.set_vector(n, "maxs", corpse);
                self.link(n, false)?;
                continue;
            }
            self.set_vector(pusher, "origin", pushorig);
            self.link(pusher, false)?;
            let blocked = self.function(pusher, "blocked");
            if blocked != 0 {
                let (p, o) = (self.value_of(pusher), self.value_of(n));
                self.set_global("self", Slot::from_i32(p));
                self.set_global("other", Slot::from_i32(o));
                self.run(blocked)?;
            }
            for (m, from) in moved {
                self.set_vector(m, "origin", from);
                self.link(m, false)?;
            }
            return Ok(false);
        }
        Ok(true)
    }

    /// `SV_TestEntityPosition`: whether entity `n` is in a solid where it stands.
    fn stuck(&self, n: usize) -> Result<bool, RunError> {
        test_entity_position(self, n).map_err(|e| self.error(e))
    }
}

/// `Length`: the float sum of the squares, its square root in double stored to a float
/// (`QW/client/mathlib.c`).
fn length([x, y, z]: [f32; 3]) -> f32 {
    let sum = x * x + y * y + z * z;
    double_to_float(f64::from(sum).sqrt())
}

#[cfg(test)]
mod tests;
