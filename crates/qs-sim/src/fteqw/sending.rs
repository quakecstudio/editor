// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_MulticastProtExt, SV_MulticastCB, SV_WriteCenterPrint, SV_WriteClientdataToMessage
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_multicast

//! Who FTEQW's server sends a message to, and how the message gets there (FTEBI-24).

use std::collections::BTreeMap;

use qc_builtins::engine_state::MessageDest;
use qc_builtins::fte::FteError;
use qc_progs::Game;
use qc_vm::convert::float_to_int;
use qc_vm::{ErrorKind, RunError};
use qs_units::Vec3;

use super::map::MapCall;
use super::telling::{Prompt, PromptMove};
use crate::clients::{ClientId, ClientSlot, SlotKind};
use crate::messages::{BIT_MASK, BYTE_SHIFT, Message, Overflow};
use crate::protocol::{SVC_CENTERPRINT, SVC_TEMP_ENTITY};
use crate::server::ServerCall;

/// A client this near hears a sound wherever it is.
const EARSHOT: f32 = 1024.0;
/// `sv.nqmulticast.maxsize` and `sv.multicast.maxsize`.
const QUAKE_MULTICAST: usize = 65536;
const QUAKEWORLD_MULTICAST: usize = 2900;
/// `dimension_send` of a program that has no such global, or has 0 in it.
const FIRST_DIMENSIONS: i32 = 255;
pub(super) const SVC_CGAME_PACKET: u8 = 83;
pub(super) const SVC_CGAME_PACKET_SIZED: u8 = 90;
pub(super) const SVC_TEMP_ENTITY_SIZED: u8 = 91;

/// Where a client hears from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ears {
    Eyes,
    Origin,
}

/// Whether the spectators that follow a client are sent what it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Followers {
    Too,
    Not,
}

/// Which clients a message is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Reach {
    All,
    /// The ones that may hear a sound from a place.
    Heard(Vec3, Ears),
    /// The ones that may see a place.
    Seen(Vec3),
    /// The one that `msg_entity` is.
    One(Followers),
}

/// Whether a message may be lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Delivery {
    Reliable,
    Datagram,
}

/// A buffer that more than one client is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shared {
    /// To every client, and may be lost.
    Broadcast,
    /// To every client.
    All,
    /// To each client as it comes in.
    Init,
}

/// Which clients a message goes to, and how.
#[derive(Clone, Copy, Debug)]
pub(super) struct Audience {
    pub(super) reach: Reach,
    pub(super) delivery: Delivery,
    /// The dimensions that it is in: a client that sees none of them is not sent it.
    pub(super) dimensions: i32,
}

/// `MULTICAST_*`: what `multicast` is told to do.
#[derive(Clone, Copy, Debug)]
enum Multicast {
    To(Reach, Delivery),
    /// To the clients there are, and to each that comes in later.
    Kept,
}

impl Multicast {
    fn of(number: i32, from: Vec3) -> Option<Self> {
        use Delivery::{Datagram, Reliable};
        let heard = Reach::Heard(from, Ears::Eyes);
        Some(match number {
            0 => Self::To(Reach::All, Datagram),
            1 => Self::To(heard, Datagram),
            2 => Self::To(Reach::Seen(from), Datagram),
            3 => Self::To(Reach::All, Reliable),
            4 => Self::To(heard, Reliable),
            5 => Self::To(Reach::Seen(from), Reliable),
            6 => Self::To(Reach::One(Followers::Too), Datagram),
            7 => Self::To(Reach::One(Followers::Too), Reliable),
            8 => Self::Kept,
            9 => Self::To(Reach::One(Followers::Not), Datagram),
            10 => Self::To(Reach::One(Followers::Not), Reliable),
            _ => return None,
        })
    }
}

/// What the server has for its clients beside the messages that id's has.
#[derive(Clone, Debug, Default)]
pub(crate) struct Outbox {
    /// `client->datagram` of the clients of Quake and Hexen II, whose own server has none.
    datagrams: BTreeMap<ClientId, Message>,
    /// What the program has written for `multicast`.
    pub(super) multicast: Option<Message>,
    /// `client->centerprintstring`: the text to show each client, which is sent with its next
    /// message, so of several in a frame only the last arrives.
    pub(super) centres: BTreeMap<ClientId, Vec<u8>>,
    /// `csqcmsgbuffer`: what `SendEntity` tells a client program, while it runs.
    pub(super) entity: Option<Vec<u8>>,
    /// What each client is asked.
    pub(super) prompts: BTreeMap<ClientId, Prompt>,
    pub(super) moves: BTreeMap<ClientId, PromptMove>,
    /// The byte that the program wrote last to one client, which may be a command.
    pub(super) command: Option<i32>,
    /// `sv.skipbprintclient`: the client whose `ClientConnect` runs, which is told nothing that
    /// everyone is.
    pub(super) entering: Option<ClientId>,
}

