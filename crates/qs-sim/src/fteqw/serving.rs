// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_logfrag, PF_SendPacket, PF_resourcestatus, PF_clusterevent, PF_setpause, PF_finaleFinished_qex, PF_walkpathtogoal_qex, PR_GameCodePausedTic, PR_ShouldTogglePause
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_main.c, SV_PauseChanged

//! The builtins about the server's own work: its frag log, its pause and what it has loaded
//! (FTEBI-35).

use qc_builtins::engine_state::EngineProfile;
use qc_builtins::fte::Function;
use qc_builtins::moment::{Moment, Zone};
use qc_builtins::printf::general;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int};
use qs_units::Vec3;

use super::map::MapCall;
use super::placing::Answer;
use super::sending::Delivery;
use crate::clients::ClientId;
use crate::protocol::quakeworld::SVC_SETPAUSE;
use crate::server::ServerCall;

/// `RESSTATE_*`.
const NOT_KNOWN: f32 = 0.0;
const NOT_LOADED: f32 = 1.0;
const LOADED: f32 = 4.0;
const UNSUPPORTED: f32 = -1.0;
/// `RESTYPE_MODEL` and `RESTYPE_SOUND`.
const MODEL: i32 = 0;
const SOUND: i32 = 1;
/// The parts of a line of the frag log, by the bits of `fraglog_details`.
const NAMES: i32 = 1;
const TEAMS: i32 = 1 << 1;
const TIME: i32 = 1 << 2;
const WEAPON: i32 = 1 << 3;
const GUIDS: i32 = 1 << 4;
/// The lines that MVDSV writes.
const AS_MVDSV: i32 = 7;
const PARM2: u16 = 2;
/// `BUTTON_ATTACK`.
const ATTACK: u8 = 1;

/// `time`, a number of seconds since 1970, with no 0 in front of its parts.
fn plain_time(time: i64) -> Vec<u8> {
    /// The room for the text.
    const LONGEST: usize = 64;
    let zone = Zone::default();
    let text = Moment { time, zone }.strftime(b"%Y-%m-%d %H:%M:%S", LONGEST);
    let mut plain = Vec::with_capacity(text.len());
    for (at, byte) in text.iter().enumerate() {
        let before = at.checked_sub(1).and_then(|before| text.get(before));
        let starts = before.is_some_and(|before| !before.is_ascii_digit());
        if *byte != b'0' || !starts {
            plain.push(*byte);
        }
    }
    plain
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about the server's work.
    pub(super) fn serve(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Logfrag => self.logfrag(),
            Function::Setpause => self.setpause(),
            Function::Resourcestatus => self.resourcestatus(),
            // FTEBI-35.4: no packet leaves, and the program is told nothing.
            Function::SendPacket => self.text(0).and_then(|_| self.text_from(1)).map(|_| ()),
            // FTEBI-35.5: this server is not one of several.
            Function::Clusterevent => Ok(()),
            Function::Clustertransfer => self.clustertransfer(),
            Function::FinaleFinishedQex => self.finale_finished(),
            Function::WalkpathtogoalQex => self.answer(Answer::No),
            _ => return None,
        })
    }

    /// `PF_logfrag` (FTEBI-35.1).
    fn logfrag(&mut self) -> Result<(), RunError> {
        let (killer, killed) = (self.entity(0)?, self.entity(1)?);
        let mut world = self.world();
        let (Some(first), Some(second)) = (world.client_of(killer), world.client_of(killed)) else {
            return Ok(());
        };
        let details = float_to_int(world.setting_named("fraglog_details", 1.0));
        let mut line = match details {
            0 => return Ok(()),
            NAMES => b"\\".to_vec(),
            AS_MVDSV => b"\\frag\\".to_vec(),
            details => format!("\\\\{}\\", details.cast_unsigned()).into_bytes(),
        };
        let mut pair = |parts: [Vec<u8>; 2]| {
            for part in parts {
                line.extend(part);
                line.push(b'\\');
            }
        };
        if details & NAMES != 0 {
            pair([first, second].map(|id| world.name_of(id)));
        }
        if details & TEAMS != 0 {
            pair([first, second].map(|id| world.team_of(id)));
        }
        if details & TIME != 0 {
            let host = &world.server.builtins.engine().fte.host;
            line.extend(plain_time(host.system().now()));
            line.push(b'\\');
        }
        if details & WEAPON != 0 {
            let weapon = world.float(killer, "weapon");
            line.extend(general(weapon.into()).into_bytes());
            line.push(b'\\');
        }
        if details & GUIDS != 0 {
            line.extend_from_slice(b"\\\\");
        }
        line.push(b'\n');
        world.keep_frag(&line, &line);
        Ok(())
    }

    /// `PF_setpause` (FTEBI-35.2).
    fn setpause(&mut self) -> Result<(), RunError> {
        let is_paused = self.number_of(0)? != 0.0;
        let was_paused = core::mem::replace(&mut self.server.paused, is_paused);
        if was_paused != is_paused {
            self.server.fteqw.paused_for = 0.0;
            self.world().tell_pause()?;
        }
        self.answer(if was_paused { Answer::Yes } else { Answer::No })
    }

    /// `PF_resourcestatus` (FTEBI-35.3).
    fn resourcestatus(&mut self) -> Result<(), RunError> {
        let kind = float_to_int(self.number_of(0)?);
        let name = self.text(PARM2)?;
        let engine = self.server.builtins.engine();
        let is_listed =
            |names: &[String]| names.iter().skip(1).any(|listed| listed.as_bytes() == name);
        let state = match kind {
            // The models of a level are loaded as they are listed.
            MODEL if is_listed(&engine.model_precache) => LOADED,
            SOUND if is_listed(&engine.sound_precache) => NOT_LOADED,
            MODEL | SOUND => NOT_KNOWN,
            _ => UNSUPPORTED,
        };
        self.read(|call| call.call().return_float(state))
    }

    /// `PF_finaleFinished_qex`: whether a player holds the attack button.
    fn finale_finished(&mut self) -> Result<(), RunError> {
        let is_holding = self.server.clients.iter().any(|(_, slot)| {
            let buttons = slot
                .quake_world()
                .map_or(slot.cmd.buttons, |state| state.oldbuttons);
            buttons & ATTACK != 0
        });
        self.answer(if is_holding { Answer::Yes } else { Answer::No })
    }
}

