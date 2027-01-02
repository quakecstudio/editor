// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_logfrag, PF_SendPacket, PF_resourcestatus, PF_clusterevent, PF_clustertransfer, PF_setpause, PF_finaleFinished_qex, PF_walkpathtogoal_qex, PR_GameCodePausedTic, PR_ShouldTogglePause

//! The builtins of FTE's about the server's own work: its frag log, its pause and what it has
//! loaded; and what the program is told while the game stands still (FTEBI-35).

use qc_builtins::fte::{FteError, Function, general};
use qc_builtins::info::InfoTable;
use qc_builtins::moment::{Moment, Zone};
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int};
use qs_units::Vec3;

use super::ServerCall;
use crate::builtins::{PARM0, PARM1, PARM2};
use crate::clients::{ClientId, ClientSlot};
use crate::messages::Delivery;
use crate::protocol::SVC_SETPAUSE;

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
/// `BUTTON_ATTACK`.
const ATTACK: u8 = 1;

/// `time`, a number of seconds since 1970, with no 0 in front of its parts.
fn plain_time(time: i64) -> Vec<u8> {
    /// The room for the text.
    const LONGEST: usize = 64;
    let zone = Zone::default();
    let text = Moment { time, zone }.strftime(b"%Y-%m-%d %H:%M:%S", LONGEST);
    let mut plain = Vec::with_capacity(text.len());
    let mut before = b'0';
    for byte in text {
        if byte != b'0' || before.is_ascii_digit() {
            plain.push(byte);
        }
        before = byte;
    }
    plain
}

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one about the server's work.
    pub(crate) fn serving_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Logfrag => self.fte_logfrag(),
            Function::Setpause => self.setpause(),
            Function::Resourcestatus => self.resourcestatus(),
            // FTEBI-35.4: no packet leaves, and the program is told nothing. FTEBI-35.5: this
            // server is not one of several.
            Function::SendPacket | Function::Clusterevent => Ok(()),
            Function::Clustertransfer => self.clustertransfer(),
            Function::FinaleFinishedQex => self.finale_finished(),
            Function::WalkpathtogoalQex => self.set_return(0.0),
            _ => return None,
        })
    }

    /// `PF_logfrag` (FTEBI-35.1).
    fn fte_logfrag(&mut self) -> Result<(), RunError> {
        let (killer, killed) = (self.vm.parm_edict(PARM0)?, self.vm.parm_edict(PARM1)?);
        let (Some(first), Some(second)) = (self.client_of(killer), self.client_of(killed)) else {
            return Ok(());
        };
        let details = {
            let cvars = &self.server.builtins.engine().cvars;
            float_to_int(cvars.value("fraglog_details").unwrap_or(0.0))
        };
        let mut line = match details {
            0 => return Ok(()),
            NAMES => b"\\".to_vec(),
            AS_MVDSV => b"\\frag\\".to_vec(),
            details => format!("\\\\{}\\", details.cast_unsigned()).into_bytes(),
        };
        let mut add = |part: &[u8]| {
            line.extend_from_slice(part);
            line.push(b'\\');
        };
        if details & NAMES != 0 {
            for id in [first, second] {
                let slot = self.server.clients.get(id);
                add(slot.map_or(b"", |slot| &slot.name));
            }
        }
        if details & TEAMS != 0 {
            for id in [first, second] {
                add(&self.info_text(InfoTable::User(id.info_slot()), b"team"));
            }
        }
        if details & TIME != 0 {
            let system = self.server.builtins.engine().host.system();
            add(&plain_time(system.now()));
        }
        if details & WEAPON != 0 {
            add(general(self.float(killer, "weapon").into()).as_bytes());
        }
        if details & GUIDS != 0 {
            add(b"");
            add(b"");
        }
        line.push(b'\n');
        self.keep_frag(&line, &line);
        Ok(())
    }

    /// `PF_setpause` (FTEBI-35.2).
    fn setpause(&mut self) -> Result<(), RunError> {
        let is_paused = self.vm.parm_float(PARM0) != 0.0;
        let was_paused = core::mem::replace(&mut self.server.paused, is_paused);
        if was_paused != is_paused {
            self.server.fte.paused_for = 0.0;
            self.tell_pause()?;
        }
        self.set_return(f32::from(u8::from(was_paused)))
    }

    /// `SV_PauseChanged`: tells every client whether the game stands still.
    fn tell_pause(&mut self) -> Result<(), RunError> {
        let is_paused = i32::from(self.server.paused);
        let message = self.message_of(|message| {
            message.write_byte(SVC_SETPAUSE);
            message.write_byte(is_paused);
        });
        for id in self.server.clients.max().ids() {
            if self.is_told(id) {
                self.send(id, Delivery::Reliable, &message)?;
            }
        }
        Ok(())
    }

    /// `PF_resourcestatus` (FTEBI-35.3).
    fn resourcestatus(&mut self) -> Result<(), RunError> {
        let kind = float_to_int(self.vm.parm_float(PARM0));
        let name = self.parm_text(PARM2);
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
        self.set_return(state)
    }

    /// `PF_clustertransfer` of a server that is not one of several (FTEBI-35.5).
    fn clustertransfer(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        if self.client_of(n).is_none() {
            return self.refuse(FteError::Refused("PF_clustertransfer: not a player\n"));
        }
        if self.argc() > usize::from(PARM1) {
            let to = self.parm_text(PARM1);
            let message = [
                b"PF_clustertransfer: not running in mapcluster mode, ignoring transfer to "
                    .as_slice(),
                &to,
                b"\n",
            ];
            self.con_dprintf(&message.concat())?;
        }
        self.set_return_int(0)
    }

    /// `PF_finaleFinished_qex`: whether a player holds the attack button.
    fn finale_finished(&mut self) -> Result<(), RunError> {
        let is_held = |(_, slot): (ClientId, &ClientSlot)| slot.held_buttons() & ATTACK != 0;
        let is_holding = self.server.clients.iter().any(is_held);
        self.set_return(f32::from(u8::from(is_holding)))
    }

    /// `PR_GameCodePausedTic`: tells the program that the game has stood still for `frametime`
    /// seconds more (FTEBI-35.6).
    pub(crate) fn stand_still(&mut self, frametime: f64) -> Result<(), RunError> {
        if !self.is_ftes() {
            return Ok(());
        }
        self.server.fte.paused_for += frametime;
        let function = self.function_named(b"SV_PausedTic");
        let paused_for = double_to_float(self.server.fte.paused_for);
        self.vm
            .set_parm_vector(PARM0, Vec3::new(paused_for, 0.0, 0.0));
        self.run_if_there(function)
    }

    /// `PR_ShouldTogglePause`: whether the program lets `by` stop the game, or let it go on. No
    /// client is the server itself (FTEBI-35.6).
    pub(crate) fn may_toggle_pause(&mut self, by: Option<ClientId>) -> Result<bool, RunError> {
        if !self.is_ftes() {
            return Ok(true);
        }
        let function = self.function_named(b"SV_ShouldPause");
        if function != 0 {
            let value = by.map_or(0, |id| self.value_of(id.edict()));
            self.set_global("self", Slot::from_i32(value));
            let stops = f32::from(u8::from(!self.server.paused));
            self.vm.set_parm_vector(PARM0, Vec3::new(stops, 0.0, 0.0));
            self.run(function)?;
            if self.returned() == 0.0 {
                return Ok(false);
            }
        }
        self.server.fte.paused_for = 0.0;
        Ok(true)
    }

    /// Whether client `id` is a person's, which has connected.
    pub(crate) fn is_told(&self, id: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        slot.is_some_and(ClientSlot::is_told)
    }
}

#[cfg(test)]
mod tests {
    use super::plain_time;

    // spec FTEBI-35.1: the time has no 0 in front of a number
    #[test]
    fn a_time_has_no_zeros_in_front() {
        let text = |time: i64| String::from_utf8(plain_time(time)).unwrap_or_default();
        assert_eq!(text(1_000_000_000), "2001-9-9 1:46:40");
        assert_eq!(text(0), "1970-1-1 0:0:0");
        assert_eq!(text(946_722_600), "2000-1-1 10:30:0");
    }
}
