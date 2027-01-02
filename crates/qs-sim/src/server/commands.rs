// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_ExecuteCommand, PF_teamfield, PF_readcmd, PF_redirectcmd, PF_OpenPortal, PF_clientcommand, PF_sv_registercommand
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_ccmds.c, SV_Localinfo_f, SV_Serverinfo_f
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/cmd.c, Cmd_ExecuteString
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, InfoBuf_Print

//! The builtins that run commands (FTEBI-39), and the commands of FTEQW's console that a program
//! may give it while it runs.
//!
//! A command may end the level or the client that a function of the program works with. So those
//! that need the whole server wait until the function has returned.

use qc_builtins::engine_state::Access;
use qc_builtins::fte::{FteError, Function};
use qc_builtins::info::InfoTable;
use qc_vm::convert::float_to_int;
use qc_vm::{ErrorKind, RunError};

use super::ServerCall;
use crate::builtins::{PARM0, PARM1};
use crate::clients::{ClientId, ClientSlot};
use crate::console::{Change, command_names, next_fteqw_line};
use crate::messages::{Delivery, PRINT_HIGH};
use crate::protocol::fteqw::{PORTAL_SHORTS, PORTAL_STATE, SVC_SETPORTALSTATE};
use crate::user_commands::Words;
use crate::world::quakeworld::admin::Columns;

