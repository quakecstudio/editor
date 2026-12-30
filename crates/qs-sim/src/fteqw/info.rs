// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_infokey_Internal, PF_infokey_s, PF_infokey_f, PF_infokey_blob, PF_sv_serverkeystring, PF_sv_serverkeyfloat, PF_sv_serverkeyblob, PF_setserverkey, PF_getlocalinfo, PF_setlocalinfo, PF_ForceInfoKey_Internal, PF_ForceInfoKey, PF_ForceInfoKeyBlob, PF_setcolors, PF_matchclient, PF_CheckPlayerEXFlags_qex
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_main.c, SV_CalcPing, SV_ExtractFromUserinfo, SV_FixupName, SV_DeDupeName, SV_InfoChanged
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_SendUserinfoChange, SV_BroadcastUserinfoChange, SV_SyncInfoBuf, SV_UpdateToReliableMessages
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_ccmds.c, SV_GetClientForString
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, InfoBuf_ReadKey, InfoBuf_NeedsEncoding, InfoBuf_IsLarge, deleetstring

//! The builtins that read and set what the server and its clients say of themselves
//! (FTEBI-34).

use qc_builtins::engine_state::{EngineProfile, StaticBuffer};
use qc_builtins::fte::funstring::{Glyph, Marks, drawn, marked_text};
use qc_builtins::fte::parse::{Escapes, Quotes, quoted};
use qc_builtins::fte::{Function, MapOrigin};
use qc_builtins::info::{InfoChange, InfoTable};
use qc_builtins::userinfo::atoi;
use qc_progs::Game;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_bytes::unicode::Encoding;

use super::map::MapCall;
use super::sending::Delivery;
use crate::builtins::PARM3;
use crate::clients::{ClientId, Lifecycle, Role, SlotKind};
use crate::messages::PRINT_HIGH;
use crate::protocol::quakeworld::{SVC_SERVERINFO, SVC_SETINFO};
use crate::protocol::{
    ProtocolVersion, SVC_SETVIEW, SVC_STUFFTEXT, SVC_UPDATECOLORS, SVC_UPDATEFRAGS, SVC_UPDATENAME,
};
use crate::server::ServerCall;
use crate::spawn::c_atof;

/// `sizeof(value[0])` of `InfoBuf_ValueForKey`, less the end of the text.
const LONGEST_VALUE: usize = 1023;
/// A key or a value of this length is one that QuakeWorld's own messages do not carry.
const LARGE: usize = 64;
/// The most bytes that a name keeps, and the ones that `client->name` holds.
const LONGEST_NAME: usize = 40;
const CLIENT_NAME: usize = 31;
/// `sizeof(newname)`.
const NAME_BUFFER: usize = 80;
/// How many digits a number in front of a name that was taken may have.
const NAME_DIGITS: usize = 3;
/// Quake's pictures in the characters of a font.
const FIRST_PICTOGRAM: u32 = 0xe100;
const LAST_PICTOGRAM: u32 = 0xe1ff;
/// A client may take this many names in so many seconds.
const NAME_SPAM_COUNT: i32 = 4;
const NAME_SPAM_SECONDS: f64 = 5.0;
/// The two colours of a player in one byte, and the last colour that there is.
const TOP_COLORS: i32 = 16;
const COLOR_MASK: i32 = 15;
const LAST_COLOR: i32 = 13;
/// `quotedval` and `quotedkey`.
const QUOTED: usize = 8192;
/// The frags that tell NetQuake's clients of one that watches.
const WATCHING: i32 = -999;
const NO_DOWNLOAD: &[u8] = b"-1";
/// The keys of FTEQW's that no server of ours has a value for: its bans, its certificates and its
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
/// `PEF_CHANGEONLYNEW` and `PEF_CHANGENEVER`.
const ONLY_NEW_WEAPONS: f32 = 1.0;
const NEVER_CHANGE_WEAPON: f32 = 2.0;

/// Whom an info string is about.
#[derive(Clone, Copy, Debug)]
enum Subject {
    Server,
    Client(ClientId),
    /// An entity that is neither.
    Neither,
}

/// Whether the players are told of what a client's info string changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tell {
    Everyone,
    /// The program changed it, and knows what it does.
    NoOne,
}

/// Text up to its end, as C has it.
fn c_text(mut value: Vec<u8>) -> Vec<u8> {
    let end = value.iter().position(|byte| *byte == 0);
    value.truncate(end.unwrap_or(value.len()).min(LONGEST_VALUE));
    value
}

/// `InfoBuf_IsLarge`: whether QuakeWorld's own messages cannot carry it.
fn is_large(part: &[u8]) -> bool {
    let is_unsafe =
        |byte: &u8| matches!(byte, 0 | 255 | b'\\' | b'"' | b'\n' | b'\r' | b'$' | b';');
    part.len() >= LARGE || part.iter().any(is_unsafe)
}

