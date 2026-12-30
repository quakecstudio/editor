// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_StartSound
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_precache_sound_Internal

//! Names that a program adds to the precache lists after the level has started (FTEBI-23).

use qc_builtins::engine_state::{MessageDest, Precache};
use qc_progs::Game;
use qc_vm::RunError;

use crate::server::ServerCall;

/// `svcfte_precache`.
const SVC_PRECACHE: u8 = 77;
/// `PC_SOUND`: the number after it is a sound's.
const PRECACHE_SOUND: u16 = 0x8000;

impl ServerCall<'_, '_, '_> {
    /// Adds the sound that starts to the list, with a warning, when no one has yet (FTEBI-23.1).
    pub(crate) fn precache_started(&mut self, sample: &[u8]) -> Result<(), RunError> {
        let name = String::from_utf8_lossy(sample).into_owned();
        let engine = self.server.builtins.engine();
        if name.is_empty() || engine.precache_index(Precache::Sound, &name).is_some() {
            return Ok(());
        }
        // A full list plays nothing.
        if self
            .server
            .builtins
            .engine_mut()
            .precache(Precache::Sound, &name)
            .is_err()
        {
            return Ok(());
        }
        self.con_printf(
            &[
                b"WARNING: SV_StartSound: sound ".as_slice(),
                sample,
                b" not precached\n",
            ]
            .concat(),
        )?;
        self.tell_of_precache(Precache::Sound, &name)
    }

    /// Tells the clients of the name just added to list `kind`. A client that has not come in yet
    /// reads it in the lists.
    fn tell_of_precache(&mut self, kind: Precache, name: &str) -> Result<(), RunError> {
        let engine = self.server.builtins.engine();
        let Some(number) = engine
            .server_active
            .then(|| engine.precache_index(kind, name))
            .flatten()
            .and_then(|number| u16::try_from(number).ok())
        else {
            return Ok(());
        };
        let number = match kind {
            Precache::Model => number,
            Precache::Sound => number | PRECACHE_SOUND,
        };
        let mut message = vec![SVC_PRECACHE];
        message.extend_from_slice(&number.to_le_bytes());
        message.extend_from_slice(name.as_bytes());
        message.push(0);
        self.tell_all(&message)
    }

    /// `message` to every client, reliably.
    pub(super) fn tell_all(&mut self, message: &[u8]) -> Result<(), RunError> {
        match self.game() {
            Game::Quake | Game::Hexen2 => {
                self.server.messages.reliable_datagram.write_bytes(message);
                Ok(())
            }
            Game::QuakeWorld => self.write_quake_world(MessageDest::All, message),
        }
    }
}
