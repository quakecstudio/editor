// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_user.c, SV_SetInfo_f, SV_ShowServerinfo_f, SV_Rate_f, Cmd_Notarget_f, Cmd_God_f, Cmd_Give_f, Cmd_Spiderpig_f, Cmd_Noclip_f, Cmd_6dof_f, Cmd_Fly_f, Cmd_SetPos_f, SVNQ_NQInfo_f, SVNQ_DPModel_f, SVNQ_DPSkin_f
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_ccmds.c, SV_MayCheat

//! The commands of a client that FTEQW's server does and id's does not, or does otherwise
//! (FTEBI-38.10).

use qc_builtins::engine_state::{BUILTIN_FL_NOTARGET, EngineProfile};
use qc_builtins::info::{InfoChange, InfoTable};
use qc_builtins::userinfo::atoi;
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::int_to_float;
use qs_units::Vec3;

use super::info::Tell;
use crate::clients::ClientId;
use crate::messages::PRINT_HIGH;
use crate::physics::MoveType;
use crate::server::ServerCall;
use crate::spawn::c_atof;
use crate::user_commands::{FL_GODMODE, Switched, Words};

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
/// How a list of a client's own keys is laid out.
const KEY_WIDTH: usize = 20;
/// `PRINT_MEDIUM`.
const PRINT_MEDIUM: i32 = 1;

const NO_CHEATS: &[u8] = b"Cheats are not allowed on this server\n";

/// A way to move that a cheat gives.
#[derive(Clone, Copy, Debug)]
struct Way {
    kind: MoveType,
    /// `solid` while the player moves so; `None` leaves it.
    solid: Option<f32>,
    on: &'static str,
    off: &'static str,
}

impl Way {
    /// The way to move that the command `name` gives.
    fn named(name: &[u8]) -> Option<Self> {
        Some(match name {
            b"noclip" => Self {
                kind: MoveType::Noclip,
                solid: Some(SOLID_TRIGGER),
                on: "noclip ON\n",
                off: "noclip OFF\n",
            },
            b"fly" => Self {
                kind: MoveType::Fly,
                solid: None,
                on: "flymode ON\n",
                off: "flymode OFF\n",
            },
            b"6dof" => Self {
                kind: MoveType::SixDegrees,
                solid: None,
                on: "6dof mode ON\n",
                off: "6dof mode OFF\n",
            },
            b"spiderpig" => Self {
                kind: MoveType::WallWalk,
                solid: Some(SOLID_TRIGGER),
                on: "Spider-Pig, Spider-Pig, does whatever a Spider-Pig does...\n",
                off: "Spider-Pig, Spider-Pig!\n",
            },
            _ => return None,
        })
    }
}

