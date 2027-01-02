// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_infokey_Internal, PF_infokey_s, PF_infokey_f, PF_infokey_blob, PF_sv_serverkeystring, PF_sv_serverkeyfloat, PF_sv_serverkeyblob, PF_setserverkey, PF_getlocalinfo, PF_setlocalinfo, PF_ForceInfoKey_Internal, PF_ForceInfoKey, PF_ForceInfoKeyBlob, PF_setcolors, PF_matchclient, PF_CheckPlayerEXFlags_qex

//! The builtins that read and set what the server and its clients say of themselves (FTEBI-34).

use qc_builtins::fte::{FteError, Function};
use qc_builtins::info::{InfoChange, InfoTable};
use qc_progs::Game;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};

use super::{ClientId, ClientSlot, Lifecycle, Role, SlotKind};
use crate::builtins::{PARM0, PARM1, PARM2, PARM3};
use crate::protocol::ProtocolVersion;
use crate::server::ServerCall;
use crate::spawn::c_atof;
use crate::user_commands::{COLOR_MASK, COLOR_SHIFT, atoi};

/// `sizeof(value[0])` of `InfoBuf_ValueForKey`, less the end of the text.
const LONGEST_VALUE: usize = 1023;
const NO_DOWNLOAD: &[u8] = b"-1";
/// The keys of FTE's that no server of ours has a value for: its bans, its certificates and its
/// ranks.
const EMPTY_KEYS: [&[u8]; 8] = [
    b"guid",
    b"trustlevel",
    b"*VIP",
    b"*ismuted",
    b"*isdeaf",
    b"*iscrippled",
    b"*iscuffed",
    b"*islagged",
];
/// What `forceinfokey` gives for a client, and for the server.
const SET_CLIENTS: f32 = 1.0;
const SET_SERVERS: f32 = 2.0;
/// `PEF_CHANGEONLYNEW` and `PEF_CHANGENEVER`.
const ONLY_NEW_WEAPONS: f32 = 1.0;
const NEVER_CHANGE_WEAPON: f32 = 2.0;

/// Whom an info string is about.
#[derive(Clone, Copy, Debug)]
enum About {
    Server,
    Client(ClientId),
    /// An entity that is neither.
    Neither,
}

/// Whether the players are told that a client has another name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tell {
    Everyone,
    /// The program changed it, and knows what it does.
    NoOne,
}

/// A place in the program's memory, and how many bytes it has.
#[derive(Clone, Copy, Debug)]
struct Place {
    address: i32,
    size: i32,
}