impl ServerCall<'_, '_, '_> {
    /// `SV_PauseChanged`.
    fn tell_pause(&mut self) -> Result<(), RunError> {
        let is_paused = i32::from(self.server.paused);
        let message = self.message_of(|message| {
            message.write_byte(SVC_SETPAUSE.into());
            message.write_byte(is_paused);
        });
        for id in self.told() {
            self.send(id, Delivery::Reliable, &message)?;
        }
        Ok(())
    }

    /// `PR_GameCodePausedTic`: what a program under FTEQW does in a frame in which the game stands
    /// still (FTEBI-35.6).
    pub(crate) fn stand_still(&mut self, frametime: f64) -> Result<(), RunError> {
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => return Ok(()),
            EngineProfile::Fteqw => {}
        }
        self.server.fteqw.paused_for += frametime;
        let function = self.function_named(b"SV_PausedTic");
        if function == 0 {
            return Ok(());
        }
        let paused_for = double_to_float(self.server.fteqw.paused_for);
        self.set_parms(&[Vec3::new(paused_for, 0.0, 0.0)]);
        self.run(function)
    }

    /// `PR_ShouldTogglePause`: whether a program under FTEQW lets `by` pause the game, or go on
    /// with it; no client is the server itself (FTEBI-35.6).
    pub(crate) fn may_pause(&mut self, by: Option<ClientId>) -> Result<bool, RunError> {
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => return Ok(true),
            EngineProfile::Fteqw => {}
        }
        let function = self.function_named(b"SV_ShouldPause");
        if function == 0 {
            self.server.fteqw.paused_for = 0.0;
            return Ok(true);
        }
        let value = by.map_or(0, |id| self.value_of(id.edict()));
        self.set_global("self", Slot::from_i32(value));
        let paused = f32::from(u8::from(!self.server.paused));
        self.set_parms(&[Vec3::new(paused, 0.0, 0.0)]);
        self.run(function)?;
        let is_allowed = self.returned_vector().x() != 0.0;
        if is_allowed {
            self.server.fteqw.paused_for = 0.0;
        }
        Ok(is_allowed)
    }
}
