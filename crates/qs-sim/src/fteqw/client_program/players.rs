// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PF_cs_getstat_int, PF_cs_getstat_float, PF_cs_getstat_string, PF_cs_getplayerstat, PF_cs_getplayerkey_internal, PF_cs_getplayerkeystring, PF_cs_getplayerkeyfloat, PF_cs_getplayerkeyblob, PF_cs_infokey
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_clcmd.c, PF_cl_serverkey_internal, PF_cl_serverkey, PF_cl_serverkeyfloat, PF_cl_serverkeyblob
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/sbar.c, Sbar_ColorForMap

//! What a client's program asks about the players and the server (CSM-7).

use qc_builtins::fte::{Function, general};
use qc_builtins::info::InfoTable;
use qc_builtins::userinfo::ClientSlot as InfoSlot;
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_types::{PROGS_VECTOR_SLOTS, Slot};
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, float_to_int, float_to_uint, int_to_float};
use qs_bytes::stdio::format_f;

use super::frame::{ClothesColor, Connection, MAX_STATS, Pause, Stats};
use super::side::Flavour;
use crate::fteqw::map::MapCall;
use crate::protocol::ProtocolVersion;
use crate::server::ServerCall;
use crate::spawn::c_atof;

/// The first stat that a DarkPlaces program has as a float wherever it asks for it.
const DARKPLACES_STATS: usize = 128;
/// The rows of the palette, their colours, and the one of each that stands for it.
const ROW: usize = 16;
const LAST_ROW: usize = 13;
const MIDDLE: usize = 8;
/// The bytes of a colour of the palette.
const RGB: usize = 3;
/// What a colour of 255 is divided by.
const FULL: f64 = 255.0;

/// `etype_t`: what a program asks for a stat as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatKind {
    Nothing,
    Text,
    Float,
    Vector,
    Entity,
    Whole,
    Wide,
    Double,
}

