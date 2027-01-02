// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_SetInfo_f, SV_ShowServerinfo_f, SV_Rate_f, SV_SayOne_f, SV_PlayerExFlags_f, SV_Pings_f, SV_Vote_f, Cmd_Join_f, Cmd_Observe_f, Cmd_Notarget_f, Cmd_God_f, Cmd_Give_f, Cmd_Noclip_f, Cmd_Fly_f, Cmd_SetPos_f, SVNQ_NQInfo_f, SVNQ_DPModel_f, SVNQ_DPSkin_f, SVNQ_Status_f, SVNQ_Ping_f
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_ccmds.c, SV_MayCheat

//! The commands of a client that FTEQW's server does and id's does not, or does otherwise
//! (FTEBI-38.10 to FTEBI-38.12).

use qc_builtins::engine_state::BUILTIN_FL_NOTARGET;
use qc_builtins::info::{InfoChange, InfoTable};
use qc_progs::Game;
use qc_vm::RunError;
use qc_vm::convert::int_to_float;
use qs_units::Vec3;

use super::entering::PLAYER_LOOKS;
use super::{ClientId, ClientSlot, Lifecycle, Role, Tell};
use crate::messages::{Delivery, PRINT_HIGH};
use crate::physics::MoveType;
use crate::protocol::SVC_STUFFTEXT;
use crate::server::{ServerCall, size_of_pairs};
use crate::spawn::c_atof;
use crate::user_commands::{FL_GODMODE, Switched, Words, atoi};
use crate::world::quakeworld::admin::Columns;

/// `SOLID_NOT`, `SOLID_TRIGGER` and `SOLID_SLIDEBOX`.
const SOLID_NOT: f32 = 0.0;
const SOLID_TRIGGER: f32 = 1.0;
const SOLID_SLIDEBOX: f32 = 3.0;
/// `FIXANGLE_FIXED`: the client looks exactly where the server says.
const LOOK_EXACTLY: f32 = 3.0;
/// The words of `setpos` with a place, and with a place and angles.
const PLACE_WORDS: usize = 4;
const VIEW_WORDS: usize = 7;
/// How many keys, and how many bytes, the info string of a client may have.
const MOST_KEYS: usize = 128;
const MOST_BYTES: usize = 8192;
/// The least width of a key in the list of a client's own keys.
const KEY_WIDTH: usize = 20;
/// A value longer than this is not printed.
const LONGEST_PRINTED: usize = 64;
/// `PRINT_MEDIUM` and `PRINT_CHAT`.
const PRINT_MEDIUM: i32 = 1;
const PRINT_CHAT: i32 = 3;
/// `sayone`'s least words, and `char text[1024]` without its end.
const SAYONE_WORDS: usize = 3;
const SAYONE_TEXT: usize = 1023;
/// The bits that `playerexflags` reads.
const EXFLAGS: i32 = 3;

const NO_CHEATS: &[u8] = b"Cheats are not allowed on this server\n";