/// Half of FTEQW's `MAX_BACKBUFLEN`, which `SV_FlushRedirect` cuts a long text into.
const REDIRECTED_PIECE: usize = 600;
/// The least width of a key in a list of an info string.
const KEY_WIDTH: usize = 20;
/// A value longer than this is not printed.
const LONGEST_PRINTED: usize = 64;
/// `char value[512]`, without its end: the most of a value that `serverinfo` sets.
const LONGEST_VALUE: usize = 511;
/// The largest file that `serverinfoblob` reads.
const LARGEST_BLOB: usize = 64 * 1024 * 1024;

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

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one that runs commands.
    pub(crate) fn command_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::Clientcommand => self.clientcommand(),
            Function::Redirectcmd => self.redirectcmd(),
            Function::ExecuteCommand => self.execute_command(),
            Function::Readcmd => self.readcmd(),
            Function::SvRegistercommand => self.registercommand(),
            Function::Teamfield => self.teamfield(),
            Function::OpenPortal => self.open_portal(),
            _ => return None,
        })
    }

    /// `PF_clientcommand` (FTEBI-39.1).
    fn clientcommand(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let Some(id) = self.client_of(n) else {
            return self.refuse(FteError::Refused(
                "PF_clientcommand: entity is not a client",
            ));
        };
        let slot = self.server.clients.get(id);
        if !slot.is_some_and(ClientSlot::is_in_use) {
            return self.con_printf(b"PF_clientcommand: client is not active\n");
        }
        let text = self.parm_texts(PARM1)?;
        self.server.fte.waiting.push(Waiting::From(id, text));
        Ok(())
    }

    /// `PF_redirectcmd` (FTEBI-39.2).
    fn redirectcmd(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let text = self.parm_text(PARM1);
        let Some(id) = self.client_of(n) else {
            return Err(self.vm.run_error(ErrorKind::Builtin {
                message: "Parm 0 not a client".to_owned(),
            }));
        };
        self.server.fte.waiting.push(Waiting::For(id, text));
        Ok(())
    }

    /// `PF_ExecuteCommand` (FTEBI-39.3).
    fn execute_command(&mut self) -> Result<(), RunError> {
        let was = ["self", "other"].map(|name| (name, self.global(name)));
        self.run_console(GivenBy::Localcmd)?;
        for (name, value) in was {
            self.set_global(name, value);
        }
        Ok(())
    }

    /// `PF_readcmd` (FTEBI-39.4).
    fn readcmd(&mut self) -> Result<(), RunError> {
        let text = self.parm_text(PARM0);
        self.run_console(GivenBy::Localcmd)?;
        // What an `rcon` is to be sent is not the command's.
        let redirect = self.server.quakeworld.redirect.take();
        // What the program itself printed in this call comes before.
        let before = self.server.console_out.len();
        self.server.builtins.engine_mut().append_command(&text);
        self.run_console(GivenBy::Readcmd)?;
        let line = [b"PF_readcmd: ", text.as_slice(), b"\n"].concat();
        self.con_printf(&line)?;
        let printed = self.printed_since(before);
        self.server.quakeworld.redirect = redirect;
        self.return_text(Some(printed))
    }

    /// Takes back what the console has printed since it had `before` bytes.
    fn printed_since(&mut self, before: usize) -> Vec<u8> {
        let out = &mut self.server.console_out;
        out.split_off(before.min(out.len()))
    }

    /// What the console has printed since it had `before` bytes goes to client `id` and not to the
    /// server's console. A long text goes in pieces, as `SV_FlushRedirect` sends it.
    pub(crate) fn tell_printed(&mut self, id: ClientId, before: usize) -> Result<(), RunError> {
        let printed = self.printed_since(before);
        for piece in printed.chunks(REDIRECTED_PIECE) {
            self.print_to(id, PRINT_HIGH, piece)?;
        }
        Ok(())
    }

    /// `PF_sv_registercommand` (FTEBI-39.5).
    fn registercommand(&mut self) -> Result<(), RunError> {
        let name = self.parm_text(PARM0);
        let is_there = self.is_engines_command(&String::from_utf8_lossy(&name));
        if !is_there && !self.is_programs_command(&name) {
            self.server.fte.commands.push(name);
        }
        Ok(())
    }

    /// Whether the console of the engine has a command `name`.
    fn is_engines_command(&self, name: &str) -> bool {
        let names = command_names(self.server.builtins.engine().profile);
        names.iter().any(|known| known.eq_ignore_ascii_case(name))
    }

    /// Whether the program has made a console command `name`.
    fn is_programs_command(&self, name: &[u8]) -> bool {
        let mut commands = self.server.fte.commands.iter();
        commands.any(|command| command.eq_ignore_ascii_case(name))
    }

    /// `PF_teamfield` (FTEBI-39.6).
    fn teamfield(&mut self) -> Result<(), RunError> {
        let field = usize::try_from(self.vm.parm_raw(PARM0)).ok();
        self.server.fte.team_field = field.filter(|field| *field != 0);
        Ok(())
    }

    /// `PF_OpenPortal` (FTEBI-39.7). No map of Quake's has areas, so both are 0.
    fn open_portal(&mut self) -> Result<(), RunError> {
        let n = self.vm.parm_edict(PARM0)?;
        let state = i32::from(self.vm.parm_float(PARM1) != 0.0);
        let portal = float_to_int(self.progs_float(n, "style"));
        let message = self.message_of(|message| {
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
        for id in self.server.clients.max().ids() {
            if self.is_told(id) {
                self.send(id, Delivery::Reliable, &message)?;
            }
        }
        Ok(())
    }

    /// `Cbuf_Execute` while a function of the program runs: the lines are done in order up to the
    /// first that only the whole server can do.
    fn run_console(&mut self, given_by: GivenBy) -> Result<(), RunError> {
        loop {
            let buffer = core::mem::take(&mut self.server.builtins.engine_mut().command_buffer);
            if buffer.is_empty() {
                return Ok(());
            }
            let (line, rest) = next_fteqw_line(&buffer);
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

    /// `Cmd_ExecuteString`, while a function of the program runs.
    fn run_line(&mut self, line: &[u8], given_by: GivenBy) -> Result<Line, RunError> {
        let words = Words::of_fteqw(self.server.builtins.engine(), line);
        let Some(first) = words.argv.first() else {
            return Ok(Line::Done);
        };
        if self.does_command(&words, line)? {
            return Ok(Line::Done);
        }
        let name = String::from_utf8_lossy(first).into_owned();
        if name.eq_ignore_ascii_case("status") {
            for line in self.status_lines(Columns::Wide) {
                self.con_printf(&line)?;
            }
            return Ok(Line::Done);
        }
        if self.is_engines_command(&name) {
            return Ok(Line::Left);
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
                self.con_printf(format!("\"{name}\" is \"{current}\"\n").as_bytes())?;
            }
            (Some(_), Some(value)) => {
                self.cvar_set(&name, &String::from_utf8_lossy(value))?;
            }
            (None, _) => {
                let is_done = self.program_runs(line)?;
                let warns = self.is_on("developer")
                    || match given_by {
                        GivenBy::Localcmd => false,
                        GivenBy::Readcmd => self.is_on("cl_warncmd"),
                    };
                if !is_done && warns {
                    self.con_printf(format!("Unknown command \"{name}\"\n").as_bytes())?;
                }
            }
        }
        Ok(Line::Done)
    }

    /// `Cbuf_InsertText`: puts `text`, one or more whole lines, in front of what the console does
    /// next.
    fn insert_commands(&mut self, text: &[u8]) {
        let buffer = &mut self.server.builtins.engine_mut().command_buffer;
        let rest = core::mem::take(buffer);
        buffer.extend_from_slice(text);
        buffer.extend_from_slice(&rest);
    }

    /// Does the line of the console `words` when FTEQW's console has a command for it that needs no
    /// more of the server than a builtin has, or when the program has made one (FTEBI-39.8).
    /// `false` when it is neither.
    pub(crate) fn does_command(&mut self, words: &Words, line: &[u8]) -> Result<bool, RunError> {
        let Some(name) = words.argv.first() else {
            return Ok(false);
        };
        if self.is_programs_command(name) {
            self.program_runs(line)?;
            return Ok(true);
        }
        let engine = self.server.builtins.engine_mut();
        match name.to_ascii_lowercase().as_slice() {
            b"echo" => self.con_printf(&words.echoed())?,
            b"vstr" => match words.vstr(engine, None) {
                Ok(text) => self.insert_commands(&text),
                Err(misuse) => self.con_printf(misuse.to_string().as_bytes())?,
            },
            b"cvar_lockdefaults" => engine.cvars.lock_defaults(),
            b"cvar_purgedefaults" => engine.cvars.purge_defaults(),
            b"localinfo" => self.localinfo_command(words)?,
            b"serverinfo" | b"serverinfoblob" => self.serverinfo_command(words)?,
            _ => match words.changes(engine, None) {
                None => return Ok(false),
                Some(Ok(changes)) => {
                    for change in &changes {
                        self.change_setting(change)?;
                    }
                }
                Some(Err(misuse)) => self.con_printf(misuse.to_string().as_bytes())?,
            },
        }
        Ok(true)
    }

    /// Gives a setting its new text, and makes it when there is none.
    fn change_setting(&mut self, change: &Change) -> Result<(), RunError> {
        let cvars = &mut self.server.builtins.engine_mut().cvars;
        cvars.create_for_game(&change.name, &change.first, Access::Open);
        change.mark(cvars);
        self.cvar_set(&change.name, &change.text).map(|_| ())
    }

    /// `SV_Localinfo_f`.
    fn localinfo_command(&mut self, words: &Words) -> Result<(), RunError> {
        let table = InfoTable::Local;
        match words.argv.as_slice() {
            [_] => {
                self.con_printf(b"Local info settings:\n")?;
                self.print_info_and_size(table)
            }
            [_, key, value] if key.starts_with(b"*") => self.refuse_star(table, key, value),
            [_, key, value] => {
                let old = self.info_text(table, key);
                self.set_info(table, key, value);
                self.program_hears(None, key, &old, value)?;
                let line = [
                    b"Localinfo ".as_slice(),
                    key,
                    b" changed (",
                    &old,
                    b" -> ",
                    value,
                    b")\n",
                ];
                self.con_dprintf(&line.concat())
            }
            _ => self.con_printf(b"usage: localinfo [ <key> <value> ]\n"),
        }
    }

    /// `SV_Serverinfo_f`.
    fn serverinfo_command(&mut self, words: &Words) -> Result<(), RunError> {
        let table = InfoTable::Server;
        let (command, key, value) = match words.argv.as_slice() {
            [] | [_] => {
                self.con_printf(b"Server info settings:\n")?;
                return self.print_info_and_size(table);
            }
            [_, _] => return self.con_printf(b"usage: serverinfo [ <key> <value> ]\n"),
            [_, key, value, ..] if key.starts_with(b"*") => {
                return self.refuse_star(table, key, value);
            }
            [command, key, value @ ..] => (command, key, value),
        };
        if command.eq_ignore_ascii_case(b"serverinfoblob") {
            let file = value.first().map_or(&b""[..], Vec::as_slice);
            let read = self.server.builtins.engine().host.system().read(file);
            return match read {
                None => self.con_printf(&[b"Unable to read ", file, b"\n"].concat()),
                Some(bytes) if bytes.len() > LARGEST_BLOB => {
                    self.con_printf(b"File is over 64mb\n")
                }
                Some(bytes) => {
                    self.set_info(table, key, &bytes);
                    Ok(())
                }
            };
        }
        let mut value = value.join(&b' ');
        value.truncate(LONGEST_VALUE);
        self.set_info(table, key, &value);
        let name = String::from_utf8_lossy(key);
        if self.server.builtins.engine().cvars.setting(&name).is_some() {
            self.cvar_set(&name, &String::from_utf8_lossy(&value))?;
        }
        Ok(())
    }

    /// A key that starts with a star is the engine's. `*` alone, set to nothing, clears the keys
    /// that are not, and that no setting has.
    fn refuse_star(&mut self, table: InfoTable, key: &[u8], value: &[u8]) -> Result<(), RunError> {
        if key != b"*" || !value.is_empty() {
            return self.con_printf(b"Can't set * keys\n");
        }
        for (key, _) in self.info_pairs(table) {
            let name = String::from_utf8_lossy(&key);
            let cvars = &self.server.builtins.engine().cvars;
            let is_settings = match table {
                InfoTable::Server => cvars.server_info_name(&name).is_some(),
                InfoTable::Local | InfoTable::User(_) | InfoTable::Connecting => false,
            };
            if !key.starts_with(b"*") && !is_settings {
                self.set_info(table, &key, b"");
            }
        }
        Ok(())
    }

    fn print_info_and_size(&mut self, table: InfoTable) -> Result<(), RunError> {
        self.print_info(table)?;
        let size = size_of_pairs(&self.info_pairs(table));
        self.con_printf(format!("[{size}]\n").as_bytes())
    }

    /// `InfoBuf_Print`.
    pub(crate) fn print_info(&mut self, table: InfoTable) -> Result<(), RunError> {
        for (key, value) in self.info_pairs(table) {
            let mut line = b"^2".to_vec();
            line.extend_from_slice(&key);
            line.resize(line.len().max(KEY_WIDTH.saturating_add(2)), b' ');
            let size = value.len();
            let is_printed = size <= LONGEST_PRINTED
                && !value
                    .iter()
                    .any(|byte| matches!(byte, b'\n' | b'\r' | b'\t'));
            if value.contains(&0) {
                line.extend_from_slice(format!("^1<BINARY {size} BYTES>").as_bytes());
            } else if is_printed {
                line.extend_from_slice(b"^7");
                line.extend_from_slice(&value);
            } else {
                line.extend_from_slice(format!("^1<{size} BYTES>").as_bytes());
            }
            line.push(b'\n');
            self.con_printf(&line)?;
        }
        Ok(())
    }

    /// The keys of an info string and what each is.
    pub(crate) fn info_pairs(&self, table: InfoTable) -> Vec<(Vec<u8>, Vec<u8>)> {
        self.server.builtins.engine().cvars.info().pairs(table)
    }
}

/// `totalsize`: the bytes that an info string takes.
pub(crate) fn size_of_pairs(pairs: &[(Vec<u8>, Vec<u8>)]) -> usize {
    pairs.iter().fold(0, |size, (key, value)| {
        size.saturating_add(key.len())
            .saturating_add(value.len())
            .saturating_add(2)
    })
}
