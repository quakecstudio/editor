// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_main.c, SV_InfoChanged
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_SendUserinfoChange, SV_SyncInfoBuf, SV_UpdateToReliableMessages

//! How FTE's server tells the clients of a key that changed in its own info string or in a
//! client's (FTEBI-34.10), and of the eyes that they look through (FTENET-6.2).

use qc_builtins::fte::{Escapes, quoted};
use qc_builtins::info::InfoTable;
use qc_progs::Game;
use qc_vm::RunError;

use super::Delivery;
use super::waiting::Subject;
use crate::clients::{ClientId, is_large};
use crate::protocol::quakeworld::{SVC_SERVERINFO, SVC_SETINFO};
use crate::protocol::{SVC_SETVIEW, SVC_STUFFTEXT, SVC_UPDATECOLORS, SVC_UPDATENAME};
use crate::server::ServerCall;

/// `sizeof(quotedval)`.
const QUOTED: usize = 8192;

impl ServerCall<'_, '_, '_> {
    /// `SV_InfoChanged`: has every client told of the keys that have changed. Other engines tell
    /// each change as it is made.
    pub(super) fn note_changed_keys(&mut self) {
        let cvars = &mut self.server.builtins.engine_mut().cvars;
        let changes = cvars.info_mut().take_changes();
        if !self.is_ftes() {
            return;
        }
        for (table, key) in changes {
            let is_public = match table {
                InfoTable::Server => true,
                // A key that starts so is between a client and its server.
                InfoTable::User(_) => !key.starts_with(b"_"),
                InfoTable::Local | InfoTable::Connecting => false,
            };
            if is_public {
                self.tell_all_of(&Subject::Info(table, key));
            }
        }
    }

    /// The message that tells a client of key `key`. There is none for one that QuakeWorld's
    /// messages cannot carry.
    pub(super) fn key_message(&self, table: InfoTable, key: &[u8]) -> Option<Vec<u8>> {
        let value = self.info_blob(table, key).unwrap_or_default();
        if is_large(key) || is_large(&value) {
            return None;
        }
        let about = match table {
            InfoTable::Server => None,
            InfoTable::User(slot) => Some(ClientId::new(slot.get())?),
            InfoTable::Local | InfoTable::Connecting => return None,
        };
        Some(match (self.game(), about) {
            (Game::QuakeWorld, None) => self.message_of(|message| {
                message.write_byte(SVC_SERVERINFO.into());
                message.write_string(key);
                message.write_string(&value);
            }),
            (Game::QuakeWorld, Some(about)) => self.message_of(|message| {
                message.write_byte(SVC_SETINFO.into());
                message.write_byte(about.byte());
                message.write_string(key);
                message.write_string(&value);
            }),
            (Game::Quake | Game::Hexen2, None) => {
                let text = [b"//svi \"".as_slice(), key, b"\" \"", &value, b"\"\n"].concat();
                self.message_of(|message| {
                    message.write_byte(SVC_STUFFTEXT);
                    message.write_string(&text);
                })
            }
            (Game::Quake | Game::Hexen2, Some(about)) => self.quake_key_message(about, key, &value),
        })
    }

    /// A key of a client's as NetQuake's clients are told of it: by id's own message when there is
    /// one, and by a text of FTE's.
    fn quake_key_message(&self, about: ClientId, key: &[u8], value: &[u8]) -> Vec<u8> {
        let slot = self.server.clients.get(about);
        let word = |text| quoted(text, QUOTED, Escapes::None);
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
                    message.write_byte(about.byte());
                    message.write_string(value);
                }
                b"topcolor" | b"bottomcolor" => {
                    message.write_byte(SVC_UPDATECOLORS);
                    message.write_byte(about.byte());
                    message.write_byte(slot.map_or(0, |slot| slot.colors));
                }
                _ => {}
            }
            message.write_byte(SVC_STUFFTEXT);
            message.write_string(&text);
        })
    }

    /// `clientcamera`, the entity whose eyes client `id` is to look through.
    pub(crate) fn follow_camera(&mut self, id: ClientId) -> Result<(), RunError> {
        let own = id.edict();
        let camera = match self.progs_raw(own, "clientcamera") {
            0 => return Ok(()),
            camera => self.edict_of(camera),
        };
        let Some(slot) = self.server.clients.get_mut(id) else {
            return Ok(());
        };
        if slot.fte.camera.unwrap_or(own) == camera {
            return Ok(());
        }
        slot.fte.camera = Some(camera).filter(|camera| *camera != own);
        if !slot.is_told() {
            return Ok(());
        }
        let message = self.message_of(|message| {
            message.write_byte(SVC_SETVIEW);
            message.write_short(i32::try_from(camera).unwrap_or(0));
        });
        self.send(id, Delivery::Reliable, &message)
    }
}