/// A way to move that a cheat gives.
#[derive(Clone, Copy, Debug)]
struct Way {
    kind: MoveType,
    /// `solid` while the player moves so; `None` leaves it.
    solid: Option<f32>,
    /// What the player is told as it starts, and as it walks again.
    says: [&'static str; 2],
}

const NOCLIP: Way = Way {
    kind: MoveType::Noclip,
    solid: Some(SOLID_TRIGGER),
    says: ["noclip ON\n", "noclip OFF\n"],
};
const FLY: Way = Way {
    kind: MoveType::Fly,
    solid: None,
    says: ["flymode ON\n", "flymode OFF\n"],
};
const SIX_DEGREES: Way = Way {
    kind: MoveType::SixDegrees,
    solid: None,
    says: ["6dof mode ON\n", "6dof mode OFF\n"],
};
const WALL_WALK: Way = Way {
    kind: MoveType::WallWalk,
    solid: Some(SOLID_TRIGGER),
    says: [
        "Spider-Pig, Spider-Pig, does whatever a Spider-Pig does...\n",
        "Spider-Pig, Spider-Pig!\n",
    ],
};

impl ServerCall<'_, '_, '_> {
    /// Does the command `text` of client `id` when FTEQW's server does it in its own way; `false`
    /// when it is one that id's server does too.
    pub(crate) fn does_client_command(
        &mut self,
        id: ClientId,
        text: &[u8],
    ) -> Result<bool, RunError> {
        if !self.is_ftes() {
            return Ok(false);
        }
        let words = Words::of_fteqw(self.server.builtins.engine(), text);
        let Some(name) = words.argv.first() else {
            return Ok(false);
        };
        match name.as_slice() {
            b"setinfo" => self.setinfo(id, &words)?,
            b"serverinfo" => {
                let before = self.server.console_out.len();
                self.print_info(InfoTable::Server)?;
                self.tell_printed(id, before)?;
            }
            b"rate" => self.rate(id, &words)?,
            b"name" => {
                let name = words.argv.get(1).map_or_default(Vec::as_slice);
                self.change_key(id, b"name", name)?;
            }
            b"status" => {
                let before = self.server.console_out.len();
                for line in self.status_lines(Columns::Narrow) {
                    self.server.console_out.extend_from_slice(&line);
                }
                self.tell_printed(id, before)?;
            }
            b"vote" if !self.is_on("votelevel") => {
                self.print_to(id, PRINT_HIGH, b"Voting is dissallowed on this server\n")?;
            }
            b"god" | b"notarget" | b"noclip" | b"fly" | b"give" | b"setpos" => {
                self.cheat(id, name, &words)?;
            }
            _ => {
                return match self.game() {
                    Game::QuakeWorld => self.does_quakeworlds(id, name, &words),
                    Game::Quake | Game::Hexen2 => self.does_netquakes(id, name, &words),
                };
            }
        }
        Ok(true)
    }

