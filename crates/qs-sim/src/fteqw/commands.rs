// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_ExecuteCommand, PF_teamfield, PF_readcmd, PF_redirectcmd, PF_OpenPortal, PF_clientcommand, PF_sv_registercommand
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_ccmds.c, SV_Localinfo_f
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/cmd.c, Cmd_set_f, Cmd_toggle_f, Cmd_Vstr_f, Cvar_Inc_f
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, InfoBuf_Print

//! The builtins that run commands (FTEBI-39), and the commands of FTEQW's console that programs
//! use most.
//!
//! A command may end the level or the client that a function of the program works with. So those
//! that need the whole server wait until the function has returned.

use qc_builtins::engine_state::Maker;
use qc_builtins::fte::{Function, written};
use qc_builtins::info::InfoTable;
use qc_vm::RunError;
use qc_vm::convert::float_to_int;

use super::client_commands::size_of_pairs;
use super::map::MapCall;
use super::physics::FteServer;
use super::sending::Delivery;
use crate::clients::ClientId;
use crate::console::{command_names, next_line};
use crate::messages::PRINT_HIGH;
use crate::server::ServerCall;
use crate::spawn::{ParseRules, c_atof};
use crate::user_commands::{Words, tokenize};

/// `svc_setportalstate`, and what its first byte says beside the state of the portal.
pub(super) const SVC_SETPORTALSTATE: i32 = 62;
const PORTAL_STATE: i32 = 0xe0;
pub(super) const PORTAL_SHORTS: i32 = 2;
/// The least width of a key in a list of an info string.
const KEY_WIDTH: usize = 20;
/// A value longer than this is not printed.
const LONGEST_PRINTED: usize = 64;
/// How many words a command with a key and a value has.
const PAIR: usize = 3;

/// A command that waits until no function of the program runs.
#[derive(Clone, Debug)]
pub(crate) enum Waiting {
    /// `clientcommand`: it is done as if the client had sent it.
    From(ClientId, Vec<u8>),
    /// `redirectcmd`: the server's console does it, and the client reads what it prints.
    For(ClientId, Vec<u8>),
}

/// Who gave the console its lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GivenBy {
    /// `localcmd`, whose unknown commands the console passes over in silence.
    Localcmd,
    /// `readcmd`, whose lines are as good as typed ones.
    Readcmd,
}

/// What became of a line of the console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Done,
    /// Only the whole server can do it.
    Left,
}

/// The text without the blanks around it, and without the comment that ends it.
fn value_of_line(args: &[u8]) -> &[u8] {
    let comment = args.windows(2).position(|pair| pair == b"//");
    let text = args.get(..comment.unwrap_or(args.len())).unwrap_or(args);
    text.trim_ascii()
}

impl FteServer {
    /// The commands that wait until no function of the program runs.
    pub(super) fn take_waiting(&mut self) -> Vec<Waiting> {
        core::mem::take(&mut self.waiting)
    }