/// `deleetstring`: a name without what makes one look like another.
fn plain_name(name: &[u8]) -> Vec<u8> {
    const LAST_LOW: u8 = 0xa0;
    const HIGH_BIT: u8 = 0x80;
    /// Quake's golden digits.
    const GOLDEN: core::ops::Range<u8> = 18..27;
    let plain = |byte: &u8| {
        if *byte == u8::MAX {
            return None;
        }
        let low = if *byte >= LAST_LOW {
            *byte & !HIGH_BIT
        } else {
            *byte
        };
        Some(match low {
            b'3' => b'e',
            b'4' => b'a',
            b'0' => b'o',
            b'1' | b'7' => b'l',
            b'_' | b' ' | b'~' => return None,
            low if GOLDEN.contains(&low) => low.wrapping_sub(GOLDEN.start).wrapping_add(b'0'),
            low => low.to_ascii_lowercase(),
        })
    };
    name.iter().filter_map(plain).collect()
}

/// Whether `part` is somewhere in `text`.
fn holds(text: &[u8], part: &[u8]) -> bool {
    part.is_empty() || text.windows(part.len()).any(|place| place == part)
}

/// `iswhite`.
const fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | 12 | 138 | 160)
}

/// A name without the number that was put in front of it when it was taken.
fn unnumbered(name: &[u8]) -> &[u8] {
    let Some(rest) = name.strip_prefix(b"(") else {
        return name;
    };
    let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if !(1..=NAME_DIGITS).contains(&digits) {
        return name;
    }
    let after = rest.get(digits..).unwrap_or_default();
    after.strip_prefix(b")").unwrap_or(name)
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one about info strings.
    pub(super) fn info(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::InfokeyS => self.infokey(),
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
            Function::Setcolors => self.setcolors(),
            Function::Matchclient => self.matchclient(),
            Function::CheckPlayerEXFlagsQex => self.player_flags(),
            _ => return None,
        })
    }

    pub(super) fn give_text(&mut self, text: Vec<u8>) -> Result<(), RunError> {
        self.read(|call| call.call().return_string(text))
    }

    pub(super) fn give_int(&mut self, value: i32) -> Result<(), RunError> {
        self.read(|call| call.call().return_int(value))
    }

    fn subject(&mut self) -> Result<Subject, RunError> {
        let n = self.entity(0)?;
        Ok(match self.world().client_of(n) {
            _ if n == 0 => Subject::Server,
            Some(id) => Subject::Client(id),
            None => Subject::Neither,
        })
    }

    /// `PF_infokey_Internal` (FTEBI-34.1).
    fn info_of(&mut self) -> Result<Vec<u8>, RunError> {
        let subject = self.subject()?;
        let key = self.text(1)?;
        let mut world = self.world();
        Ok(match subject {
            Subject::Server => world.server_info(&key),
            Subject::Client(id) => world.client_info(id, &key),
            Subject::Neither => Vec::new(),
        })
    }

    fn infokey(&mut self) -> Result<(), RunError> {
        let value = self.info_of()?;
        self.give_text(value)
    }

    fn infokey_number(&mut self) -> Result<(), RunError> {
        let value = c_atof(&self.info_of()?);
        self.read(|call| call.call().return_float(value))
    }

    /// `PF_infokey_blob` (FTEBI-34.3).
    fn infokey_blob(&mut self) -> Result<(), RunError> {
        let subject = self.subject()?;
        let key = self.text(1)?;
        let argc = self.call().argc();
        let pointer = if argc > 2 { self.whole(2)? } else { 0 };
        let size = if argc > PARM3 { self.whole(PARM3)? } else { 0 };
        let mut world = self.world();
        let value = match subject {
            Subject::Server => {
                let server = world.blob(InfoTable::Server, &key);
                server.or_else(|| world.blob(InfoTable::Local, &key))
            }
            Subject::Client(id) => {
                world.refresh_userinfo(id);
                world.blob(InfoTable::User(id.info_slot()), &key)
            }
            Subject::Neither => None,
        }
        .unwrap_or_default();
        let message = "PF_infokey_blob: invalid pointer/size\n";
        self.give_blob(&value, pointer, size, message)
    }

    pub(super) fn whole(&mut self, n: u16) -> Result<i32, RunError> {
        self.read(|call| call.call().int(n))
    }

    /// The bytes of a value where the program wants them, and how many there are; only how many
    /// when it does not say where.
    pub(super) fn give_blob(
        &mut self,
        value: &[u8],
        pointer: i32,
        size: i32,
        message: &'static str,
    ) -> Result<(), RunError> {
        let length = i32::try_from(value.len()).unwrap_or(i32::MAX);
        if pointer == 0 {
            return self.give_int(length);
        }
        if self.call().write_pointer(pointer, size, value).is_none() {
            return self.refuse(message);
        }
        self.give_int(length.min(size))
    }

    /// `PF_sv_serverkeystring`.
    fn server_key(&mut self) -> Result<(), RunError> {
        let key = self.text(0)?;
        let value = self.world().info_text(InfoTable::Server, &key);
        if value.is_empty() {
            return self.give_int(0);
        }
        self.give_text(value)
    }

    /// `PF_sv_serverkeyfloat`.
    fn server_key_number(&mut self) -> Result<(), RunError> {
        let key = self.text(0)?;
        let value = self.world().info_text(InfoTable::Server, &key);
        let number = if value.is_empty() {
            self.optional(1)?.unwrap_or(0.0)
        } else {
            c_atof(&value)
        };
        self.read(|call| call.call().return_float(number))
    }

    /// `PF_sv_serverkeyblob` and `PF_getlocalinfo`.
    fn table_blob(&mut self, table: InfoTable, message: &'static str) -> Result<(), RunError> {
        let key = self.text(0)?;
        let value = self.world().blob(table, &key).unwrap_or_default();
        let has_place = self.call().argc() > 1;
        let pointer = if has_place { self.whole(1)? } else { 0 };
        // The place needs only room for the bytes that go there.
        let length = i32::try_from(value.len()).unwrap_or(i32::MAX);
        let size = if pointer == 0 {
            0
        } else {
            self.whole(2)?.min(length)
        };
        self.give_blob(&value, pointer, size, message)
    }

    /// `PF_setserverkey` and `PF_setlocalinfo` (FTEBI-34.4).
    fn set_table(&mut self, table: InfoTable, message: &'static str) -> Result<(), RunError> {
        let key = self.text(0)?;
        let value = if self.call().argc() > 2 {
            let (pointer, size) = (self.whole(1)?, self.whole(2)?);
            self.call().read_pointer(pointer, size)
        } else {
            Some(self.text(1)?)
        };
        match value {
            Some(value) => self.world().set_blob(table, &key, &value).map(|_| ()),
            None => self.refuse(message),
        }
    }

    /// `PF_ForceInfoKey_Internal` (FTEBI-34.5).
    fn force(&mut self, value: &[u8]) -> Result<(), RunError> {
        let subject = self.subject()?;
        let key = self.text(1)?;
        let mut world = self.world();
        let answer = match subject {
            Subject::Server => {
                world.set_blob(InfoTable::Server, &key, value)?;
                2.0
            }
            Subject::Client(id) if world.is_connected(id) => {
                world.force_userinfo(id, &key, value)?;
                1.0
            }
            Subject::Client(_) => {
                self.call()
                    .developer_print(b"PF_ForceInfoKey: inactive client\n");
                0.0
            }
            Subject::Neither => {
                self.call()
                    .developer_print(b"PF_ForceInfoKey: not world or client\n");
                0.0
            }
        };
        self.read(|call| call.call().return_float(answer))
    }

    fn force_key(&mut self) -> Result<(), RunError> {
        let value = self.text(2)?;
        self.force(&value)
    }

    /// `PF_ForceInfoKeyBlob`.
    fn force_blob(&mut self) -> Result<(), RunError> {
        let pointer = self.whole(2)?;
        let size = self.whole(PARM3)?.max(0);
        let value = if pointer >= 0 {
            self.call().read_pointer(pointer, size)
        } else {
            // The end of the text may be a part of the value.
            let mut text = self.text(2)?;
            text.push(0);
            let size = usize::try_from(size).unwrap_or(usize::MAX);
            text.get(..size).map(<[u8]>::to_vec)
        };
        match value {
            Some(value) => self.force(&value),
            None => Ok(()),
        }
    }

    /// `PF_setcolors` (FTEBI-34.7).
    fn setcolors(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let colors = float_to_int(self.number_of(1)?);
        let mut world = self.world();
        let Some(id) = world.client_of(n) else {
            return world.con_printf(b"tried to setcolor a non-client\n");
        };
        let bottom = colors & COLOR_MASK;
        world.set_float(n, "team", int_to_float(bottom.saturating_add(1)));
        world.refresh_userinfo(id);
        let table = InfoTable::User(id.info_slot());
        let top = colors.div_euclid(TOP_COLORS).to_string().into_bytes();
        let bottom = bottom.to_string().into_bytes();
        let top = world.set_quietly(table, b"topcolor", &top);
        let bottom = world.set_quietly(table, b"bottomcolor", &bottom);
        world.read_userinfo(id, Tell::Everyone)?;
        for (key, change) in [(b"topcolor".as_slice(), top), (b"bottomcolor", bottom)] {
            if change == InfoChange::Changed {
                world.tell_userinfo(id, key)?;
            }
        }
        Ok(())
    }

    /// `PF_matchclient` (FTEBI-34.8).
    fn matchclient(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        let place = self.optional(1)?.map(float_to_int);
        let found = self.world().clients_named(&name);
        let one = match (place, found.as_slice()) {
            (None, [one]) => Some(*one),
            (None, _) => None,
            (Some(place), found) => usize::try_from(place)
                .ok()
                .and_then(|place| found.get(place).copied()),
        };
        // FTEBI-34.8: the number of the entity, and not its value.
        let number = one.map_or(0, |id| i32::try_from(id.edict()).unwrap_or(0));
        self.give_int(number)
    }

    /// `PF_CheckPlayerEXFlags_qex` (FTEBI-34.9).
    fn player_flags(&mut self) -> Result<(), RunError> {
        let flags = match self.subject()? {
            Subject::Client(id) => {
                let table = InfoTable::User(id.info_slot());
                let world = self.world();
                let own = world.info_text(table, b"w_switch");
                let wish = if own.is_empty() {
                    world.info_text(table, b"b_switch")
                } else {
                    own
                };
                match atoi(&wish) {
                    0 => ONLY_NEW_WEAPONS,
                    1 => NEVER_CHANGE_WEAPON,
                    _ => 0.0,
                }
            }
            Subject::Server | Subject::Neither => 0.0,
        };
        self.read(|call| call.call().return_float(flags))
    }

    /// `PF_clustertransfer` of a server that is not one of several.
    pub(super) fn clustertransfer(&mut self) -> Result<(), RunError> {
        let Subject::Client(_) = self.subject()? else {
            self.give_int(0)?;
            return self.refuse("PF_clustertransfer: not a player\n");
        };
        if self.call().argc() > 1 {
            let to = self.text(1)?;
            let message = [
                b"PF_clustertransfer: not running in mapcluster mode, ignoring transfer to "
                    .as_slice(),
                &to,
                b"\n",
            ];
            self.call().developer_print(&message.concat());
        }
        self.give_int(0)
    }
}

