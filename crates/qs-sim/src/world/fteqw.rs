// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_clientcommand, PF_redirectcmd, PR_PreShutdown

//! What FTEQW's builtins and hooks need the whole world for (FTEBI-38, FTEBI-39).

use qc_builtins::EngineProfile;
use qc_builtins::info::InfoTable;
use qc_progs::{Game, Progs};

use super::{World, WorldError};
use crate::NetAdr;
use crate::clients::{ClientId, Lifecycle};
use crate::console::Flow;
use crate::fteqw::{Sender, Waiting};
use crate::user_commands::Words;

/// `NET_AdrToString` of the server's own client.
const OWN_ADDRESS: &str = "QLoopBack";

impl World {
    /// Does the commands that a program gave while its functions ran, in the order that it gave
    /// them (FTEBI-39.1, FTEBI-39.2). Those that they give in turn wait for the next time.
    pub(super) fn do_waiting(&mut self, progs: &Progs<'_>) -> Result<(), WorldError> {
        for waiting in self.server.take_waiting() {
            match waiting {
                Waiting::From(id, text) => match self.game() {
                    Game::QuakeWorld => self.do_user_command(progs, id, &text, Sender::Program)?,
                    Game::Quake | Game::Hexen2 => {
                        self.do_client_command(progs, id, &text, Sender::Program)?;
                    }
                },
                Waiting::For(id, text) => self.redirect(progs, id, &text)?,
            }
        }
        Ok(())
    }

    /// The console does `text`, and client `id` reads what it prints.
    fn redirect(&mut self, progs: &Progs<'_>, id: ClientId, text: &[u8]) -> Result<(), WorldError> {
        let before = self.server.console_out.len();
        self.server.read_by(Some(id));
        let flow = self.execute_line(progs, text);
        self.server.read_by(None);
        match flow {
            Flow::Next | Flow::Wait => {}
            Flow::Host(command) => self.pending_host = Some(command),
        }
        self.call(progs)
            .tell_printed(id, before)
            .map_err(WorldError::Frame)
    }

    /// Whether FTEQW's console did the line `words`, which id's has no command for (FTEBI-39.8).
    pub(crate) fn does_console_command(
        &mut self,
        progs: &Progs<'_>,
        words: &Words,
        line: &[u8],
    ) -> bool {
        match self.server.builtins.engine().profile {
            EngineProfile::Id | EngineProfile::VkQuake => return false,
            EngineProfile::Fteqw => {}
        }
        if words.argv.first().is_some_and(|name| name == b"cvarreset") {
            self.cvarreset(words);
            return true;
        }
        let done = self.call(progs).does_command(words, line);
        done.unwrap_or_else(|error| {
            self.print(format!("{}\n", error.message()));
            true
        })
    }

    /// Whether the program did a line that the console does not know (FTEBI-38.5).
    pub(crate) fn program_does(&mut self, progs: &Progs<'_>, line: &[u8]) -> bool {
        let done = self.call(progs).program_runs(line);
        done.unwrap_or_else(|error| {
            self.print(format!("{}\n", error.message()));
            true
        })
    }

    /// The client whose address is `from`.
    pub(super) fn linked_client(&self, from: NetAdr) -> Option<ClientId> {
        self.server.clients.iter().find_map(|(id, slot)| {
            let client = match slot.lifecycle() {
                Lifecycle::QuakeWorld(client) => client,
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => return None,
            };
            let link = client.connection.link()?;
            (link.netchan.remote_address == from).then_some(id)
        })
    }

    /// Whether the program keeps out the client that asks for slot `id` of a game without
    /// packets (FTEBI-38.8). The console says why.
    pub(super) fn is_refused(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
    ) -> Result<bool, WorldError> {
        let version = self.server.messages.protocol.version();
        let info = self.server.builtins.engine().cvars.info();
        let userinfo = info.table(InfoTable::User(id.info_slot())).as_bytes();
        let userinfo = userinfo.to_vec();
        let mut call = self.call(progs);
        let refusal = call.program_refuses(OWN_ADDRESS, &userinfo, Some(version));
        let Some(reason) = refusal.map_err(WorldError::Frame)? else {
            return Ok(false);
        };
        self.print([reason.as_slice(), b"\n"].concat());
        Ok(true)
    }

    /// Tells the program that its level ends, once (FTEBI-38.9). A host calls this before it
    /// loads another level and before [`World::shut_down_server`].
    pub fn tell_level_ends(&mut self, progs: &Progs<'_>) {
        if !self.server.builtins.engine().server_active {
            return;
        }
        if let Err(error) = self.call(progs).program_ends() {
            self.print(format!("{}\n", error.message()));
        }
    }
}