    /// Whether the program has made a console command `name`.
    pub(super) fn has_command(&self, name: &[u8]) -> bool {
        self.commands.iter().any(|command| command == name)
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one that runs commands.
    pub(super) fn command(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Clientcommand => self.clientcommand(),
            Function::Redirectcmd => self.redirectcmd(),
            Function::ExecuteCommand => self.execute_command(),
            Function::Readcmd => self.readcmd(),
            Function::SvRegistercommand
            | Function::CsRegistercommand
            | Function::MenuRegistercommand => self.registercommand(),
            Function::Teamfield => self.teamfield(),
            Function::OpenPortal => self.open_portal(),
            _ => return None,
        })
    }

    /// `PF_clientcommand` (FTEBI-39.1).
    fn clientcommand(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let Some(id) = self.world().client_of(n) else {
            return self.refuse("PF_clientcommand: entity is not a client");
        };
        let slot = self.server.clients.get(id);
        if !slot.is_some_and(|slot| slot.is_in_use()) {
            self.server
                .con_printf(b"PF_clientcommand: client is not active\n");
            return Ok(());
        }
        let text = self.text_from(1)?;
        self.server.fteqw.waiting.push(Waiting::From(id, text));
        Ok(())
    }

    /// `PF_redirectcmd` (FTEBI-39.2).
    fn redirectcmd(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let text = self.text(1)?;
        let Some(id) = self.world().client_of(n) else {
            return Err(self.run_failure("Parm 0 not a client"));
        };
        self.server.fteqw.waiting.push(Waiting::For(id, text));
        Ok(())
    }

    /// `PF_ExecuteCommand` (FTEBI-39.3).
    fn execute_command(&mut self) -> Result<(), RunError> {
        let mut world = self.world();
        let was = ["self", "other"].map(|name| (name, world.global(name)));
        world.run_console(GivenBy::Localcmd)?;
        for (name, value) in was {
            world.set_global(name, value);
        }
        Ok(())
    }

    /// `PF_readcmd` (FTEBI-39.4).
    fn readcmd(&mut self) -> Result<(), RunError> {
        let text = self.text(0)?;
        let mut world = self.world();
        world.run_console(GivenBy::Localcmd)?;
        let before = world.server.console_out.len();
        // A full command buffer drops the text, as FTEQW's does.
        let _kept = world.server.builtins.engine_mut().append_command(&text);
        world.run_console(GivenBy::Readcmd)?;
        let line = [b"PF_readcmd: ", text.as_slice(), b"\n"].concat();
        world.server.con_printf(&line);
        let printed = world.server.console_out.split_off(before);
        self.give_text(printed)
    }

    /// `PF_sv_registercommand` (FTEBI-39.5).
    fn registercommand(&mut self) -> Result<(), RunError> {
        let name = self.text(0)?;
        let game = self.world().game();
        let text = String::from_utf8_lossy(&name);
        let is_engines = command_names(game).iter().any(|known| *known == text);
        let commands = &mut self.server.fteqw.commands;
        if !is_engines && !commands.contains(&name) {
            commands.push(name);
        }
        Ok(())
    }

    /// `PF_teamfield` (FTEBI-39.6).
    fn teamfield(&mut self) -> Result<(), RunError> {
        let field = self.whole(0)?;
        self.server.fteqw.team_field = usize::try_from(field).ok().filter(|field| *field != 0);
        Ok(())
    }

    /// `PF_OpenPortal` (FTEBI-39.7). No map of Quake's has areas, so both are 0.
    fn open_portal(&mut self) -> Result<(), RunError> {
        let n = self.entity(0)?;
        let state = i32::from(self.number_of(1)? != 0.0);
        let world = self.world();
        let portal = float_to_int(world.extra(n, "style"));
        let message = world.message_of(|message| {
            message.write_byte(SVC_SETPORTALSTATE);
            if portal > u8::MAX.into() {
                message.write_byte(PORTAL_STATE | PORTAL_SHORTS | state);
                for part in [portal, 0, 0] {
                    message.write_short(part);
                }
            } else {
                message.write_byte(PORTAL_STATE | state);
                for part in [portal, 0, 0] {
                    message.write_byte(part);
                }
            }
        });
        let mut world = self.world();
        for id in world.told() {
            world.send(id, Delivery::Reliable, &message)?;
        }
        Ok(())
    }
}