impl StatKind {
    const fn from_number(number: u32) -> Self {
        match number {
            1 => Self::Text,
            2 => Self::Float,
            3 => Self::Vector,
            4 => Self::Entity,
            5..=9 => Self::Whole,
            10 | 11 => Self::Wide,
            12 => Self::Double,
            _ => Self::Nothing,
        }
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` about the players and the server; `None` when it is another's.
    pub(in crate::fteqw) fn players(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::CsGetstatInt => self.getstati(),
            Function::CsGetstatFloat => self.getstatf(),
            Function::CsGetstatString => self.getstats(),
            Function::CsGetplayerstat => self.getplayerstat(),
            Function::CsGetplayerkeystring => self.getplayerkeyvalue(),
            Function::CsGetplayerkeyfloat => self.getplayerkeyfloat(),
            Function::CsGetplayerkeyblob => self.getplayerkeyblob(),
            Function::CsInfokey => self.client_infokey(),
            Function::ClServerkey => self.serverkey(),
            Function::ClServerkeyfloat => self.serverkeyfloat(),
            Function::ClServerkeyblob => self.serverkeyblob(),
            _ => return None,
        })
    }

    /// The stat that parameter 0 names, or a warning from the function that FTE calls `asker`.
    fn stat(&mut self, asker: &str) -> Result<Option<usize>, RunError> {
        let number = self.int_of(0)?;
        let stat = usize::try_from(number)
            .ok()
            .filter(|stat| *stat < MAX_STATS);
        if stat.is_none() {
            self.call()
                .warn(&format!("{asker}: invalid stat index ({number})\n"));
        }
        Ok(stat)
    }

    fn stats(&mut self) -> Stats {
        let mut world = self.world();
        world
            .side()
            .player()
            .map_or_default(|seat| seat.stats.clone())
    }

    /// Whether a program for DarkPlaces asks a client whose server speaks another protocol.
    fn is_strange_darkplaces(&mut self) -> bool {
        let mut world = self.world();
        match (world.side().flavour, world.game()) {
            (Flavour::DarkPlaces, Game::QuakeWorld) => true,
            (Flavour::DarkPlaces, Game::Quake | Game::Hexen2) | (Flavour::Fte, _) => false,
        }
    }

    fn getstati(&mut self) -> Result<(), RunError> {
        let Some(stat) = self.stat("PF_cs_getstat_int")? else {
            return self.give_int(0);
        };
        let stats = self.stats();
        if stat >= DARKPLACES_STATS && self.is_strange_darkplaces() {
            self.world().deprecate("hacked stat type");
            return self.give(stats.number(stat));
        }
        self.give_int(stats.whole(stat))
    }

    fn getstatf(&mut self) -> Result<(), RunError> {
        let Some(stat) = self.stat("PF_cs_getstat_float")? else {
            return self.give(0.0);
        };
        let stats = self.stats();
        if self.call().argc() > 1 {
            let first = self.int_of(1)?.cast_unsigned();
            let count = match self.optional(2)? {
                Some(count) => float_to_int(count).cast_unsigned(),
                None => 1,
            };
            let mask = 1_u32
                .wrapping_shl(count)
                .wrapping_sub(1)
                .wrapping_shl(first);
            let bits = stats.whole(stat).cast_unsigned() & mask;
            return self.give(double_to_float(bits.wrapping_shr(first).into()));
        }
        let value = stats.number(stat);
        if !self.is_strange_darkplaces() {
            return self.give(value);
        }
        let whole = int_to_float(float_to_int(value));
        if whole.to_bits() != value.to_bits() {
            self.world().deprecate("getstat_float stat truncation");
        }
        self.give(whole)
    }

    fn getstats(&mut self) -> Result<(), RunError> {
        let Some(stat) = self.stat("PF_cs_getstats")? else {
            return self.give_int(0);
        };
        let text = self.stats().text(stat).to_vec();
        self.give_text(text)
    }

    /// `PF_cs_getplayerstat` (CSM-7.3).
    fn getplayerstat(&mut self) -> Result<(), RunError> {
        let place = float_to_uint(self.number_of(0)?);
        let stat = float_to_uint(self.number_of(1)?);
        let kind = float_to_uint(self.number_of(2)?);
        let stat = usize::try_from(stat).unwrap_or(MAX_STATS);
        let mut world = self.world();
        let side = world.side();
        let player = usize::try_from(place)
            .ok()
            .and_then(|place| side.frame.players.get(place))
            .filter(|_| stat < MAX_STATS);
        let Some(player) = player else {
            return self.give_slots([Slot::ZERO; PROGS_VECTOR_SLOTS]);
        };
        let whole = |more| Slot::from_i32(player.stats.whole(stat.saturating_add(more)));
        let number = |more| Slot::from_f32(player.stats.number(stat.saturating_add(more)));
        let slots = match StatKind::from_number(kind) {
            // The second half is what an answer of one slot leaves as it was.
            StatKind::Nothing | StatKind::Text => [Slot::ZERO; PROGS_VECTOR_SLOTS],
            StatKind::Float => [number(0), Slot::ZERO, Slot::ZERO],
            StatKind::Vector => [number(0), number(1), number(2)],
            StatKind::Whole => [whole(0), Slot::ZERO, Slot::ZERO],
            StatKind::Wide => [whole(0), whole(1), Slot::ZERO],
            StatKind::Double => {
                let value = f64::from(player.stats.number(stat)).to_le_bytes();
                let [a, b, c, d, e, f, g, h] = value;
                let half = |bytes| Slot::from_bits(u32::from_le_bytes(bytes));
                [half([a, b, c, d]), half([e, f, g, h]), Slot::ZERO]
            }
            StatKind::Entity => {
                let number = usize::try_from(player.stats.whole(stat)).unwrap_or(0);
                let sent = EdictNumber::new(number);
                let entity = side.entities.get(&sent).copied();
                let entity = entity.or_else(|| side.followed.shown(sent));
                return self.give_entity(entity.map_or(0, EdictNumber::index));
            }
        };
        self.give_slots(slots)
    }

    fn give_slots(&mut self, slots: [Slot; PROGS_VECTOR_SLOTS]) -> Result<(), RunError> {
        self.read(|call| call.call().return_slots(slots))
    }

    /// The place in the list of players that parameter 0 gives: one below 0 counts them by their
    /// frags (CSM-6.3).
    fn asked_player(&mut self) -> Result<Option<usize>, RunError> {
        let number = self.int_of(0)?;
        if let Ok(place) = usize::try_from(number) {
            return Ok(Some(place));
        }
        let mut world = self.world();
        let by_frags = world.side().frame.by_frags();
        let place = usize::try_from(!number).unwrap_or(usize::MAX);
        Ok(by_frags.get(place).copied())
    }

    fn player_key(&mut self) -> Result<Vec<u8>, RunError> {
        let place = self.asked_player()?;
        let key = self.text(1)?;
        let mut world = self.world();
        Ok(place.map_or_default(|place| world.key_of_player(place, &key)))
    }

    /// An answer that is no text at all when it is empty.
    pub(super) fn give_key(&mut self, value: Vec<u8>) -> Result<(), RunError> {
        if value.is_empty() {
            self.give_int(0)
        } else {
            self.give_text(value)
        }
    }

    /// The number that a key's text says, or parameter `otherwise` when the text is empty.
    fn give_key_number(&mut self, value: &[u8], otherwise: u16) -> Result<(), RunError> {
        let number = if value.is_empty() {
            self.optional(otherwise)?.unwrap_or(0.0)
        } else {
            c_atof(value)
        };
        self.give(number)
    }

    fn getplayerkeyvalue(&mut self) -> Result<(), RunError> {
        let value = self.player_key()?;
        self.give_key(value)
    }

    fn getplayerkeyfloat(&mut self) -> Result<(), RunError> {
        let value = self.player_key()?;
        self.give_key_number(&value, 2)
    }

    fn getplayerkeyblob(&mut self) -> Result<(), RunError> {
        const SIZE: u16 = 3;
        let place = self.asked_player()?;
        let key = self.text(1)?;
        let (pointer, size) = (self.whole(2)?, self.whole(SIZE)?);
        let mut world = self.world();
        let is_there = place.filter(|place| *place < world.side().frame.players.len());
        let value = is_there
            .and_then(|place| world.blob(InfoTable::User(InfoSlot::new(place)), &key))
            .unwrap_or_default();
        self.give_blob(
            &value,
            pointer,
            size,
            "PF_cs_getplayerkeyblob: invalid pointer\n",
        )
    }

    fn client_infokey(&mut self) -> Result<(), RunError> {
        let entity = self.entity(0)?;
        let key = self.text(1)?;
        let mut world = self.world();
        let value = if entity == 0 {
            world.key_of_server(&key)
        } else {
            let number = float_to_int(world.extra(entity, "entnum") - 1.0);
            match usize::try_from(number) {
                Err(_) => {
                    world.deprecate("infokey: entity does not correlate to an ssqc entity\n");
                    Vec::new()
                }
                Ok(place) if place >= world.side().frame.players.len() => {
                    world
                        .deprecate("infokey: entity does not correlate to an ssqc player entity\n");
                    Vec::new()
                }
                Ok(place) => world.key_of_player(place, &key),
            }
        };
        self.give_key(value)
    }

    fn serverkey(&mut self) -> Result<(), RunError> {
        let key = self.text_from(0)?;
        let value = self.world().key_of_server(&key);
        self.give_key(value)
    }

    fn serverkeyfloat(&mut self) -> Result<(), RunError> {
        let key = self.text(0)?;
        let value = self.world().key_of_server(&key);
        self.give_key_number(&value, 1)
    }

    fn serverkeyblob(&mut self) -> Result<(), RunError> {
        let key = self.text(0)?;
        let (pointer, size) = (self.whole(1)?, self.whole(2)?);
        let value = self.world().blob(InfoTable::Server, &key);
        self.give_blob(
            &value.unwrap_or_default(),
            pointer,
            size,
            "PF_cs_serverkeyblob: invalid pointer\n",
        )
    }
}

impl ServerCall<'_, '_, '_> {
    /// `PF_cs_getplayerkey_internal` (CSM-7.4).
    pub(super) fn key_of_player(&mut self, place: usize, key: &[u8]) -> Vec<u8> {
        let side = self.side();
        let Some(player) = side.frame.players.get(place) else {
            return Vec::new();
        };
        if key == b"viewentity" {
            return place.saturating_add(1).to_string().into_bytes();
        }
        if player.name.is_empty() {
            return Vec::new();
        }
        match key {
            b"ping" => player.ping.to_string().into_bytes(),
            b"frags" => player.frags.to_string().into_bytes(),
            b"userid" => player.userid.to_string().into_bytes(),
            b"pl" => player.lost.to_string().into_bytes(),
            b"activetime" => format_f(side.frame.now - player.entered_at).into_bytes(),
            b"topcolor_rgb" => side.rgb(player.shirt),
            b"bottomcolor_rgb" => side.rgb(player.trousers),
            // No player's words are ever hidden from this client's.
            b"ignored" => b"0".to_vec(),
            b"colors" if side.flavour == Flavour::DarkPlaces => {
                let trousers = player.trousers.number().wrapping_mul(ClothesColor::ROWS);
                let both = player.shirt.number().wrapping_add(trousers);
                both.cast_signed().to_string().into_bytes()
            }
            _ => self.info_text(InfoTable::User(InfoSlot::new(place)), key),
        }
    }

    /// `PF_cl_serverkey_internal` (CSM-7.5).
    pub(super) fn key_of_server(&mut self, key: &[u8]) -> Vec<u8> {
        let game = self.game();
        let frame = &self.side().frame;
        match key {
            b"ip" => frame.address.clone(),
            b"servername" => frame.server_name.clone(),
            b"constate" => match frame.connection {
                Connection::None => b"disconnected".as_slice(),
                Connection::Connecting => b"connecting",
                Connection::Active => b"active",
            }
            .to_vec(),
            // Nothing is ever loaded in parts, and nothing is downloaded.
            b"loadstate" => b"0 0 0 \"\"".to_vec(),
            b"transferring" | b"dlstate" => Vec::new(),
            b"maxplayers" => frame.players.len().to_string().into_bytes(),
            b"pausestate" => match frame.pause {
                Pause::Running => b"0".to_vec(),
                Pause::Paused => b"1".to_vec(),
            },
            b"protocol" => match (game, frame.protocol.version()) {
                (Game::QuakeWorld, _) => b"QuakeWorld FTE".as_slice(),
                (Game::Quake | Game::Hexen2, ProtocolVersion::FitzQuake | ProtocolVersion::Rmq) => {
                    b"Fitz666"
                }
                (Game::Quake | Game::Hexen2, _) => b"NetQuake",
            }
            .to_vec(),
            b"challenge" => frame.challenge.to_string().into_bytes(),
            _ => {
                let value = self.info_text(InfoTable::Server, key);
                if value.is_empty() {
                    self.info_text(InfoTable::Local, key)
                } else {
                    value
                }
            }
        }
    }
}

impl super::side::ClientSide {
    /// A colour of clothes as a vector's text, from the game's palette.
    fn rgb(&self, color: ClothesColor) -> Vec<u8> {
        let [red, green, blue] = match color {
            ClothesColor::Mixed(rgb) => rgb,
            ClothesColor::Row(row) => {
                let first = usize::from(row).min(LAST_ROW).saturating_mul(ROW);
                let at = first.saturating_add(MIDDLE).saturating_mul(RGB);
                [0, 1, 2].map(|part| {
                    let byte = self.palette.get(at.saturating_add(part));
                    byte.copied().unwrap_or(0)
                })
            }
        }
        .map(|part| general(f64::from(part) / FULL));
        format!("'{red} {green} {blue}'").into_bytes()
    }
}
