// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_phys.c, SV_Physics, SV_RunEntity, SV_RunNewmis, SV_SetMoveVars

//! What only QuakeWorld's server frame has (`docs/spec/quakeworld.md`, QW-5): its state, the clock
//! its physics run on, and the one run of an entity for each value of that clock.

use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::double_to_float;

use crate::server::ServerCall;
use qs_bytes::crc::crc_block;

use qs_bsp::MapChecksums;

use super::rules::NewMissile;
use crate::clients::connection::{Datagram, NetAdr};
use crate::messages::Redirect;
use crate::pmove::{MoveVars, PmoveGlobals};
use crate::server::ModelFiles;
use crate::settings::Setting;
use crate::world::WorldError;
use crate::world::quakeworld::operator::GameDir;
use crate::world::quakeworld::{
    Challenges, Cheats, Files, FloodProt, FrameStats, IpFilters, Masters, ServerLog,
};

/// `SV_RunNewmis`'s `host_frametime = 0.05;` (QW-5.5).
const NEWMIS_FRAMETIME: f64 = 0.05;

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

impl ServerCall<'_, '_, '_> {
    /// `SV_SetMoveVars` (QW-7.3): the movement settings, read once when the level spawns,
    /// `entgravity` 1.
    pub(crate) fn set_move_vars(&mut self) {
        self.server.quakeworld.movevars = MoveVars {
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

    /// The start of QuakeWorld's `SV_Physics` (QW-5.2): the frame time of a run, or `None` until
    /// `sv_mintic` has passed since the last one.
    pub(super) fn begin_run(&mut self) -> Option<f64> {
        let realtime = self.server.quakeworld.realtime;
        let mut frametime = realtime - self.server.quakeworld.old_time;
        if frametime < f64::from(self.setting(Setting::MinTic)) {
            return None;
        }
        let maxtic = f64::from(self.setting(Setting::MaxTic));
        if frametime > maxtic {
            frametime = maxtic;
        }
        self.server.quakeworld.old_time = realtime;
        self.set_global("frametime", Slot::from_f32(double_to_float(frametime)));
        Some(frametime)
    }

    /// `SV_RunEntity` (QW-5.4): an entity runs once for each `realtime`.
    pub(super) fn run_once_a_clock(&mut self, ent: usize, frametime: f64) -> Result<(), RunError> {
        let now = double_to_float(self.server.quakeworld.realtime);
        #[expect(
            clippy::float_cmp,
            reason = "spec QW-5.4: id compares lastruntime == (float)realtime"
        )]
        let ran = self.float(ent, "lastruntime") == now;
        if ran {
            return Ok(());
        }
        self.set_float(ent, "lastruntime", now);
        self.move_entity(ent, frametime).map(drop)
    }

    /// `SV_RunNewmis` (QW-5.5): the entity `newmis` names runs at once, a twentieth of a second,
    /// which stays the frame time for the rest of the frame's entities. FTE's puts the frame time
    /// back, and runs it only with `sv_gameplayfix_multiplethinks` on (FTEBI-21.65). Returns the
    /// frame time.
    pub(crate) fn run_newmis(&mut self, frametime: f64) -> Result<f64, RunError> {
        let rule = self.server.rules.new_missile;
        let newmis = match rule {
            NewMissile::None => return Ok(frametime),
            NewMissile::RestoresTime if !self.is_on("sv_gameplayfix_multiplethinks") => 0,
            NewMissile::KeepsTime | NewMissile::RestoresTime => {
                self.named_global("newmis").as_i32()
            }
        };
        if newmis == 0 {
            return Ok(frametime);
        }
        let ent = self.edict_of(newmis);
        self.set_named_global("newmis", [Slot::ZERO]);
        self.run_entity(ent, NEWMIS_FRAMETIME)?;
        Ok(match rule {
            NewMissile::RestoresTime => f64::from(self.global("frametime").as_f32()),
            NewMissile::None | NewMissile::KeepsTime => NEWMIS_FRAMETIME,
        })
    }
}
