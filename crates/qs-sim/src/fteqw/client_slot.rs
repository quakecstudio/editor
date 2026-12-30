// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_infokey_Internal

//! What FTEQW's builtins ask of a client's slot, whose server keeps something else in each game.

use crate::clients::{ClientId, ClientSlot, Lifecycle, Link};

/// A whole of which a part is a number of hundredths.
const PERCENT: usize = 100;

impl ClientSlot {
    /// `spec_track`: the client that a spectator follows. Only QuakeWorld has spectators.
    pub(super) fn followed(&self) -> Option<ClientId> {
        match self.lifecycle() {
            Lifecycle::QuakeWorld(client) => client.spec_track,
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
        }
    }

    /// `num_backbuf` above 0: whether reliable messages wait for room. The other games' servers
    /// drop such a client.
    pub(super) fn is_backed_up(&self) -> bool {
        match self.lifecycle() {
            Lifecycle::QuakeWorld(client) => {
                client.connection.link().is_some_and(Link::is_backed_up)
            }
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => false,
        }
    }

    /// Whether the reliable message for the client is less than half full.
    pub(super) fn has_reliable_room(&self) -> bool {
        let (used, most) = match self.lifecycle() {
            Lifecycle::QuakeWorld(client) => match client.connection.link() {
                Some(link) => (link.netchan.message.len(), link.netchan.message.max()),
                None => (0, 0),
            },
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => (self.message.len(), self.message.max()),
        };
        used < most.div_euclid(2)
    }

    /// `messagelevel`: the lowest level of the prints that the client wants.
    pub(super) fn message_level(&self) -> i32 {
        match self.lifecycle() {
            Lifecycle::QuakeWorld(client) => client.message_level,
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => 0,
        }
    }

    /// `userid` of a client in slot `id`, which NetQuake's clients are known by themselves.
    pub(super) fn userid(&self, id: ClientId) -> i32 {
        match self.lifecycle() {
            Lifecycle::QuakeWorld(client) => client.userid,
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => i32::try_from(id.edict()).unwrap_or(0),
        }
    }

    /// How many hundredths the client has of the file that it downloads.
    pub(super) fn percent_downloaded(&self) -> Option<usize> {
        match self.lifecycle() {
            Lifecycle::QuakeWorld(client) => {
                let download = client.download.as_ref()?;
                let done = download.count.saturating_mul(PERCENT);
                Some(done.checked_div(download.file.len()).unwrap_or(0))
            }
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
        }
    }

    /// The buttons that the client holds.
    pub(super) fn held_buttons(&self) -> u8 {
        match self.lifecycle() {
            Lifecycle::QuakeWorld(client) => client.oldbuttons,
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => self.cmd.buttons,
        }
    }
}