impl ServerCall<'_, '_, '_> {
    /// `Cbuf_Execute` while a function of the program runs: the lines are done in order up to the
    /// first that only the whole server can do.
    fn run_console(&mut self, given_by: GivenBy) -> Result<(), RunError> {
        loop {
            let buffer = core::mem::take(&mut self.server.builtins.engine_mut().command_buffer);
            if buffer.is_empty() {
                return Ok(());
            }
            let (line, rest) = next_line(&buffer);
            self.server.builtins.engine_mut().command_buffer = rest.to_vec();
            match self.run_line(line, given_by)? {
                Line::Done => {}
                Line::Left => {
                    self.server.builtins.engine_mut().command_buffer = buffer;
                    return Ok(());
                }
            }
        }
    }

    fn run_line(&mut self, line: &[u8], given_by: GivenBy) -> Result<Line, RunError> {
        let words = tokenize(line, ParseRules::of(self.game()));
        let Some(first) = words.argv.first() else {
            return Ok(Line::Done);
        };
        if self.does_command(&words, line)? {
            return Ok(Line::Done);
        }
        let name = String::from_utf8_lossy(first).into_owned();
        match name.to_ascii_lowercase().as_str() {
            "status" => {
                for line in self.status_lines() {
                    self.server.con_printf(&line);
                }
                return Ok(Line::Done);
            }
            lower
                if command_names(self.game())
                    .iter()
                    .any(|known| known == lower) =>
            {
                return Ok(Line::Left);
            }
            _ => {}
        }
        let mut aliases = self.server.aliases.iter();
        let alias = aliases.find(|(alias, _)| alias.eq_ignore_ascii_case(&name));
        if let Some(text) = alias.map(|(_, text)| text.clone()) {
            self.insert_commands(text.as_bytes());
            return Ok(Line::Done);
        }
        let current = self.server.builtins.engine().cvars.text(&name);
        match (current.map(str::to_owned), words.argv.get(1)) {
            (Some(current), None) => {
                let line = format!("\"{name}\" is \"{current}\"\n");
                self.server.con_printf(line.as_bytes());
            }
            (Some(_), Some(value)) => {
                self.cvar_set(&name, &String::from_utf8_lossy(value))?;
            }
            (None, _) => {
                let is_done = self.program_runs(line)?;
                let warns = match given_by {
                    GivenBy::Localcmd => self.is_on("developer"),
                    GivenBy::Readcmd => self.is_on("cl_warncmd") || self.is_on("developer"),
                };
                if !is_done && warns {
                    let line = format!("Unknown command \"{name}\"\n");
                    self.server.con_printf(line.as_bytes());
                }
            }
        }
        Ok(Line::Done)
    }

    /// Puts `text` in front of what the console does next.
    fn insert_commands(&mut self, text: &[u8]) {
        let buffer = &mut self.server.builtins.engine_mut().command_buffer;
        let rest = core::mem::take(buffer);
        buffer.extend_from_slice(text);
        if text.last().is_some_and(|last| *last != b'\n') {
            buffer.push(b'\n');
        }
        buffer.extend_from_slice(&rest);
    }

    /// Does the line of the console `words` when FTEQW's console has a command for it that id's
    /// has not, or the program has made one (FTEBI-39.8). `false` when it is neither.
    pub(crate) fn does_command(&mut self, words: &Words, line: &[u8]) -> Result<bool, RunError> {
        let Some(name) = words.argv.first() else {
            return Ok(false);
        };
        if self.server.fteqw.has_command(name) {
            self.program_runs(line)?;
            return Ok(true);
        }
        match name.as_slice() {
            b"echo" => {
                let said = words.argv.get(1..).unwrap_or_default().join(&b' ');
                self.server.con_printf(&[said.as_slice(), b"\n"].concat());
            }
            b"set" | b"seta" | b"set_tp" | b"setfl" => self.set_command(words)?,
            b"toggle" => self.toggle_command(words)?,
            b"inc" => self.inc_command(words)?,
            b"vstr" => self.vstr_command(words),
            b"localinfo" => self.localinfo_command(words)?,
            b"serverinfo" => self.serverinfo_command(words)?,
            b"cvar_lockdefaults" => {
                self.server.builtins.engine_mut().cvars.lock_defaults();
            }
            b"cvar_purgedefaults" => {
                self.server.builtins.engine_mut().cvars.purge_defaults();
            }
            b"route_reload" => self.reload_routes(),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The setting of a name, made as `text` when there is none.
    fn setting_or_new(&mut self, name: &str, text: &str) {
        let cvars = &mut self.server.builtins.engine_mut().cvars;
        if cvars.setting(name).is_none() {
            cvars.make(name, text, Maker::Player);
        }
    }

    /// `Cmd_set_f`.
    fn set_command(&mut self, words: &Words) -> Result<(), RunError> {
        let [command, name, value, others @ ..] = words.argv.as_slice() else {
            let command = words.argv.first().map_or(&b""[..], Vec::as_slice);
            let name = words.argv.get(1).map_or(&b"<var>"[..], Vec::as_slice);
            let line = if command == b"setfl" {
                [command, b" ", name, b" <value> <a|u|s>\n"].concat()
            } else {
                [command, b" ", name, b" <value>\n"].concat()
            };
            self.server.con_printf(&line);
            return Ok(());
        };
        let is_plain = command != b"setfl" && !others.is_empty();
        let mut value = value.clone();
        if is_plain {
            // The value is all the rest of the line, with its quotes.
            let rest = words.args.trim_ascii_start();
            let after = rest
                .get(name.len()..)
                .unwrap_or_default()
                .trim_ascii_start();
            value = value_of_line(after).to_vec();
        }
        let (name, value) = (
            String::from_utf8_lossy(name).into_owned(),
            String::from_utf8_lossy(&value).into_owned(),
        );
        self.setting_or_new(&name, &value);
        self.cvar_set(&name, &value).map(|_| ())
    }

    /// `Cmd_toggle_f`.
    fn toggle_command(&mut self, words: &Words) -> Result<(), RunError> {
        let text = |n: usize| {
            let word = words.argv.get(n)?;
            Some(String::from_utf8_lossy(word).into_owned())
        };
        let Some(name) = text(1) else {
            self.server.con_printf(b"missing cvar name\n");
            return Ok(());
        };
        self.setting_or_new(&name, "0");
        let Some(setting) = self.server.builtins.engine().cvars.setting(&name) else {
            return Ok(());
        };
        let value = match text(2) {
            Some(wanted) if wanted == setting.text() => {
                text(PAIR).unwrap_or_else(|| setting.first().to_owned())
            }
            Some(wanted) => wanted,
            None if self.setting_named(&name, 0.0) == 0.0 => "1".to_owned(),
            None => "0".to_owned(),
        };
        self.cvar_set(&name, &value).map(|_| ())
    }

    /// `Cvar_Inc_f`.
    fn inc_command(&mut self, words: &Words) -> Result<(), RunError> {
        let (name, by) = match words.argv.as_slice() {
            [_, name] => (name, 1.0),
            [_, name, by] => (name, c_atof(by)),
            _ => {
                self.server.con_printf(b"inc <cvar> [value]\n");
                return Ok(());
            }
        };
        let name = String::from_utf8_lossy(name).into_owned();
        let Some(value) = self.server.builtins.engine().cvars.value(&name) else {
            let line = format!("Unknown variable \"{name}\"\n");
            self.server.con_printf(line.as_bytes());
            return Ok(());
        };
        let value = written(value + by);
        self.cvar_set(&name, &value).map(|_| ())
    }

    /// `Cmd_Vstr_f`.
    fn vstr_command(&mut self, words: &Words) {
        let [_, name] = words.argv.as_slice() else {
            self.server
                .con_printf(b"vstr <variablename> : execute a variable command\n");
            return;
        };
        let name = String::from_utf8_lossy(name);
        let text = self.server.builtins.engine().cvars.text(&name);
        let text = text.unwrap_or_default().to_owned();
        self.insert_commands(text.as_bytes());
    }

    /// `SV_Localinfo_f`.
    fn localinfo_command(&mut self, words: &Words) -> Result<(), RunError> {
        let table = InfoTable::Local;
        match words.argv.as_slice() {
            [_] => {
                self.server.con_printf(b"Local info settings:\n");
                self.print_info_and_size(table);
                Ok(())
            }
            [_, key, value] if key.starts_with(b"*") => {
                self.refuse_star(table, key, value);
                Ok(())
            }
            [_, key, value] => {
                let old = self.info_text(table, key);
                self.set_blob(table, key, value)?;
                self.program_hears(None, key, &old, value)
            }
            _ => {
                self.server
                    .con_printf(b"usage: localinfo [ <key> <value> ]\n");
                Ok(())
            }
        }
    }

    /// `SV_Serverinfo_f`.
    fn serverinfo_command(&mut self, words: &Words) -> Result<(), RunError> {
        let table = InfoTable::Server;
        match words.argv.as_slice() {
            [_] => {
                self.server.con_printf(b"Server info settings:\n");
                self.print_info_and_size(table);
                Ok(())
            }
            [_, _] => {
                self.server
                    .con_printf(b"usage: serverinfo [ <key> <value> ]\n");
                Ok(())
            }
            [_, key, value, ..] if key.starts_with(b"*") => {
                self.refuse_star(table, key, value);
                Ok(())
            }
            [_, key, value @ ..] => {
                let value = value.join(&b' ');
                self.set_blob(table, key, &value)?;
                let name = String::from_utf8_lossy(key);
                if self.server.builtins.engine().cvars.setting(&name).is_some() {
                    self.cvar_set(&name, &String::from_utf8_lossy(&value))?;
                }
                Ok(())
            }
            [] => Ok(()),
        }
    }

    /// A key that starts with a star is the engine's. `*` alone, set to nothing, clears the others.
    fn refuse_star(&mut self, table: InfoTable, key: &[u8], value: &[u8]) {
        if key != b"*" || !value.is_empty() {
            self.server.con_printf(b"Can't set * keys\n");
            return;
        }
        for (key, _) in self.info_pairs(table) {
            let name = String::from_utf8_lossy(&key).into_owned();
            let cvars = &self.server.builtins.engine().cvars;
            let is_kept = key.starts_with(b"*") || cvars.is_server_info(&name);
            if table == InfoTable::Local || !is_kept {
                self.set_quietly(table, &key, b"");
            }
        }
    }

    fn print_info_and_size(&mut self, table: InfoTable) {
        self.print_info(table);
        let size = size_of_pairs(&self.info_pairs(table));
        self.server.con_printf(format!("[{size}]\n").as_bytes());
    }

    /// `InfoBuf_Print`.
    pub(super) fn print_info(&mut self, table: InfoTable) {
        let pairs = self.info_pairs(table);
        for (key, value) in &pairs {
            let mut line = b"^2".to_vec();
            line.extend_from_slice(key);
            line.resize(line.len().max(KEY_WIDTH.saturating_add(2)), b' ');
            let is_long = value.len() > LONGEST_PRINTED;
            if value.contains(&0) {
                let bytes = value.len();
                line.extend_from_slice(format!("^1<BINARY {bytes} BYTES>\n").as_bytes());
            } else if is_long || value.iter().any(|byte| b"\n\r\t".contains(byte)) {
                line.extend_from_slice(format!("^1<{} BYTES>\n", value.len()).as_bytes());
            } else {
                line.extend_from_slice(b"^7");
                line.extend_from_slice(value);
                line.push(b'\n');
            }
            self.server.con_printf(&line);
        }
    }

    /// The keys of an info string and what each is.
    pub(super) fn info_pairs(&self, table: InfoTable) -> Vec<(Vec<u8>, Vec<u8>)> {
        let info = self.server.builtins.engine().cvars.info();
        info.keys(table)
            .into_iter()
            .map(|key| {
                let value = info.blob_for_key(table, &key).unwrap_or_default();
                (key, value)
            })
            .collect()
    }

    /// What the console printed since it had `before` bytes goes to client `id`.
    pub(crate) fn tell_printed(&mut self, id: ClientId, before: usize) -> Result<(), RunError> {
        let out = &mut self.server.console_out;
        let printed = out.split_off(before.min(out.len()));
        self.print_to(id, PRINT_HIGH, &printed)
    }
}