impl ServerCall<'_, '_, '_> {
    /// Does the command `words` of client `id` when FTEQW's server does it in its own way; `false`
    /// when it is one that id's server does, or that this one does not know.
    pub(crate) fn does_client_command(
        &mut self,
        id: ClientId,
        words: &Words,
    ) -> Result<bool, RunError> {
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => return Ok(false),
            EngineProfile::Fteqw => {}
        }
        let Some(name) = words.argv.first() else {
            return Ok(false);
        };
        let n = id.edict();
        match name.as_slice() {
            b"setinfo" => self.setinfo(id, words)?,
            b"serverinfo" => {
                let before = self.server.console_out.len();
                self.print_info(InfoTable::Server);
                self.tell_printed(id, before)?;
            }
            b"rate" => self.rate(id, words)?,
            b"name" => match self.game() {
                // NetQuake's own clients are told by their own message.
                Game::Quake | Game::Hexen2 => return Ok(false),
                Game::QuakeWorld => {
                    let name = words.argv.get(1).cloned().unwrap_or_default();
                    self.set_info_of(id, b"name", &name)?;
                }
            },
            b"playermodel" | b"playerskin" => {
                let key = name.strip_prefix(b"player").unwrap_or_default().to_vec();
                let value = words.argv.get(1).cloned().unwrap_or_default();
                self.set_info_of(id, &key, &value)?;
            }
            b"god" | b"notarget" | b"noclip" | b"fly" | b"6dof" | b"spiderpig" | b"give"
            | b"setpos"
                if !self.may_cheat() =>
            {
                self.print_to(id, PRINT_HIGH, NO_CHEATS)?;
            }
            b"god" => {
                let state = self.toggle_flag(n, FL_GODMODE);
                self.print_to(id, PRINT_HIGH, &state.line("godmode"))?;
            }
            b"notarget" => {
                let state = self.toggle_flag(n, BUILTIN_FL_NOTARGET);
                self.print_to(id, PRINT_HIGH, &state.line("notarget"))?;
            }
            b"give" => self.give_cheat(id, words)?,
            b"setpos" => self.setpos(id, words)?,
            // FTEQW's list has these two for NetQuake's clients, and no function for them.
            b"kick" | b"ban" => match self.game() {
                Game::Quake | Game::Hexen2 => {}
                Game::QuakeWorld => return Ok(false),
            },
            other => {
                let Some(way) = Way::named(other) else {
                    return Ok(false);
                };
                self.move_as(id, way)?;
            }
        }
        Ok(true)
    }

    /// `SV_MayCheat`: in a game for one, or where `sv_cheats` is set.
    fn may_cheat(&self) -> bool {
        self.is_on("sv_cheats") || self.server.clients.max().get() == 1
    }

    /// Lets client `id` move in the way `way`, or walk again when it does already.
    fn move_as(&mut self, id: ClientId, way: Way) -> Result<(), RunError> {
        let n = id.edict();
        let text = match self.toggle_movetype(n, way.kind) {
            Switched::On => {
                if let Some(solid) = way.solid {
                    self.set_float(n, "solid", solid);
                }
                way.on
            }
            Switched::Off => {
                let is_alive = self.float(n, "health") > 0.0;
                self.set_float(
                    n,
                    "solid",
                    if is_alive { SOLID_SLIDEBOX } else { SOLID_NOT },
                );
                way.off
            }
        };
        self.print_to(id, PRINT_HIGH, text.as_bytes())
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
        self.set_quietly(InfoTable::User(id.info_slot()), b"rate", rate);
        self.read_userinfo(id, Tell::Everyone)?;
        let line = format!("rate is changed to {}\n", atoi(rate));
        self.print_to(id, PRINT_HIGH, line.as_bytes())
    }

    /// `SV_SetInfo_f`.
    fn setinfo(&mut self, id: ClientId, words: &Words) -> Result<(), RunError> {
        self.refresh_userinfo(id);
        match words.argv.as_slice() {
            [_] => self.print_userinfo(id),
            [_, key, value] => self.set_info_of(id, key, value),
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
            line.extend_from_slice(value);
            line.push(b'\n');
            self.print_to(id, PRINT_HIGH, &line)?;
        }
        let size = size_of_pairs(&pairs);
        let line = format!("[{}/{MOST_KEYS}, {size}/{MOST_BYTES}]\n", pairs.len());
        self.print_to(id, PRINT_HIGH, line.as_bytes())
    }

    /// Sets `key` of what client `id` says of itself, when it may.
    fn set_info_of(&mut self, id: ClientId, key: &[u8], value: &[u8]) -> Result<(), RunError> {
        if key.contains(&b'\\') || value.contains(&b'\\') {
            return Ok(());
        }
        let shown = String::from_utf8_lossy(key).into_owned();
        let table = InfoTable::User(id.info_slot());
        let pairs = self.info_pairs(table);
        let is_new = !pairs.iter().any(|(known, _)| known == key);
        if key.starts_with(b"*") {
            let line = format!("setinfo: {shown} may not be changed mid-game\n");
            return self.print_to(id, PRINT_HIGH, line.as_bytes());
        }
        if is_new && !value.is_empty() && pairs.len() >= MOST_KEYS {
            let line = format!(
                "setinfo: userinfo is limited to {MOST_KEYS} keys. Ignoring setting {shown}\n"
            );
            return self.print_to(id, PRINT_MEDIUM, line.as_bytes());
        }
        let added = key.len().saturating_add(value.len()).saturating_add(2);
        let kept = self.info_text(table, key).len();
        if value.len() > kept && size_of_pairs(&pairs).saturating_add(added) >= MOST_BYTES {
            let line = format!(
                "setinfo: userinfo is limited to {MOST_BYTES} bytes. Ignoring setting {shown}\n"
            );
            return self.print_to(id, PRINT_MEDIUM, line.as_bytes());
        }
        let old = self.info_text(table, key);
        if self.set_quietly(table, key, value) == InfoChange::Same {
            return Ok(());
        }
        match self.game() {
            Game::QuakeWorld => {}
            Game::Quake | Game::Hexen2 => self.keep_look(id, key, value),
        }
        if key != b"chat" {
            self.read_userinfo(id, Tell::Everyone)?;
        }
        let new = self.info_text(table, key);
        self.program_hears(Some(id), key, &old, &new)?;
        self.tell_userinfo(id, key)
    }

    /// What a program of NetQuake's reads of a player's look in its fields.
    fn keep_look(&mut self, id: ClientId, key: &[u8], value: &[u8]) {
        let field = match key {
            b"bottomcolor" => {
                let team = atoi(value).wrapping_add(1);
                self.set_float(id.edict(), "team", int_to_float(team));
                return;
            }
            b"model" => "playermodel",
            b"skin" => "playerskin",
            _ => return,
        };
        let strings = &mut self.server.builtins.engine_mut().strings;
        let text = strings.make(value.to_vec());
        self.set_extra_slots(id.edict(), field, [Slot::from_i32(text)]);
    }
}

/// `totalsize`: the bytes that an info string takes.
pub(super) fn size_of_pairs(pairs: &[(Vec<u8>, Vec<u8>)]) -> usize {
    pairs.iter().fold(0, |size, (key, value)| {
        size.saturating_add(key.len())
            .saturating_add(value.len())
            .saturating_add(2)
    })
}