impl ServerCall<'_, '_, '_> {
    /// An empty message of up to `max` bytes in the server's protocol.
    pub(super) fn new_message(&self, max: usize, overflow: Overflow) -> Message {
        Message::new(max, overflow).with_protocol(self.server.messages.protocol)
    }

    /// A message that `write` writes.
    pub(super) fn message_of(&self, write: impl FnOnce(&mut Message)) -> Vec<u8> {
        let mut message = self.new_message(QUAKE_MULTICAST, Overflow::Fatal);
        write(&mut message);
        message.take()
    }

    /// `pr_global_struct->dimension_send`.
    pub(super) fn sent_dimensions(&self) -> i32 {
        let sent = self.named_global("dimension_send");
        match sent.map_or(0, |sent| float_to_int(sent.as_f32())) {
            0 => FIRST_DIMENSIONS,
            sent => sent,
        }
    }

    /// Whether a real client is in slot `id` and plays.
    pub(super) fn is_playing(&self, id: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        slot.is_some_and(|slot| slot.is_spawned() && slot.kind == SlotKind::Local)
    }

    /// Whether the client `id` is a spectator that follows client `other`.
    pub(super) fn follows(&self, id: ClientId, other: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        slot.is_some_and(|slot| slot.followed() == Some(other))
    }

    /// The client that the program's `msg_entity` is.
    pub(super) fn message_client(&self) -> Option<ClientId> {
        let n = self.edict_of(self.global("msg_entity").as_i32());
        ClientId::of_edict(n).filter(|id| self.server.clients.get(*id).is_some())
    }

    /// The clients that `audience` is (FTEBI-24.2 to FTEBI-24.5).
    pub(super) fn clients_of(&self, audience: &Audience) -> Vec<ClientId> {
        let vis = &self.server.messages.vis;
        let is_blind = self.is_on("sv_nopvs");
        // A place in the solid leaf is in no cluster.
        let leaf_of = |place| vis.point_in_leaf(place).filter(|leaf| *leaf > 0);
        let row = match audience.reach {
            _ if is_blind => None,
            Reach::All | Reach::One(_) => None,
            Reach::Heard(from, _) => leaf_of(from).and_then(|leaf| vis.phs_row(leaf)),
            Reach::Seen(from) => leaf_of(from).and_then(|leaf| vis.leaf_row(leaf)),
        };
        let one = self.message_client();
        let may_get = |id: &ClientId| {
            if let Reach::One(followers) = audience.reach {
                return one == Some(*id)
                    || followers == Followers::Too
                        && one.is_some_and(|one| self.follows(*id, one));
            }
            let n = id.edict();
            if self.dimension(n, "dimension_see") & audience.dimensions == 0 {
                return false;
            }
            let Some(row) = &row else {
                return true;
            };
            let origin = self.vector(n, "origin");
            let eyes = origin + self.vector(n, "view_ofs");
            if let Reach::Heard(from, ears) = audience.reach {
                let ear = match ears {
                    Ears::Eyes => eyes,
                    Ears::Origin => origin,
                };
                if (from - ear).dot(from - ear) <= EARSHOT * EARSHOT {
                    return true;
                }
            }
            let cluster = leaf_of(eyes).map(|leaf| leaf.saturating_sub(1));
            cluster.is_none_or(|cluster| {
                let byte = row.get(cluster >> BYTE_SHIFT).copied().unwrap_or(0);
                byte & (1 << (cluster & BIT_MASK)) != 0
            })
        };
        let ids = self.server.clients.max().ids();
        ids.filter(|id| self.is_playing(*id))
            .filter(may_get)
            .collect()
    }

    /// `message` to the clients that `audience` is.
    pub(super) fn send_to(&mut self, audience: Audience, message: &[u8]) -> Result<(), RunError> {
        for id in self.clients_of(&audience) {
            self.send(id, audience.delivery, message)?;
        }
        Ok(())
    }

    /// `message` to client `id`.
    pub(super) fn send(
        &mut self,
        id: ClientId,
        delivery: Delivery,
        message: &[u8],
    ) -> Result<(), RunError> {
        match (self.game(), delivery) {
            (Game::QuakeWorld, Delivery::Reliable) => {
                self.reliable_block(id, message.len(), message)
            }
            (Game::QuakeWorld, Delivery::Datagram) => self.quake_world_datagram(id, message),
            (Game::Quake | Game::Hexen2, Delivery::Reliable) => {
                if let Some(slot) = self.server.clients.get_mut(id) {
                    slot.message.write_bytes(message);
                }
                Ok(())
            }
            (Game::Quake | Game::Hexen2, Delivery::Datagram) => {
                let empty =
                    self.new_message(self.server.messages.datagram.max(), Overflow::Allowed);
                let datagrams = &mut self.server.fteqw.outbox.datagrams;
                datagrams.entry(id).or_insert(empty).write_bytes(message);
                Ok(())
            }
        }
    }

    /// `message` in one of the buffers that more than one client is sent.
    pub(super) fn share(&mut self, buffer: Shared, message: &[u8]) -> Result<(), RunError> {
        match self.game() {
            Game::Quake | Game::Hexen2 => {
                let messages = &mut self.server.messages;
                let buffer = match buffer {
                    Shared::Broadcast => &mut messages.datagram,
                    Shared::All => &mut messages.reliable_datagram,
                    Shared::Init => &mut messages.signon,
                };
                buffer.write_bytes(message);
                Ok(())
            }
            Game::QuakeWorld => {
                let dest = match buffer {
                    Shared::Broadcast => MessageDest::Broadcast,
                    Shared::All => MessageDest::All,
                    Shared::Init => MessageDest::Init,
                };
                self.write_quake_world(dest, message)
            }
        }
    }

    /// What client `id` of Quake or Hexen II has been sent since its last datagram.
    pub(crate) fn take_fteqw_datagram(&mut self, id: ClientId) -> Vec<u8> {
        let datagram = self.server.fteqw.outbox.datagrams.remove(&id);
        datagram.map_or_default(|mut datagram| datagram.take())
    }

    /// The part of `SV_WriteClientdataToMessage` that sends each client the text it is to show in
    /// the middle of its screen (FTEBI-25.5).
    pub(crate) fn tell_centres(&mut self) -> Result<(), RunError> {
        self.show_prompts();
        self.tell_brushes()?;
        self.tell_statics()?;
        self.follow_players()?;
        let centres = core::mem::take(&mut self.server.fteqw.outbox.centres);
        for (id, text) in centres {
            if !self.is_playing(id) {
                continue;
            }
            if self.is_backed_up(id) {
                self.server.fteqw.outbox.centres.insert(id, text);
                continue;
            }
            let message = self.message_of(|message| {
                message.write_byte(SVC_CENTERPRINT);
                message.write_string(&text);
            });
            self.send(id, Delivery::Reliable, &message)?;
        }
        Ok(())
    }

    /// Whether client `id` has reliable messages that wait for room: `num_backbuf` is above 0.
    pub(super) fn is_backed_up(&self, id: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        slot.is_some_and(ClientSlot::is_backed_up)
    }

    /// Whether client `id`'s reliable message is less than half full.
    pub(super) fn has_reliable_room(&self, id: ClientId) -> bool {
        let slot = self.server.clients.get(id);
        slot.is_some_and(ClientSlot::has_reliable_room)
    }
}

