// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_main.c, SV_ExtractFromUserinfo, SV_DeDupeName
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_UpdateToReliableMessages
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_ccmds.c, SV_GetClientForString
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SVNQ_NQInfo_f, SVNQ_NQColour_f
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, InfoBuf_IsLarge, deleetstring
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PRH2_SetPlayerClass

//! What FTE's server itself reads of a client's info string: its name, its colours, its team and
//! its class (FTEBI-34.6); and how the string follows what the program changes of the player
//! (FTENET-6.2).

use qc_builtins::engine_state::StaticBuffer;
use qc_builtins::info::{InfoChange, InfoTable};
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};

use super::info::Tell;
use super::{ClientId, ClientSlot, ConnectParms, Lifecycle, Role, SlotKind, UNCONNECTED};
use crate::messages::PRINT_HIGH;
use crate::server::ServerCall;
use crate::user_commands::{COLOR_MASK, COLOR_ROW, MAX_COLOR, atoi};

/// A key or a value of this length is one that QuakeWorld's own messages do not carry.
const LARGE: usize = 64;
/// The most bytes that a name keeps, and the ones that `client->name` holds.
const LONGEST_NAME: usize = 40;
const CLIENT_NAME: usize = 31;
/// How much of a long name stays when a number goes before it.
const NUMBERED_NAME: usize = CLIENT_NAME - 3;
/// How many digits a number in front of a name that was taken may have.
const NAME_DIGITS: usize = 3;
/// A client may take this many names in so many seconds.
const NAME_SPAM_COUNT: u32 = 4;
const NAME_SPAM_SECONDS: f64 = 5.0;
const UNNAMED: &[u8] = b"unnamed";
/// Hexen II's classes.
const CLASSES: core::ops::RangeInclusive<i32> = 1..=5;
/// The bottom colours whose teams FTE calls by their colour.
const RED: i32 = 4;
const BLUE: i32 = 14;
/// The colours of a player that are numbers of Quake's, and the bits of one that is not.
const QUAKE_COLORS: i32 = 16;
const RGB: i32 = 0x00ff_ffff;

/// When a client last took a name, and how often (`lastnametime` and `lastnamecount`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct NameChanges {
    since: Option<f64>,
    count: u32,
}

impl NameChanges {
    /// Counts one at `now`, and says whether it is one too many.
    fn is_spam(&mut self, now: f64) -> bool {
        match self.since {
            Some(since) if now - since <= NAME_SPAM_SECONDS => {
                let count = self.count;
                self.count = count.saturating_add(1);
                count > NAME_SPAM_COUNT
            }
            Some(_) | None => {
                *self = Self {
                    since: Some(now),
                    count: 0,
                };
                false
            }
        }
    }
}