/// Text up to its end, as C has it.
fn c_text(mut value: Vec<u8>) -> Vec<u8> {
    let end = value.iter().position(|byte| *byte == 0);
    value.truncate(end.unwrap_or(value.len()).min(LONGEST_VALUE));
    value
}

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one about info strings.
    pub(crate) fn info_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::InfokeyS => self.fte_infokey(),
            Function::InfokeyF => self.infokey_number(),
            Function::InfokeyBlob => self.infokey_blob(),
            Function::SvServerkeystring => self.server_key(),
            Function::SvServerkeyfloat => self.server_key_number(),
            Function::SvServerkeyblob => self.table_blob(
                InfoTable::Server,
                "PF_sv_serverkeyblob: invalid pointer/size\n",
            ),
            Function::Setserverkey => {
                self.set_table(InfoTable::Server, "PF_setserverkey: invalid pointer/size\n")
            }
            Function::Getlocalinfo => {
                self.table_blob(InfoTable::Local, "PF_getlocalinfo: invalid pointer/size\n")
            }
            Function::Setlocalinfo => {
                self.set_table(InfoTable::Local, "PF_setlocalinfo: invalid pointer/size\n")
            }
            Function::ForceInfoKey => self.force_key(),
            Function::ForceInfoKeyBlob => self.force_blob(),
            Function::Setcolors => self.fte_setcolors(),
            Function::Matchclient => self.matchclient(),
            Function::CheckPlayerEXFlagsQex => self.player_flags(),
            _ => return None,
        })
    }

    /// Whom the first parameter is.
    fn parm_about(&mut self) -> Result<About, RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        Ok(match self.client_of(n) {
            _ if n == 0 => About::Server,
            Some(id) => About::Client(id),
            None => About::Neither,
        })
    }

    /// `PF_infokey_Internal` (FTEBI-34.1).
    fn info_of(&mut self) -> Result<Vec<u8>, RunError> {
        let about = self.parm_about()?;
        let key = self.parm_text(PARM1);
        Ok(match about {
            About::Server => self.server_info(&key),
            About::Client(id) => self.client_info(id, &key),
            About::Neither => Vec::new(),
        })
    }

    fn fte_infokey(&mut self) -> Result<(), RunError> {
        let value = self.info_of()?;
        self.return_text(Some(value))
    }

    fn infokey_number(&mut self) -> Result<(), RunError> {
        let value = c_atof(&self.info_of()?);
        self.set_return(value)
    }

    /// `PF_infokey_blob` (FTEBI-34.3).
    fn infokey_blob(&mut self) -> Result<(), RunError> {
        let about = self.parm_about()?;
        let key = self.parm_text(PARM1);
        let given = |call: &Self, n: u16| {
            let is_given = call.argc() > usize::from(n);
            if is_given { call.vm.parm_raw(n) } else { 0 }
        };
        let place = Place {
            address: given(self, PARM2),
            size: given(self, PARM3),
        };
        let value = match about {
            About::Server => {
                let server = self.info_blob(InfoTable::Server, &key);
                server.or_else(|| self.info_blob(InfoTable::Local, &key))
            }
            About::Client(id) => self.info_blob(InfoTable::User(id.info_slot()), &key),
            About::Neither => None,
        }
        .unwrap_or_default();
        self.give_blob(&value, place, "PF_infokey_blob: invalid pointer/size\n")
    }

    /// The bytes of a value where the program wants them, and how many there are; only how many
    /// when it does not say where.
    fn give_blob(
        &mut self,
        value: &[u8],
        place: Place,
        message: &'static str,
    ) -> Result<(), RunError> {
        let length = i32::try_from(value.len()).unwrap_or(i32::MAX);
        let Place { address, size } = place;
        if address == 0 {
            return self.set_return_int(length);
        }
        // All of the place must be the program's, and not only what is written.
        let room = usize::try_from(size).ok();
        let held = room.and_then(|room| self.read_memory(address, room));
        let Some(mut bytes) = held else {
            return self.refuse(FteError::Refused(message));
        };
        for (byte, written) in bytes.iter_mut().zip(value) {
            *byte = *written;
        }
        let _written = self
            .vm
            .machine()
            .write_memory(address.cast_unsigned(), &bytes);
        self.set_return_int(length.min(size))
    }

    fn read_memory(&self, address: i32, size: usize) -> Option<Vec<u8>> {
        let machine = self.vm.machine_view();
        machine.read_memory(address.cast_unsigned(), size)
    }

    /// `PF_sv_serverkeystring`.
    fn server_key(&mut self) -> Result<(), RunError> {
        let key = self.parm_text(PARM0);
        let value = self.info_text(InfoTable::Server, &key);
        self.return_text(Some(value).filter(|value| !value.is_empty()))
    }

    /// `PF_sv_serverkeyfloat`.
    fn server_key_number(&mut self) -> Result<(), RunError> {
        let key = self.parm_text(PARM0);
        let value = self.info_text(InfoTable::Server, &key);
        let number = if value.is_empty() {
            self.parm_given(PARM1).unwrap_or(0.0)
        } else {
            c_atof(&value)
        };
        self.set_return(number)
    }

    /// `PF_sv_serverkeyblob` and `PF_getlocalinfo`.
    fn table_blob(&mut self, table: InfoTable, message: &'static str) -> Result<(), RunError> {
        let key = self.parm_text(PARM0);
        let value = self.info_blob(table, &key).unwrap_or_default();
        let has_place = self.argc() > usize::from(PARM1);
        let address = if has_place {
            self.vm.parm_raw(PARM1)
        } else {
            0
        };
        // The place needs only room for the bytes that go there.
        let length = i32::try_from(value.len()).unwrap_or(i32::MAX);
        let size = self.vm.parm_raw(PARM2).min(length);
        self.give_blob(&value, Place { address, size }, message)
    }

    /// `PF_setserverkey` and `PF_setlocalinfo` (FTEBI-34.4).
    fn set_table(&mut self, table: InfoTable, message: &'static str) -> Result<(), RunError> {
        let key = self.parm_text(PARM0);
        let value = if self.argc() > usize::from(PARM2) {
            let size = usize::try_from(self.vm.parm_raw(PARM2)).ok();
            size.and_then(|size| self.read_memory(self.vm.parm_raw(PARM1), size))
        } else {
            Some(self.parm_text(PARM1))
        };
        match value {
            Some(value) => {
                self.set_info(table, &key, &value);
                Ok(())
            }
            None => self.refuse(FteError::Refused(message)),
        }
    }

    /// `PF_ForceInfoKey_Internal` (FTEBI-34.5).
    fn force(&mut self, value: &[u8]) -> Result<(), RunError> {
        let about = self.parm_about()?;
        let key = self.parm_text(PARM1);
        let answer = match about {
            About::Server => {
                self.set_info(InfoTable::Server, &key, value);
                SET_SERVERS
            }
            About::Client(id) if self.is_in_use(id) => {
                self.force_userinfo(id, &key, value)?;
                SET_CLIENTS
            }
            About::Client(_) => {
                self.con_dprintf(b"PF_ForceInfoKey: inactive client\n")?;
                0.0
            }
            About::Neither => {
                self.con_dprintf(b"PF_ForceInfoKey: not world or client\n")?;
                0.0
            }
        };
        self.set_return(answer)
    }

    fn force_key(&mut self) -> Result<(), RunError> {
        let value = self.parm_text(PARM2);
        self.force(&value)
    }

    /// `PF_ForceInfoKeyBlob`.
    fn force_blob(&mut self) -> Result<(), RunError> {
        let address = self.vm.parm_raw(PARM2);
        let size = usize::try_from(self.vm.parm_raw(PARM3)).unwrap_or(0);
        let value = if address >= 0 {
            self.read_memory(address, size)
        } else {
            // The end of the text may be a part of the value.
            let mut text = self.parm_text(PARM2);
            text.push(0);
            text.get(..size).map(<[u8]>::to_vec)
        };
        match value {
            Some(value) => self.force(&value),
            None => Ok(()),
        }
    }

    /// `PF_setcolors` (FTEBI-34.7).
    fn fte_setcolors(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let colors = float_to_int(self.vm.parm_float(PARM1));
        let Some(id) = self.client_of(n) else {
            return self.con_printf(b"tried to setcolor a non-client\n");
        };
        let bottom = colors & COLOR_MASK;
        self.set_float(n, "team", int_to_float(bottom.saturating_add(1)));
        let table = InfoTable::User(id.info_slot());
        let top = colors.wrapping_shr(COLOR_SHIFT);
        self.set_info(table, b"topcolor", top.to_string().as_bytes());
        self.set_info(table, b"bottomcolor", bottom.to_string().as_bytes());
        self.read_userinfo(id, Tell::Everyone)
    }

    /// `PF_matchclient` (FTEBI-34.8).
    fn matchclient(&mut self) -> Result<(), RunError> {
        let name = self.parm_text(PARM0);
        let found = self.clients_named(&name);
        let one = match (self.parm_given(PARM1), found.as_slice()) {
            (None, [one]) => Some(*one),
            (None, _) => None,
            (Some(place), found) => usize::try_from(float_to_int(place))
                .ok()
                .and_then(|place| found.get(place).copied()),
        };
        // The number of the entity, and not its value.
        let number = one.map_or(0, |id| i32::try_from(id.edict()).unwrap_or(0));
        self.set_return_int(number)
    }

    /// `PF_CheckPlayerEXFlags_qex` (FTEBI-34.9).
    fn player_flags(&mut self) -> Result<(), RunError> {
        let flags = match self.parm_about()? {
            About::Client(id) => {
                let table = InfoTable::User(id.info_slot());
                let own = self.info_text(table, b"w_switch");
                let wish = if own.is_empty() {
                    self.info_text(table, b"b_switch")
                } else {
                    own
                };
                match atoi(&wish) {
                    0 => ONLY_NEW_WEAPONS,
                    1 => NEVER_CHANGE_WEAPON,
                    _ => 0.0,
                }
            }
            About::Server | About::Neither => 0.0,
        };
        self.set_return(flags)
    }

    /// `InfoBuf_BlobForKey`: the bytes of a value, and `None` for a key without one.
    pub(crate) fn info_blob(&self, table: InfoTable, key: &[u8]) -> Option<Vec<u8>> {
        let cvars = &self.server.builtins.engine().cvars;
        cvars.info().blob_for_key(table, key)
    }

    /// `InfoBuf_ValueForKey`.
    pub(crate) fn info_text(&self, table: InfoTable, key: &[u8]) -> Vec<u8> {
        c_text(self.info_blob(table, key).unwrap_or_default())
    }

    /// Sets a key. The clients are told of a change after the frame, when they may know it
    /// (FTEBI-34.10).
    pub(crate) fn set_info(&mut self, table: InfoTable, key: &[u8], value: &[u8]) -> InfoChange {
        let cvars = &mut self.server.builtins.engine_mut().cvars;
        cvars.info_mut().set_blob_for_key(table, key, value)
    }

    /// Whether there is a client in slot `id`.
    pub(super) fn is_in_use(&self, id: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        slot.is_some_and(ClientSlot::is_in_use)
    }

    /// What a server says of itself, as `infokey` gives it.
    fn server_info(&self, key: &[u8]) -> Vec<u8> {
        if key == b"*version" && self.is_on("pr_imitatemvdsv") {
            return b"2.40".to_vec();
        }
        if key == b"modelname" {
            let models = &self.server.builtins.engine().model_precache;
            let map = models.get(1);
            return map.map_or_default(|name| name.as_bytes().to_vec());
        }
        let value = self.info_text(InfoTable::Server, key);
        if value.is_empty() {
            self.info_text(InfoTable::Local, key)
        } else {
            value
        }
    }

    /// What `infokey` gives of a client.
    fn client_info(&self, id: ClientId, key: &[u8]) -> Vec<u8> {
        if EMPTY_KEYS.contains(&key) || key.starts_with(b"*cert_") {
            return Vec::new();
        }
        let Some(slot) = self.server.clients.get(id) else {
            return Vec::new();
        };
        let is_bot = slot.kind == SlotKind::Bot;
        match key {
            b"ip" | b"realip" if !slot.is_in_use() => Vec::new(),
            b"ip" | b"realip" if is_bot => b"bot".to_vec(),
            b"ip" | b"realip" => b"QLoopBack".to_vec(),
            // Our client runs no program of the game's.
            b"csqcactive" | b"*csqcactive" => b"0".to_vec(),
            b"ping" | b"svping" if is_bot => b"0".to_vec(),
            b"ping" | b"svping" => self.ping_of(id).to_string().into_bytes(),
            b"challenge" => {
                let challenge = slot.challenge.unwrap_or(0).cast_unsigned();
                challenge.to_string().into_bytes()
            }
            b"*userid" => slot.userid().to_string().into_bytes(),
            b"download" => slot.percent_downloaded().map_or_else(
                || NO_DOWNLOAD.to_vec(),
                |part| part.to_string().into_bytes(),
            ),
            b"protocol" if is_bot => Vec::new(),
            b"protocol" => self.protocol_name().to_vec(),
            _ => self.info_text(InfoTable::User(id.info_slot()), key),
        }
    }

    /// `SV_CalcPing`: the ping of client `id` in milliseconds.
    pub(crate) fn ping_of(&self, id: ClientId) -> i32 {
        match self.game() {
            Game::QuakeWorld => {
                let cvars = &self.server.builtins.engine().cvars;
                cvars.info().ping(id.info_slot())
            }
            Game::Quake | Game::Hexen2 => {
                let slot = self.server.clients.get(id);
                slot.map_or(0, ClientSlot::mean_ping_ms)
            }
        }
    }

    /// What FTE calls the protocol that the clients speak.
    fn protocol_name(&self) -> &'static [u8] {
        match self.game() {
            Game::QuakeWorld => b"quakeworld+",
            Game::Quake | Game::Hexen2 => match self.server.messages.protocol.version() {
                ProtocolVersion::NetQuake => b"quake",
                ProtocolVersion::FitzQuake | ProtocolVersion::Hexen2 => b"fitz666+fte2",
                ProtocolVersion::Rmq => b"rmq999+fte2",
            },
        }
    }

    /// `PF_ForceInfoKey_Internal`, for a client.
    fn force_userinfo(&mut self, id: ClientId, key: &[u8], value: &[u8]) -> Result<(), RunError> {
        let table = InfoTable::User(id.info_slot());
        match self.set_info(table, key, value) {
            InfoChange::Same => return Ok(()),
            InfoChange::Changed => {}
        }
        self.read_userinfo(id, Tell::NoOne)?;
        if key != b"*spectator" {
            return Ok(());
        }
        let role = match atoi(&self.info_text(table, key)) {
            0 => Role::Player,
            _ => Role::Spectator,
        };
        let slot = self.server.clients.get_mut(id);
        match slot.map(ClientSlot::lifecycle_mut) {
            Some(Lifecycle::QuakeWorld(client)) => client.role = role,
            Some(Lifecycle::Quake(_) | Lifecycle::Hexen2(_)) | None => {}
        }
        Ok(())
    }
}
