// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_ccmds.c, SV_Map_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_init.c, SV_SaveSpawnparms, SV_SpawnServer
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_send.c, SV_SendMessagesToAll

//! QuakeWorld's level change (`docs/spec/quakeworld.md`, QW-22): `map` keeps the server's
//! clients, `svs.clients`, which sign on to the next level over the links they have.

use std::collections::BTreeMap;

use qc_builtins::info::InfoString;
use qc_progs::{Game, Progs};
use qc_types::Slot;

use super::{World, WorldError};
use crate::builtins::SimCall;
use crate::clients::{ClientId, ClientSlot, Lifecycle, NUM_SPAWN_PARMS};
use crate::console::Flow;
use crate::host_commands::Words;
use crate::world::{HostCommand, LocalConsole, SpawnParms};

/// What a QuakeWorld server keeps over a level change besides the parms (QW-22.4): every
/// slot of `svs.clients`, and what the world's own clients keep of their own, as id's client
/// goes on over the change.
/// What a server keeps over a level change besides the parms, by its game.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum KeptLevel {
    /// Quake's keeps nothing more (PHYS-10.4).
    Quake,
    /// QuakeWorld's keeps its clients (QW-22.4), until the next level takes them.
    QuakeWorld(Option<Box<KeptClients>>),
    /// Hexen II's keeps its levels apart from the parms (H2-16.7).
    Hexen2,
}

impl KeptLevel {
    /// QuakeWorld's kept clients, taken for the next level; nothing for another game's.
    pub(crate) fn take_quake_world(&mut self) -> Option<Box<KeptClients>> {
        match self {
            Self::QuakeWorld(kept) => kept.take(),
            Self::Quake | Self::Hexen2 => None,
        }
    }
}

impl From<Game> for KeptLevel {
    /// The game's kept state, before any level has kept clients.
    fn from(game: Game) -> Self {
        match game {
            Game::Quake => Self::Quake,
            Game::QuakeWorld => Self::QuakeWorld(None),
            Game::Hexen2 => Self::Hexen2,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct KeptClients {
    slots: Vec<ClientSlot>,
    local_userinfo: BTreeMap<ClientId, InfoString>,
    local_consoles: BTreeMap<ClientId, LocalConsole>,
}

/// Whether the level tells the clients it kept to sign on again once it has spawned
/// (QW-22.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Reconnect {
    /// A new server, or the word sent.
    #[default]
    NotDue,
    /// The level kept the last one's clients and has not spawned yet.
    Due,
}

impl World {
    /// QuakeWorld's `map`, `SV_Map_f` (QW-22.1, QW-22.2): with no level or more than one word,
    /// its usage; a level whose `maps/<level>.bsp` is not on the search path, "`Can't find
    /// %s`"; else every client is told `changing` and sent it, and the host loads the level.
    pub(crate) fn map_quake_world(&mut self, progs: &Progs<'_>, words: &Words) -> Flow {
        let [_, level] = words.argv.as_slice() else {
            self.print("map <levelname> : continue game on a new level\n");
            return Flow::Next;
        };
        let level = String::from_utf8_lossy(level).into_owned();
        // "check to make sure the level exists"
        let expanded = format!("maps/{level}.bsp");
        if (self.builtins.files)(&expanded).is_none() {
            self.print(format!("Can't find {expanded}\n"));
            return Flow::Next;
        }
        let changing = SimCall::frame(&mut self.machine, progs, &mut self.builtins)
            .broadcast_command(b"changing\n")
            .map_err(WorldError::Frame)
            .and_then(|()| self.send_messages_to_all(progs));
        if let Err(WorldError::Frame(error)) = changing {
            self.print(format!("{}\n", error.message()));
            return Flow::Next;
        }
        Flow::Host(HostCommand::Map(level))
    }

    /// `SV_SendMessagesToAll` (QW-22.2): every slot not free marked to be sent, `if
    /// (c->state) c->send_message = true;`, then `SV_SendClientMessages`.
    fn send_messages_to_all(&mut self, progs: &Progs<'_>) -> Result<(), WorldError> {
        for id in self.maxplayers().ids() {
            if let Some(link) = self.link_mut(id) {
                link.send_message = true;
            }
        }
        self.send_client_messages(progs)
    }

    /// QuakeWorld's `SV_SaveSpawnparms` (QW-22.3): `serverflags`, then each spawned client
    /// "needs to reconnect", `cs_connected`, and with `self` its edict `SetChangeParms` gives
    /// its `spawn_parms`; with every slot, which `svs` keeps (QW-22.4).
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when `SetChangeParms` fails.
    pub(crate) fn save_spawn_parms_quake_world(
        &mut self,
        progs: &Progs<'_>,
    ) -> Result<SpawnParms, WorldError> {
        let ids: Vec<ClientId> = self.maxplayers().ids().collect();
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        let serverflags = call.global("serverflags");
        let mut clients = Vec::with_capacity(ids.len());
        for id in ids {
            // `if (host_client->state != cs_spawned) continue;`
            let Some(state) = call
                .sim
                .messages
                .clients
                .get_mut(id)
                .and_then(|slot| match slot.lifecycle_mut() {
                    Lifecycle::QuakeWorld(client) => Some(&mut **client),
                    Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
                })
                .filter(|state| state.connection.is_spawned())
            else {
                clients.push(None);
                continue;
            };
            state.connection.reconnect();
            let value = call.value_of(id.edict());
            call.set_global("self", Slot::from_i32(value));
            let change = call.global("SetChangeParms").as_i32();
            call.run(change).map_err(WorldError::Frame)?;
            let parms: [Slot; NUM_SPAWN_PARMS] =
                core::array::from_fn(|n| call.global(&format!("parm{}", n.saturating_add(1))));
            if let Some(slot) = call.sim.messages.clients.get_mut(id) {
                slot.spawn_parms = parms;
            }
            clients.push(Some(parms));
        }
        let kept = KeptClients {
            slots: self.builtins.messages.clients.kept(),
            local_userinfo: self.local_userinfo.clone(),
            local_consoles: self.local_consoles.clone(),
        };
        Ok(SpawnParms {
            serverflags,
            clients,
            kept: KeptLevel::QuakeWorld(Some(Box::new(kept))),
        })
    }

    /// The clients the last level kept, in their slots (QW-22.4), each active one marked so
    /// for the builtins, and told to sign on again once this level has spawned (QW-22.5).
    pub(in crate::world) fn keep_clients(&mut self, kept: KeptClients) {
        let KeptClients {
            slots,
            local_userinfo,
            local_consoles,
        } = kept;
        self.builtins.messages.clients.keep(slots);
        let active = self.builtins.messages.clients.active();
        self.builtins.mock.engine_mut().clients_active = active;
        self.local_userinfo = local_userinfo;
        self.local_consoles = local_consoles;
        self.reconnect = Reconnect::Due;
    }

    /// Whether slot `id` holds a client the last level kept, or one connected since: in use
    /// and not a zombie (QW-22.4).
    #[must_use]
    pub fn is_client_active(&self, id: ClientId) -> bool {
        self.builtins.messages.clients.is_active(id)
    }
}

#[cfg(test)]
mod tests;