impl ServerCall<'_, '_, '_> {
    pub(super) fn blob(&self, table: InfoTable, key: &[u8]) -> Option<Vec<u8>> {
        let cvars = &self.server.builtins.engine().cvars;
        cvars.info().blob_for_key(table, key)
    }

    /// `InfoBuf_ValueForKey`.
    pub(super) fn info_text(&self, table: InfoTable, key: &[u8]) -> Vec<u8> {
        c_text(self.blob(table, key).unwrap_or_default())
    }

    pub(super) fn set_quietly(&mut self, table: InfoTable, key: &[u8], value: &[u8]) -> InfoChange {
        let cvars = &mut self.server.builtins.engine_mut().cvars;
        cvars.info_mut().set_blob_for_key(table, key, value)
    }

    /// `SV_SpawnServer`: what the server says of a level that it starts (FTEBI-48.3).
    pub(crate) fn tell_level(&mut self, startspot: &[u8]) {
        let cheats = if self.is_on("sv_cheats") { "ON" } else { "" };
        let origin = match self.server.builtins.engine().fte.map {
            MapOrigin::Ordinary => "",
            MapOrigin::HalfLife => "30",
        };
        for (key, value) in [
            (b"*cheats".as_slice(), cheats.as_bytes()),
            (b"*bspversion", origin.as_bytes()),
            (b"*startspot", startspot),
        ] {
            let _change = self.set_quietly(InfoTable::Server, key, value);
        }
    }

    /// Sets a key of the server's, and tells the clients when they may know it.
    pub(super) fn set_blob(
        &mut self,
        table: InfoTable,
        key: &[u8],
        value: &[u8],
    ) -> Result<InfoChange, RunError> {
        let change = self.set_quietly(table, key, value);
        if table == InfoTable::Server && change == InfoChange::Changed {
            self.tell_server_info(key)?;
        }
        Ok(change)
    }

    /// The clients that are told of a change: people's, once they have connected.
    pub(super) fn told(&self) -> Vec<ClientId> {
        let is_told = |id: &ClientId| {
            let slot = self.server.clients.get(*id);
            slot.is_some_and(|slot| slot.kind == SlotKind::Local && slot.is_in_use())
        };
        self.server.clients.max().ids().filter(is_told).collect()
    }

    /// What a server says of itself, as `infokey` gives it.
    fn server_info(&self, key: &[u8]) -> Vec<u8> {
        if key == b"*version" && self.setting_named("pr_imitatemvdsv", 0.0) != 0.0 {
            return b"2.40".to_vec();
        }
        if key == b"modelname" {
            let models = &self.server.builtins.engine().model_precache;
            return models
                .get(1)
                .map_or_default(|name| name.as_bytes().to_vec());
        }
        let value = self.info_text(InfoTable::Server, key);
        if value.is_empty() {
            self.info_text(InfoTable::Local, key)
        } else {
            value
        }
    }

    /// What `infokey` gives of a client.
    fn client_info(&mut self, id: ClientId, key: &[u8]) -> Vec<u8> {
        if EMPTY_KEYS.contains(&key) || key.starts_with(b"*cert_") {
            return Vec::new();
        }
        self.refresh_userinfo(id);
        let Some(slot) = self.server.clients.get(id) else {
            return Vec::new();
        };
        let is_person = slot.kind == SlotKind::Local;
        match key {
            b"ip" | b"realip" => if !slot.is_in_use() {
                b"".as_slice()
            } else if is_person {
                b"QLoopBack".as_slice()
            } else {
                b"bot"
            }
            .to_vec(),
            b"csqcactive" | b"*csqcactive" => {
                u8::from(self.is_listening(id)).to_string().into_bytes()
            }
            b"ping" | b"svping" => {
                if !is_person {
                    return b"0".to_vec();
                }
                let ping = match self.game() {
                    Game::QuakeWorld => {
                        let cvars = &self.server.builtins.engine().cvars;
                        cvars.info().ping(id.info_slot())
                    }
                    Game::Quake | Game::Hexen2 => slot.mean_ping_ms(),
                };
                ping.to_string().into_bytes()
            }
            b"challenge" => {
                let challenge = slot.challenge.unwrap_or(0).cast_unsigned();
                challenge.to_string().into_bytes()
            }
            b"*userid" => slot.userid(id).to_string().into_bytes(),
            b"download" => {
                let percent = slot.percent_downloaded();
                percent.map_or_else(
                    || NO_DOWNLOAD.to_vec(),
                    |percent| percent.to_string().into_bytes(),
                )
            }
            b"protocol" if !is_person => Vec::new(),
            b"protocol" => match self.game() {
                Game::QuakeWorld => b"quakeworld+",
                Game::Quake | Game::Hexen2 => match self.server.messages.protocol.version() {
                    ProtocolVersion::NetQuake => b"quake".as_slice(),
                    ProtocolVersion::FitzQuake | ProtocolVersion::Hexen2 => b"fitz666+fte2",
                    ProtocolVersion::Rmq => b"rmq999+fte2",
                },
            }
            .to_vec(),
            _ => self.info_text(InfoTable::User(id.info_slot()), key),
        }
    }

    /// `client->name`.
    pub(crate) fn name_of(&self, id: ClientId) -> Vec<u8> {
        let slot = self.server.clients.get(id);
        slot.map_or_default(|slot| slot.name.clone())
    }

    /// `client->team`.
    pub(super) fn team_of(&mut self, id: ClientId) -> Vec<u8> {
        self.refresh_userinfo(id);
        self.info_text(InfoTable::User(id.info_slot()), b"team")
    }

    /// Whether there is a client in slot `id`.
    fn is_connected(&self, id: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        slot.is_some_and(|slot| slot.is_in_use())
    }

    /// Puts what a client of NetQuake's or Hexen II's is called, and its colours, in its info
    /// string: its own protocol has commands for them, and FTEQW reads those as keys.
    pub(super) fn refresh_userinfo(&mut self, id: ClientId) {
        match self.game() {
            Game::QuakeWorld => return,
            Game::Quake | Game::Hexen2 => {}
        }
        let Some(slot) = self.server.clients.get(id) else {
            return;
        };
        if !slot.is_in_use() {
            let info = self.server.builtins.engine_mut().cvars.info_mut();
            info.clear_user(id.info_slot());
            return;
        }
        let (name, slot_kind) = (slot.name.clone(), slot.kind);
        let table = InfoTable::User(id.info_slot());
        let colors = [slot.colors.div_euclid(TOP_COLORS), slot.colors & COLOR_MASK];
        // Only the program names its bots, and what it said stays as it is.
        if slot_kind != SlotKind::Bot {
            self.set_quietly(table, b"name", &name);
        }
        for (key, color) in [b"topcolor".as_slice(), b"bottomcolor"]
            .into_iter()
            .zip(colors)
        {
            // A colour that no slot can hold is still what the program set.
            let kept = atoi(&self.info_text(table, key));
            if shown_color(kept) != color || self.blob(table, key).is_none() {
                self.set_quietly(table, key, color.to_string().as_bytes());
            }
        }
        self.settle_team(id);
    }

    /// The team that a client's colour puts it in, in its info string (FTEBI-34.6).
    fn settle_team(&mut self, id: ClientId) -> InfoChange {
        let table = InfoTable::User(id.info_slot());
        let bottom = atoi(&self.info_text(table, b"bottomcolor"));
        let team = match self.game() {
            Game::Quake => format!("t{}", bottom.cast_unsigned()).into_bytes(),
            Game::QuakeWorld | Game::Hexen2 => {
                let key = format!("team{}", bottom.cast_unsigned());
                self.info_text(InfoTable::Local, key.as_bytes())
            }
        };
        if team.is_empty() {
            return InfoChange::Same;
        }
        self.set_quietly(table, b"team", &team)
    }

    /// `PF_ForceInfoKey_Internal`, for a client.
    fn force_userinfo(&mut self, id: ClientId, key: &[u8], value: &[u8]) -> Result<(), RunError> {
        self.refresh_userinfo(id);
        let table = InfoTable::User(id.info_slot());
        if self.set_quietly(table, key, value) == InfoChange::Same {
            return Ok(());
        }
        self.read_userinfo(id, Tell::NoOne)?;
        if key == b"*spectator" {
            let role = match atoi(&self.info_text(table, key)) {
                0 => Role::Player,
                _ => Role::Spectator,
            };
            let slot = self.server.clients.get_mut(id);
            match slot.map(|slot| slot.lifecycle_mut()) {
                Some(Lifecycle::QuakeWorld(client)) => client.role = role,
                Some(Lifecycle::Quake(_) | Lifecycle::Hexen2(_)) | None => {}
            }
        }
        self.tell_userinfo(id, key)
    }

    /// `SV_ExtractFromUserinfo` (FTEBI-34.6): what the server itself reads of a client's info
    /// string.
    pub(crate) fn read_userinfo(&mut self, id: ClientId, tell: Tell) -> Result<(), RunError> {
        let table = InfoTable::User(id.info_slot());
        if self.settle_team(id) == InfoChange::Changed && tell == Tell::Everyone {
            self.tell_userinfo(id, b"team")?;
        }
        let wanted = self.blob(table, b"name").unwrap_or_default();
        let wanted = if is_large(&wanted) {
            Vec::new()
        } else {
            wanted
        };
        let name = self.free_name(id, &wanted);
        let name = self.rename(id, name, tell)?;
        let is_bot = self
            .server
            .clients
            .get(id)
            .is_some_and(|slot| slot.kind != SlotKind::Local);
        if !is_bot {
            self.set_quietly(table, b"name", &name);
        }
        let read = |world: &Self, key| atoi(&world.info_text(table, key));
        let colors = shown_color(read(self, b"topcolor"))
            .saturating_mul(TOP_COLORS)
            .saturating_add(shown_color(read(self, b"bottomcolor")));
        let level = self.info_text(table, b"msg");
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Ok(());
        };
        slot.colors = colors;
        match slot.lifecycle_mut() {
            Lifecycle::QuakeWorld(client) => {
                if !level.is_empty() {
                    client.message_level = atoi(&level);
                }
            }
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => {}
        }
        self.set_extra(id.edict(), "clientcolors", int_to_float(colors));
        self.give_team(id);
        Ok(())
    }

    /// The part of `SV_UpdateToReliableMessages` that has the clients follow what the program
    /// changes of its players: their colours, their names and whose eyes they look through
    /// (FTENET-6.2).
    pub(super) fn follow_players(&mut self) -> Result<(), RunError> {
        match self.server.builtins.engine().profile {
            EngineProfile::Id | EngineProfile::VkQuake => return Ok(()),
            EngineProfile::Fteqw => {}
        }
        let ids: Vec<ClientId> = self.server.clients.max().ids().collect();
        for id in ids {
            let Some(slot) = self.server.clients.get(id).filter(|slot| slot.is_spawned()) else {
                continue;
            };
            let (n, colors) = (id.edict(), slot.colors);
            let table = InfoTable::User(id.info_slot());
            let wanted = float_to_int(self.extra(n, "clientcolors"));
            if wanted != colors {
                let top = wanted.checked_div(TOP_COLORS).unwrap_or(0);
                let bottom = wanted & COLOR_MASK;
                self.set_quietly(table, b"topcolor", top.to_string().as_bytes());
                self.set_quietly(table, b"bottomcolor", bottom.to_string().as_bytes());
                self.read_userinfo(id, Tell::Everyone)?;
                for key in [b"topcolor".as_slice(), b"bottomcolor"] {
                    self.tell_userinfo(id, key)?;
                }
            }
            self.follow_camera(id)?;
            let name = self.string_text(self.entity_raw(n, "netname"));
            let old = self.name_of(id);
            if name == old {
                continue;
            }
            let line = [
                b"Client ",
                &*old,
                b" programatically renamed to ",
                &name,
                b"\n",
            ]
            .concat();
            self.con_dprintf(&line)?;
            self.set_quietly(table, b"name", &name);
            self.read_userinfo(id, Tell::Everyone)?;
            let now = self.name_of(id);
            if now != old {
                self.tell_userinfo(id, b"name")?;
            }
            let strings = &mut self.server.builtins.engine_mut().strings;
            let value = strings.set_static(StaticBuffer::ClientName(id.info_slot()), now);
            self.set_entity_raw(n, "netname", value);
        }
        Ok(())
    }

    /// `clientcamera`, the entity whose eyes client `id` is to look through.
    fn follow_camera(&mut self, id: ClientId) -> Result<(), RunError> {
        let own = id.edict();
        let camera = match self.extra_raw(own, "clientcamera") {
            0 => return Ok(()),
            camera => self.edict_of(camera),
        };
        if self.viewing(id).through.unwrap_or(own) == camera {
            return Ok(());
        }
        self.viewing(id).through = Some(camera).filter(|camera| *camera != own);
        let bytes = self.message_of(|message| {
            message.write_byte(SVC_SETVIEW);
            message.write_entity(camera);
        });
        self.send(id, Delivery::Reliable, &bytes)
    }

    /// The part of `SV_ExtractFromUserinfo` that gives a client its new name, and the name it has
    /// then.
    fn rename(&mut self, id: ClientId, name: Vec<u8>, tell: Tell) -> Result<Vec<u8>, RunError> {
        let kept = name.get(..CLIENT_NAME).unwrap_or(&name).to_vec();
        let role = self.role_of(id);
        let realtime = self.server.quakeworld.realtime;
        let is_paused = self.server.paused;
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Ok(name);
        };
        let old = slot.name.clone();
        if old == kept {
            return Ok(name);
        }
        let is_there = slot.is_spawned();
        if !old.is_empty() && !is_paused {
            match slot.lifecycle_mut() {
                Lifecycle::QuakeWorld(client) => {
                    if client.last_name_time == 0.0
                        || realtime - client.last_name_time > NAME_SPAM_SECONDS
                    {
                        client.last_name_count = 0;
                        client.last_name_time = realtime;
                    } else {
                        let count = client.last_name_count;
                        client.last_name_count = count.saturating_add(1);
                        if count > NAME_SPAM_COUNT && tell == Tell::Everyone {
                            return Ok(old);
                        }
                    }
                }
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => {}
            }
        }
        slot.name.clone_from(&kept);
        if !old.is_empty() && is_there && role == Role::Player && tell == Tell::Everyone {
            let line = [&old, b" changed their name to ".as_slice(), &name, b"\n"].concat();
            self.print_to_all(PRINT_HIGH, &line)?;
        }
        let strings = &mut self.server.builtins.engine_mut().strings;
        let value = strings.set_static(StaticBuffer::ClientName(id.info_slot()), kept);
        self.set_entity_raw(id.edict(), "netname", value);
        Ok(name)
    }

    /// `SV_FixupName`: a name without what no name may have.
    fn fit_name(&mut self, name: &[u8]) -> Vec<u8> {
        let is_refused =
            |byte: u8| matches!(byte, b':' | b'\\' | b'$' | b'\r' | b'\n' | b'"' | u8::MAX);
        let is_skipped =
            |byte: &&u8| is_blank(**byte) || is_refused(**byte) || matches!(byte, 1 | 2);
        let kept = name
            .iter()
            .skip_while(is_skipped)
            .copied()
            .filter(|byte| !is_refused(*byte))
            .take(NAME_BUFFER.saturating_sub(1))
            .collect::<Vec<_>>();
        let encoding =
            Encoding::from_setting(float_to_int(self.setting_named("com_parseutf8", 0.0)));
        let line = drawn(&Glyph::PLAIN.parse(&kept, NAME_BUFFER, Marks::Read, encoding));
        let keeps_high = self.setting_named("sv_highchars", 1.0) != 0.0;
        let is_hidden = line.iter().any(|glyph| {
            glyph.is_hidden()
                || glyph.is_link_mark()
                || (FIRST_PICTOGRAM..=LAST_PICTOGRAM).contains(&glyph.code)
                || !keeps_high && glyph.is_second_set()
        });
        let mut shown = marked_text(&line, NAME_BUFFER, encoding);
        if shown.is_empty() || is_hidden {
            shown = b"unnamed".to_vec();
        }
        while shown.len() > 1 && shown.last().is_some_and(|byte| is_blank(*byte)) {
            shown.pop();
        }
        shown
    }

    /// `SV_DeDupeName`: a name that no other client has.
    fn free_name(&mut self, id: ClientId, wanted: &[u8]) -> Vec<u8> {
        let slot = self.server.clients.get(id);
        let is_bot = slot.is_some_and(|slot| slot.kind != SlotKind::Local);
        if is_bot && wanted.is_empty() {
            return Vec::new();
        }
        let mut name = self.fit_name(wanted);
        name.truncate(LONGEST_NAME);
        if is_bot {
            return name;
        }
        let basic = plain_name(&name);
        if basic.is_empty() || holds(&basic, b"console") {
            name = b"unnamed".to_vec();
        }
        let others = self
            .server
            .clients
            .iter()
            .filter(|(other, slot)| *other != id && slot.is_in_use())
            .map(|(_, slot)| slot.name.clone())
            .collect::<Vec<_>>();
        for number in 1_u32.. {
            if !others.iter().any(|other| other.eq_ignore_ascii_case(&name)) {
                break;
            }
            // Room for a number in front of it.
            const CUT: usize = CLIENT_NAME - 3;
            if name.len() > CLIENT_NAME {
                name.truncate(CUT);
            }
            let mut rest = unnumbered(&name).to_vec();
            rest.truncate(LONGEST_NAME);
            name = [format!("({number})").as_bytes(), &rest].concat();
        }
        name
    }

    /// `SV_GetClientForString`: the clients that a name, a number or `*` names, in order.
    fn clients_named(&self, name: &[u8]) -> Vec<ClientId> {
        let ids = self.server.clients.max().ids();
        let there = ids.filter(|id| self.is_connected(*id));
        if name == b"*" {
            return there.collect();
        }
        if name.iter().all(u8::is_ascii_digit) {
            let number = atoi(name);
            return there
                .filter(|id| {
                    let slot = self.server.clients.get(*id);
                    slot.is_some_and(|slot| slot.userid(*id) == number)
                })
                .take(1)
                .collect();
        }
        let wanted = plain_name(name);
        let is_named = |id: &ClientId| {
            let slot = self.server.clients.get(*id);
            slot.is_some_and(|slot| holds(&plain_name(&slot.name), &wanted))
        };
        there.filter(is_named).collect()
    }

    /// `SV_BroadcastUserinfoChange` (FTEBI-34.10): a key of client `about` as every client there
    /// is told of it.
    pub(super) fn tell_userinfo(&mut self, about: ClientId, key: &[u8]) -> Result<(), RunError> {
        let table = InfoTable::User(about.info_slot());
        let blob = self.blob(table, key).unwrap_or_default();
        // A key that starts so is between a client and its server.
        if key.starts_with(b"_") || is_large(key) || is_large(&blob) {
            return Ok(());
        }
        let message = match self.game() {
            Game::QuakeWorld => self.message_of(|message| {
                message.write_byte(SVC_SETINFO.into());
                message.write_byte(about.byte());
                message.write_string(key);
                message.write_string(&blob);
            }),
            Game::Quake | Game::Hexen2 => self.quake_userinfo(about, key, &blob),
        };
        for id in self.told() {
            self.send(id, Delivery::Reliable, &message)?;
        }
        Ok(())
    }

    /// The change of a key as NetQuake's clients are told of it: by its own message when NetQuake
    /// has one, and by FTEQW's text.
    fn quake_userinfo(&self, about: ClientId, key: &[u8], value: &[u8]) -> Vec<u8> {
        let slot = self.server.clients.get(about);
        let byte = about.byte();
        let word = |text| quoted(text, QUOTED, Quotes::Written, Escapes::None);
        let text = [
            format!("//ui {} ", about.slot()).as_bytes(),
            &word(key),
            b" ",
            &word(value),
            b"\n",
        ]
        .concat();
        self.message_of(|message| {
            match key {
                b"name" => {
                    message.write_byte(SVC_UPDATENAME);
                    message.write_byte(byte);
                    message.write_string(value);
                }
                b"topcolor" | b"bottomcolor" => {
                    message.write_byte(SVC_UPDATECOLORS);
                    message.write_byte(byte);
                    message.write_byte(slot.map_or(0, |slot| slot.colors));
                }
                b"*spectator" => {
                    message.write_byte(SVC_UPDATEFRAGS);
                    message.write_byte(byte);
                    let frags = slot.map_or(0, |slot| slot.old_frags);
                    message.write_short(if atoi(value) == 1 { WATCHING } else { frags });
                }
                _ => {}
            }
            message.write_byte(SVC_STUFFTEXT);
            message.write_string(&text);
        })
    }

    /// A key of the server's as every client is told of it.
    fn tell_server_info(&mut self, key: &[u8]) -> Result<(), RunError> {
        let value = self.blob(InfoTable::Server, key).unwrap_or_default();
        if is_large(key) || is_large(&value) {
            return Ok(());
        }
        let message = match self.game() {
            Game::QuakeWorld => self.message_of(|message| {
                message.write_byte(SVC_SERVERINFO.into());
                message.write_string(key);
                message.write_string(&value);
            }),
            Game::Quake | Game::Hexen2 => {
                let text = [b"//svi \"".as_slice(), key, b"\" \"", &value, b"\"\n"].concat();
                self.message_of(|message| {
                    message.write_byte(SVC_STUFFTEXT);
                    message.write_string(&text);
                })
            }
        };
        for id in self.told() {
            self.send(id, Delivery::Reliable, &message)?;
        }
        Ok(())
    }
}

/// A colour as a player is drawn in it.
fn shown_color(color: i32) -> i32 {
    (color & COLOR_MASK).min(LAST_COLOR)
}