    /// The commands that FTEQW's server has for QuakeWorld's clients alone.
    fn does_quakeworlds(
        &mut self,
        id: ClientId,
        name: &[u8],
        words: &Words,
    ) -> Result<bool, RunError> {
        match name {
            b"6dof" | b"spiderpig" => self.cheat(id, name, words)?,
            b"sayone" => self.say_one(id, words)?,
            b"join" | b"observe" => {
                let text = b"Your game client doesn't support this command\n";
                self.print_when_spawned(id, text)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The commands that it has for NetQuake's.
    fn does_netquakes(
        &mut self,
        id: ClientId,
        name: &[u8],
        words: &Words,
    ) -> Result<bool, RunError> {
        let first = words.argv.get(1).map_or_default(Vec::as_slice);
        match name {
            b"tell" => self.say_one(id, words)?,
            b"join" => self.print_when_spawned(id, b"You are not currently spectating.\n")?,
            b"playermodel" => self.change_key(id, b"model", first)?,
            b"playerskin" => self.change_key(id, b"skin", first)?,
            b"playerexflags" => {
                let switches: &[u8] = match atoi(first) & EXFLAGS {
                    1 => b"0",
                    2 => b"1",
                    _ => b"",
                };
                self.set_info(InfoTable::User(id.info_slot()), b"w_switch", switches);
            }
            b"ping" => self.tell_pings(id)?,
            b"pings" => self.report_pings(id)?,
            // FTEQW's list has these two, and no function for them.
            b"kick" | b"ban" => {}
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// `SV_MayCheat`: in a game for one, or on a level that started with `sv_cheats` set.
    fn may_cheat(&self) -> bool {
        self.info_text(InfoTable::Server, b"*cheats") == b"ON"
            || self.server.clients.max().get() == 1
    }

    /// The cheat `name` of client `id`, when it may cheat.
    fn cheat(&mut self, id: ClientId, name: &[u8], words: &Words) -> Result<(), RunError> {
        if !self.may_cheat() {
            return self.print_to(id, PRINT_HIGH, NO_CHEATS);
        }
        let n = id.edict();
        let text = match name {
            b"god" => self.toggle_flag(n, FL_GODMODE).line("godmode"),
            b"notarget" => self.toggle_flag(n, BUILTIN_FL_NOTARGET).line("notarget"),
            b"noclip" => self.move_as(n, NOCLIP),
            b"fly" => self.move_as(n, FLY),
            b"6dof" => self.move_as(n, SIX_DEGREES),
            b"spiderpig" => self.move_as(n, WALL_WALK),
            b"give" => return self.give_cheat(id, words),
            _ => return self.setpos(id, words),
        };
        self.print_to(id, PRINT_HIGH, &text)
    }

    /// Lets player `n` move in the way `way`, or walk again when it does already.
    fn move_as(&mut self, n: usize, way: Way) -> Vec<u8> {
        let [starts, ends] = way.says;
        let (solid, text) = match self.toggle_movetype(n, way.kind) {
            Switched::On => (way.solid, starts),
            Switched::Off if self.float(n, "health") > 0.0 => (Some(SOLID_SLIDEBOX), ends),
            Switched::Off => (Some(SOLID_NOT), ends),
        };
        if let Some(solid) = solid {
            self.set_float(n, "solid", solid);
        }
        text.as_bytes().to_vec()
    }

    /// `Cmd_Give_f`.
    fn give_cheat(&mut self, id: ClientId, words: &Words) -> Result<(), RunError> {
        let is_known = match words.argv.get(1).map(Vec::as_slice) {
            Some([b'2'..=b'9']) => true,
            Some([b's' | b'n' | b'r' | b'h' | b'c']) => words.argv.len() > 2,
            _ => false,
        };
        if is_known {
            self.give(id.edict(), &words.argv, 1);
            return Ok(());
        }
        self.print_to(id, PRINT_HIGH, b"give: unknown item\n")
    }

    /// `Cmd_SetPos_f`.
    fn setpos(&mut self, id: ClientId, words: &Words) -> Result<(), RunError> {
        let n = id.edict();
        if ![PLACE_WORDS, VIEW_WORDS].contains(&words.argv.len()) {
            let [x, y, z] = self.vector(n, "origin").get();
            let [pitch, yaw, roll] = self.angles(n, "v_angle");
            let line = format!("setpos {x:.6} {y:.6} {z:.6} {pitch:.6} {yaw:.6} {roll:.6}\n");
            return self.print_to(id, PRINT_HIGH, line.as_bytes());
        }
        if self.movetype(n) != MoveType::Noclip {
            self.set_float(n, "movetype", MoveType::Noclip.to_float());
            self.print_to(id, PRINT_HIGH, b"noclip on\n")?;
        }
        self.set_vector(n, "velocity", Vec3::ZERO);
        let numbers = |first: usize| {
            [0, 1, 2].map(|part: usize| {
                let word = words.argv.get(first.saturating_add(part));
                word.map_or(0.0, |word| c_atof(word))
            })
        };
        self.set_vector(n, "origin", Vec3::from(numbers(1)));
        self.link(n)?;
        if words.argv.len() == VIEW_WORDS {
            self.set_angles(n, "angles", numbers(PLACE_WORDS));
            self.set_float(n, "fixangle", LOOK_EXACTLY);
        }
        Ok(())
    }

    /// `SV_Rate_f`. No connection of ours has a limit.
    fn rate(&mut self, id: ClientId, words: &Words) -> Result<(), RunError> {
        let [_, rate] = words.argv.as_slice() else {
            return self.print_to(id, PRINT_HIGH, b"Effective rate is unlimited\n");
        };
        self.set_info(InfoTable::User(id.info_slot()), b"rate", rate);
        self.read_userinfo(id, Tell::Everyone)?;
        let line = format!("rate is changed to {}\n", atoi(rate));
        self.print_to(id, PRINT_HIGH, line.as_bytes())
    }

    /// `SV_SayOne_f`.
    fn say_one(&mut self, id: ClientId, words: &Words) -> Result<(), RunError> {
        if words.argv.len() < SAYONE_WORDS {
            return Ok(());
        }
        let to = words.argv.get(1).map_or_default(Vec::as_slice);
        let named = self.clients_named(to);
        if named.is_empty() {
            return self.print_to(id, PRINT_CHAT, b"client does not exist\n");
        }
        let slot = self.server.clients.get(id);
        let role = slot.map_or(Role::Player, ClientSlot::role);
        let name = slot.map_or_default(|slot| slot.name.clone());
        let mark: &[u8] = match role {
            Role::Player => b"{",
            Role::Spectator => b"[SPEC] {",
        };
        let mut text = [mark, &name, b"}:"].concat();
        for word in words
            .argv
            .iter()
            .skip(2)
            .take_while(|word| !word.is_empty())
        {
            if text.len().saturating_add(word.len()).saturating_add(2) >= SAYONE_TEXT {
                break;
            }
            text.push(b' ');
            text.extend_from_slice(word);
        }
        text.retain(|byte| !matches!(byte, b'\r' | b'\n'));
        text.push(b'\n');
        let only_spectators = role == Role::Spectator && self.is_on("sv_spectalk");
        for other in named {
            let reader = self.server.clients.get(other).map(ClientSlot::role);
            // FTE passes over the players here, though a spectator's `say` reaches them.
            if !only_spectators || reader == Some(Role::Spectator) {
                self.print_to(other, PRINT_CHAT, &text)?;
            }
        }
        Ok(())
    }

    fn print_when_spawned(&mut self, id: ClientId, text: &[u8]) -> Result<(), RunError> {
        let slot = self.server.clients.get(id);
        if slot.is_some_and(ClientSlot::is_spawned) {
            self.print_to(id, PRINT_HIGH, text)?;
        }
        Ok(())
    }

    /// The clients of the game, each with its ping.
    fn pings(&self) -> Vec<(ClientId, i32)> {
        let slots = self.server.clients.iter();
        let there = slots.filter(|(_, slot)| slot.is_in_use());
        there.map(|(id, _)| (id, self.ping_of(id))).collect()
    }

    /// `SVNQ_Ping_f`.
    fn tell_pings(&mut self, id: ClientId) -> Result<(), RunError> {
        self.print_to(id, PRINT_HIGH, b"Client ping times:\n")?;
        for (other, ping) in self.pings() {
            let slot = self.server.clients.get(other);
            let name = slot.map_or_default(|slot| slot.name.clone());
            let line = [format!("{ping:3} ").as_bytes(), &name, b"\n"].concat();
            self.print_to(id, PRINT_HIGH, &line)?;
        }
        Ok(())
    }

    /// `SV_Pings_f` for a client of NetQuake's: a command that its console reads, with two numbers
    /// for each slot.
    fn report_pings(&mut self, id: ClientId) -> Result<(), RunError> {
        let pings = self.pings();
        let numbers = self.server.clients.max().ids().flat_map(|other| {
            let ping = pings.iter().find(|(there, _)| *there == other);
            // No packet of a player on this computer is lost.
            format!(" {} 0", ping.map_or(0, |(_, ping)| *ping)).into_bytes()
        });
        let text: Vec<u8> = b"pingplreport".iter().copied().chain(numbers).collect();
        let text = [text.as_slice(), b"\n"].concat();
        let message = self.message_of(|message| {
            message.write_byte(SVC_STUFFTEXT);
            message.write_string(&text);
        });
        self.send(id, Delivery::Reliable, &message)
    }

    /// `SV_SetInfo_f`.
    fn setinfo(&mut self, id: ClientId, words: &Words) -> Result<(), RunError> {
        match words.argv.as_slice() {
            [_] => self.print_userinfo(id),
            [_, key, value] => self.change_key(id, key, value),
            _ => self.print_to(id, PRINT_HIGH, b"usage: setinfo [ <key> <value> ]\n"),
        }
    }

    fn print_userinfo(&mut self, id: ClientId) -> Result<(), RunError> {
        self.print_to(id, PRINT_HIGH, b"User info settings:\n")?;
        let pairs = self.info_pairs(InfoTable::User(id.info_slot()));
        for (key, value) in &pairs {
            let mut line = b"\t".to_vec();
            line.extend_from_slice(key);
            line.resize(line.len().max(KEY_WIDTH.saturating_add(1)), b' ');
            let size = value.len();
            let breaks = |byte: &u8| matches!(byte, b'\n' | b'\r' | b'\t');
            if size > LONGEST_PRINTED || value.iter().any(breaks) {
                line.extend_from_slice(format!("<{size} BYTES>").as_bytes());
            } else {
                line.extend_from_slice(value);
            }
            line.push(b'\n');
            self.print_to(id, PRINT_HIGH, &line)?;
        }
        let size = size_of_pairs(&pairs);
        let line = format!("[{}/{MOST_KEYS}, {size}/{MOST_BYTES}]\n", pairs.len());
        self.print_to(id, PRINT_HIGH, line.as_bytes())
    }

    /// The part of `SV_SetInfo_f` that sets `key` of what client `id` says of itself, when it may.
    fn change_key(&mut self, id: ClientId, key: &[u8], value: &[u8]) -> Result<(), RunError> {
        if [key, value].iter().any(|part| part.contains(&b'\\')) {
            return Ok(());
        }
        let table = InfoTable::User(id.info_slot());
        let pairs = self.info_pairs(table);
        let old = pairs.iter().find(|(known, _)| known == key);
        let size_of = |value: &[u8]| key.len().saturating_add(value.len()).saturating_add(2);
        let shown = String::from_utf8_lossy(key);
        let kept = old.map_or(0, |(_, old)| size_of(old));
        if key.starts_with(b"*") && !self.may_name_version(id, key) {
            let line = format!("setinfo: {shown} may not be changed mid-game\n");
            return self.print_to(id, PRINT_HIGH, line.as_bytes());
        }
        let limit = if old.is_none() && !value.is_empty() && pairs.len() >= MOST_KEYS {
            Some(format!("{MOST_KEYS} keys"))
        } else if value.len() > kept
            && size_of_pairs(&pairs).saturating_add(size_of(value)) >= MOST_BYTES
        {
            Some(format!("{MOST_BYTES} bytes"))
        } else {
            None
        };
        if let Some(limit) = limit {
            let line =
                format!("setinfo: userinfo is limited to {limit}. Ignoring setting {shown}\n");
            return self.print_to(id, PRINT_MEDIUM, line.as_bytes());
        }
        let old = self.info_text(table, key);
        match self.set_info(table, key, value) {
            InfoChange::Same => return Ok(()),
            InfoChange::Changed => {}
        }
        match self.game() {
            Game::QuakeWorld => {}
            Game::Quake | Game::Hexen2 => self.keep_look(id, key, value),
        }
        if key != b"chat" {
            self.read_userinfo(id, Tell::Everyone)?;
        }
        let new = self.info_text(table, key);
        self.program_hears(Some(id), key, &old, &new)
    }

    /// Whether `key` is the name of its engine, which a client of NetQuake's gives until it enters.
    fn may_name_version(&self, id: ClientId, key: &[u8]) -> bool {
        let Some(slot) = self.server.clients.get(id) else {
            return false;
        };
        match slot.lifecycle() {
            Lifecycle::QuakeWorld(_) => false,
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => key == b"*ver" && !slot.is_spawned(),
        }
    }

    /// What a program of NetQuake's reads of a player's look in its fields.
    fn keep_look(&mut self, id: ClientId, key: &[u8], value: &[u8]) {
        let n = id.edict();
        if key == b"bottomcolor" {
            let team = atoi(value).wrapping_add(1);
            self.set_float(n, "team", int_to_float(team));
        }
        for (field, _) in PLAYER_LOOKS.iter().filter(|(_, look)| *look == key) {
            self.set_progs_text(n, field, value.to_vec());
        }
    }
}