/// `InfoBuf_IsLarge`: whether QuakeWorld's own messages cannot carry it.
pub(crate) fn is_large(part: &[u8]) -> bool {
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

/// A colour as a player is drawn in it.
fn shown_color(color: i32) -> i32 {
    (color & COLOR_MASK).min(MAX_COLOR)
}

/// A colour that NetQuake's command `color` names: a number of Quake's, or after `0x` one of red,
/// green and blue.
fn named_color(word: &[u8]) -> i32 {
    const HEX: u32 = 16;
    let Some(hex) = word.strip_prefix(b"0x") else {
        return shown_color(atoi(word));
    };
    let digits = hex.iter().take_while(|byte| byte.is_ascii_hexdigit());
    let value = digits.fold(0_u32, |value, byte| {
        let digit = char::from(*byte).to_digit(HEX).unwrap_or(0);
        value.wrapping_mul(HEX).wrapping_add(digit)
    });
    // `0xff000000|strtoul(..)`, which is below every number of Quake's as a whole one.
    (value | !RGB.cast_unsigned()).cast_signed()
}

/// The text of a colour. FTE writes both as the top one is.
fn color_text(color: i32, top: i32) -> Vec<u8> {
    let is_quakes = (0..QUAKE_COLORS).contains(&top);
    match color & RGB {
        _ if is_quakes => color.to_string(),
        0 => "0".to_owned(),
        rgb => format!("{rgb:#x}"),
    }
    .into_bytes()
}

impl ServerCall<'_, '_, '_> {
    /// `SV_ExtractFromUserinfo` (FTEBI-34.6).
    pub(crate) fn read_userinfo(&mut self, id: ClientId, tell: Tell) -> Result<(), RunError> {
        let table = InfoTable::User(id.info_slot());
        self.settle_team(table);
        let wanted = self.info_blob(table, b"name").unwrap_or_default();
        let wanted = if is_large(&wanted) { b"" } else { &*wanted };
        let name = self.free_name(id, wanted);
        let name = self.rename(id, name, tell)?;
        let slot = self.server.clients.get(id);
        // Only the program names its bots, and what it said stays as it is.
        if slot.is_some_and(|slot| slot.kind != SlotKind::Bot) {
            self.set_info(table, b"name", &name);
        }
        match self.game() {
            Game::Hexen2 => self.read_class(id)?,
            Game::Quake | Game::QuakeWorld => {}
        }
        let [top, bottom] = [b"topcolor".as_slice(), b"bottomcolor"]
            .map(|key| shown_color(atoi(&self.info_text(table, key))));
        let colors = top.saturating_mul(COLOR_ROW).saturating_add(bottom);
        let level = self.info_text(table, b"msg");
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Ok(());
        };
        slot.colors = colors;
        match slot.lifecycle_mut() {
            Lifecycle::QuakeWorld(client) if !level.is_empty() => {
                client.message_level = atoi(&level);
            }
            Lifecycle::QuakeWorld(_) | Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => {}
        }
        let colors = Slot::from_f32(int_to_float(colors));
        self.set_progs_field(id.edict(), "clientcolors", colors);
        Ok(())
    }

    /// The team that a client's colour puts it in.
    fn settle_team(&mut self, table: InfoTable) {
        let bottom = atoi(&self.info_text(table, b"bottomcolor")).cast_unsigned();
        let team = match self.game() {
            Game::Quake => format!("t{bottom}").into_bytes(),
            Game::QuakeWorld | Game::Hexen2 => {
                self.info_text(InfoTable::Local, format!("team{bottom}").as_bytes())
            }
        };
        if !team.is_empty() {
            self.set_info(table, b"team", &team);
        }
    }

    /// `PRH2_SetPlayerClass`: the class that the key `cl_playerclass` asks for. A player that has
    /// one only takes what the program has given it.
    fn read_class(&mut self, id: ClientId) -> Result<(), RunError> {
        let table = InfoTable::User(id.info_slot());
        let wanted = atoi(&self.info_text(table, b"cl_playerclass"));
        if !CLASSES.contains(&wanted) {
            return Ok(());
        }
        let slot = self.server.clients.get(id);
        let (held, is_spawned) = match slot.map(|slot| (slot.lifecycle(), slot.is_spawned())) {
            Some((Lifecycle::Hexen2(client), is_spawned)) => (client.playerclass, is_spawned),
            Some((Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_), _)) | None => return Ok(()),
        };
        let own = self.progs_float(id.edict(), "playerclass");
        let class = if held == 0.0 {
            // A game without the picture of a class does not have the class.
            let system = self.server.builtins.engine().host.system();
            let has_class = |class: &i32| {
                let picture = format!("gfx/menu/netp{class}.lmp");
                *class == *CLASSES.start() || system.read(picture.as_bytes()).is_some()
            };
            let class = (*CLASSES.start()..=wanted).rev().find(has_class);
            int_to_float(class.unwrap_or(wanted))
        } else if own == 0.0 {
            held
        } else {
            own
        };
        let text = float_to_int(class).to_string();
        self.set_info(table, b"cl_playerclass", text.as_bytes());
        if class.to_bits() == held.to_bits() {
            return Ok(());
        }
        self.take_class(id, class);
        if is_spawned {
            self.change_class_weapon(id, class)?;
        }
        Ok(())
    }

    /// The part of `SV_ExtractFromUserinfo` that gives a client its new name, and the name that its
    /// info string has then.
    fn rename(&mut self, id: ClientId, name: Vec<u8>, tell: Tell) -> Result<Vec<u8>, RunError> {
        let kept = name.get(..CLIENT_NAME).unwrap_or(&name).to_vec();
        let now = self.server.builtins.engine().fte.realtime;
        let is_paused = self.server.paused;
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Ok(name);
        };
        if slot.name == kept {
            return Ok(name);
        }
        let is_first = slot.name.is_empty();
        let is_spam = !is_first && !is_paused && slot.fte.names.is_spam(now);
        if is_spam && tell == Tell::Everyone {
            return Ok(slot.name.clone());
        }
        let is_told =
            !is_first && slot.is_spawned() && slot.role() == Role::Player && tell == Tell::Everyone;
        let old = core::mem::replace(&mut slot.name, kept.clone());
        if is_told {
            let line = [&*old, b" changed their name to ", &*name, b"\n"].concat();
            self.print_to_all(PRINT_HIGH, &line)?;
        }
        let strings = &mut self.server.builtins.engine_mut().strings;
        let value = strings.set_static(StaticBuffer::ClientName(id.info_slot()), kept);
        self.set_entity_raw(id.edict(), "netname", value);
        Ok(name)
    }

    /// `SV_DeDupeName`: a name that no other client has.
    fn free_name(&self, id: ClientId, wanted: &[u8]) -> Vec<u8> {
        let slot = self.server.clients.get(id);
        let is_bot = slot.is_some_and(|slot| slot.kind == SlotKind::Bot);
        if is_bot && wanted.is_empty() {
            return Vec::new();
        }
        let mut name = self.server.builtins.engine().fitting_name(wanted);
        name.truncate(LONGEST_NAME);
        if is_bot {
            return name;
        }
        let plain = plain_name(&name);
        if plain.is_empty() || holds(&plain, b"console") {
            name = UNNAMED.to_vec();
        }
        let is_taken = |name: &[u8]| {
            let mut slots = self.server.clients.iter();
            slots.any(|(other, slot)| {
                other != id && slot.is_in_use() && slot.name.eq_ignore_ascii_case(name)
            })
        };
        for number in 1_u32.. {
            if !is_taken(&name) {
                break;
            }
            if name.len() > CLIENT_NAME {
                name.truncate(NUMBERED_NAME);
            }
            let rest = unnumbered(&name);
            let rest = rest.get(..LONGEST_NAME).unwrap_or(rest);
            name = [format!("({number})").as_bytes(), rest].concat();
        }
        name
    }

    /// `SV_GetClientForString`: the clients that a name, a number or `*` names, in order.
    pub(super) fn clients_named(&self, name: &[u8]) -> Vec<ClientId> {
        let slots = self.server.clients.iter();
        let there = slots.filter(|(_, slot)| slot.is_in_use());
        if name == b"*" {
            return there.map(|(id, _)| id).collect();
        }
        if name.iter().all(u8::is_ascii_digit) {
            let number = atoi(name);
            let mut numbered = there.filter(|(_, slot)| slot.userid() == number);
            return numbered.next().map(|(id, _)| id).into_iter().collect();
        }
        let wanted = plain_name(name);
        there
            .filter(|(_, slot)| holds(&plain_name(&slot.name), &wanted))
            .map(|(id, _)| id)
            .collect()
    }

    /// `++nextuserid`.
    pub(super) fn next_userid(&mut self) -> i32 {
        let count = &mut self.server.quakeworld.userid;
        *count = count.wrapping_add(1);
        *count
    }

    /// The info string of client `id`, which connects to a game of NetQuake's or Hexen II's with
    /// `parms`. One that comes from the last level keeps what it said of itself.
    pub(super) fn connect_fte_client(
        &mut self,
        id: ClientId,
        parms: &ConnectParms,
    ) -> Result<(), RunError> {
        let kept = match parms {
            ConnectParms::Carried(carried) => carried.userid,
            ConnectParms::New | ConnectParms::Saved => None,
        };
        let userid = kept.unwrap_or_else(|| self.next_userid());
        if kept.is_none() {
            let info = self.server.builtins.engine_mut().cvars.info_mut();
            info.clear_user(id.info_slot());
            self.set_info(InfoTable::User(id.info_slot()), b"name", UNCONNECTED);
        }
        if let Some(slot) = self.server.clients.get_mut(id) {
            slot.fte.userid = userid;
            slot.name.clear();
        }
        self.read_userinfo(id, Tell::NoOne)
    }

    /// The command `name` of a client of NetQuake's, which sets a key as QuakeWorld's `setinfo`
    /// does.
    pub(crate) fn take_name(&mut self, id: ClientId, name: &[u8]) -> Result<(), RunError> {
        // `SV_SetInfo_f` takes no value with one.
        if name.contains(&b'\\') {
            return Ok(());
        }
        match self.set_info(InfoTable::User(id.info_slot()), b"name", name) {
            InfoChange::Changed => self.read_userinfo(id, Tell::Everyone),
            InfoChange::Same => Ok(()),
        }
    }

    /// The command `color` of a client of NetQuake's, whose second word may be left out.
    pub(crate) fn take_colors(
        &mut self,
        id: ClientId,
        top: &[u8],
        bottom: Option<&[u8]>,
    ) -> Result<(), RunError> {
        let table = InfoTable::User(id.info_slot());
        let top = named_color(top);
        let bottom = bottom.map_or(top, named_color);
        let team = bottom.wrapping_add(1);
        match self.game() {
            Game::QuakeWorld => {}
            Game::Quake | Game::Hexen2 => self.set_float(id.edict(), "team", int_to_float(team)),
        }
        self.set_info(table, b"topcolor", &color_text(top, top));
        self.set_info(table, b"bottomcolor", &color_text(bottom, top));
        let team = match bottom {
            RED => "red".to_owned(),
            BLUE => "blue".to_owned(),
            _ => format!("t{team}"),
        };
        self.set_info(table, b"team", team.as_bytes());
        self.read_userinfo(id, Tell::Everyone)
    }

    /// The part of `SV_UpdateToReliableMessages` in which the info strings follow what the program
    /// has changed of its players (FTENET-6.2).
    pub(crate) fn follow_players(&mut self) -> Result<(), RunError> {
        if !self.is_ftes() {
            return Ok(());
        }
        for id in self.server.clients.max().ids() {
            let slot = self.server.clients.get(id);
            if !slot.is_some_and(ClientSlot::is_spawned) {
                continue;
            }
            self.follow_colors(id)?;
            self.tell_program_ping(id);
            self.follow_camera(id)?;
            self.follow_name(id)?;
        }
        Ok(())
    }

    /// `clientcolors`, the colours that the program gives client `id`.
    fn follow_colors(&mut self, id: ClientId) -> Result<(), RunError> {
        let n = id.edict();
        let Some(wanted) = self.progs_field(n, "clientcolors") else {
            return Ok(());
        };
        let wanted = float_to_int(wanted.as_f32());
        let slot = self.server.clients.get(id);
        if slot.is_some_and(|slot| slot.colors == wanted) {
            return Ok(());
        }
        let table = InfoTable::User(id.info_slot());
        // C's division, which goes toward 0.
        let top = wanted.checked_div(COLOR_ROW).unwrap_or(0);
        let bottom = wanted & COLOR_MASK;
        self.set_info(table, b"topcolor", top.to_string().as_bytes());
        self.set_info(table, b"bottomcolor", bottom.to_string().as_bytes());
        self.read_userinfo(id, Tell::Everyone)
    }

    /// The fields `ping` and `ping_packetloss`, which the server keeps for a program that has them.
    fn tell_program_ping(&mut self, id: ClientId) {
        let slot = self.server.clients.get(id);
        let is_bot = slot.is_some_and(|slot| slot.kind == SlotKind::Bot);
        let ping = if is_bot { 0 } else { self.ping_of(id) };
        let lost = match slot.map(ClientSlot::lifecycle) {
            Some(Lifecycle::QuakeWorld(client)) => client.lossage,
            Some(Lifecycle::Quake(_) | Lifecycle::Hexen2(_)) | None => 0,
        };
        for (name, value) in [("ping", ping), ("ping_packetloss", i32::from(lost))] {
            self.set_progs_field(id.edict(), name, Slot::from_f32(int_to_float(value)));
        }
    }

    /// `netname`, which the program may have changed.
    fn follow_name(&mut self, id: ClientId) -> Result<(), RunError> {
        let n = id.edict();
        let name = self.string_text(self.entity_raw(n, "netname"));
        let slot = self.server.clients.get(id);
        let old = slot.map_or_default(|slot| slot.name.clone());
        if name == old {
            return Ok(());
        }
        let line = [
            b"Client ".as_slice(),
            &old,
            b" programatically renamed to ",
            &name,
            b"\n",
        ];
        self.con_dprintf(&line.concat())?;
        self.set_info(InfoTable::User(id.info_slot()), b"name", &name);
        self.read_userinfo(id, Tell::Everyone)?;
        // The program reads the name that the server took.
        let slot = self.server.clients.get(id);
        let name = slot.map_or_default(|slot| slot.name.clone());
        let strings = &mut self.server.builtins.engine_mut().strings;
        let value = strings.set_static(StaticBuffer::ClientName(id.info_slot()), name);
        self.set_entity_raw(n, "netname", value);
        Ok(())
    }
}