impl MapCall<'_, '_, '_> {
    /// Adds what a program writes for `multicast`.
    pub(super) fn gather(&mut self, bytes: &[u8]) -> Result<(), RunError> {
        let world = self.world();
        let max = match world.game() {
            Game::Quake | Game::Hexen2 => QUAKE_MULTICAST,
            Game::QuakeWorld => QUAKEWORLD_MULTICAST,
        };
        let empty = world.new_message(max, Overflow::Fatal);
        let gathered = self.server.fteqw.outbox.multicast.get_or_insert(empty);
        if gathered.len().saturating_add(bytes.len()) > max {
            return Err(self.world().vm.run_error(ErrorKind::Fatal {
                message: format!("SZ_GetSpace: overflow without allowoverflow set ({max})"),
            }));
        }
        gathered.write_bytes(bytes);
        Ok(())
    }

    /// `PF_multicast` (FTEBI-24.6).
    pub(super) fn multicast(&mut self) -> Result<(), RunError> {
        let from = self.point(0)?;
        let to = float_to_int(self.number_of(1)?);
        let gathered = self.server.fteqw.outbox.multicast.take();
        let Some(bytes) = gathered
            .map(|mut message| message.take())
            .filter(|bytes| !bytes.is_empty())
        else {
            return Ok(());
        };
        let mut world = self.world();
        let bytes = if world.is_on("sv_csqcdebug") {
            sized(bytes)
        } else {
            bytes
        };
        let (reach, delivery) = match Multicast::of(to, from) {
            Some(Multicast::To(reach, delivery)) => (reach, delivery),
            Some(Multicast::Kept) => {
                world.share(Shared::Init, &bytes)?;
                (Reach::All, Delivery::Reliable)
            }
            None => {
                let error = FteError::BadMulticast(to);
                return Err(world.vm.run_error(ErrorKind::Fatal {
                    message: error.to_string(),
                }));
            }
        };
        let audience = Audience {
            reach,
            delivery,
            dimensions: world.sent_dimensions(),
        };
        world.send_to(audience, &bytes)
    }
}

/// A message to the client program with its length in it, which `sv_csqcdebug` asks for.
fn sized(mut message: Vec<u8>) -> Vec<u8> {
    let kind = match message.first() {
        Some(&SVC_CGAME_PACKET) => SVC_CGAME_PACKET_SIZED,
        Some(&kind) if i32::from(kind) == SVC_TEMP_ENTITY => SVC_TEMP_ENTITY_SIZED,
        _ => return message,
    };
    let rest = message.split_off(1);
    let length = u16::try_from(rest.len()).unwrap_or(u16::MAX);
    let mut told = vec![kind];
    told.extend(length.to_le_bytes());
    told.extend(rest);
    told
}

#[cfg(test)]
mod tests;
