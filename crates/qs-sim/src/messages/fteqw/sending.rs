// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_send.c, SV_MulticastProtExt, SV_MulticastCB
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_multicast

//! Who FTEQW's server sends a message to, and how the message gets there (FTEBI-24).

use qc_builtins::engine_state::MessageDest;
use qc_progs::Game;
use qc_types::Slot;
use qc_vm::convert::float_to_int;
use qc_vm::{ErrorKind, RunError};
use qs_units::Vec3;

use super::Delivery;
use crate::builtins::{PARM0, PARM1};
use crate::clients::ClientId;
use crate::messages::{BIT_MASK, BYTE_SHIFT};
use crate::protocol::fteqw::{SVC_CGAMEPACKET, SVC_CGAMEPACKET_SIZED, SVC_TEMP_ENTITY_SIZED};
use crate::protocol::quakeworld::SVC_TEMP_ENTITY;
use crate::server::ServerCall;

/// A client this near hears a message wherever it is.
const EARSHOT: f32 = 1024.0;
/// `dimension_send` of a program that has no such global, or has 0 in it.
const FIRST_DIMENSIONS: i32 = 255;

/// Where a client hears from: FTE measures the earshot of a message from its eyes, and that of a
/// sound from its origin.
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

impl ServerCall<'_, '_, '_> {
    /// `pr_global_struct->dimension_send`.
    pub(super) fn sent_dimensions(&self) -> i32 {
        match float_to_int(self.named_global("dimension_send").as_f32()) {
            0 => FIRST_DIMENSIONS,
            sent => sent,
        }
    }

    /// The client that the program's `msg_entity` is.
    pub(super) fn message_client(&self) -> Option<ClientId> {
        self.client_of(self.edict_of(self.global("msg_entity").as_i32()))
    }

    /// The clients that `audience` is, which are in the game (FTEBI-24.1 to FTEBI-24.5).
    pub(super) fn clients_of(&self, audience: &Audience) -> Vec<ClientId> {
        let row = self.leaves_reached(audience.reach);
        let one = self.message_client();
        let ids = self.server.clients.max().ids();
        ids.filter(|id| self.is_playing(*id))
            .filter(|id| match audience.reach {
                Reach::One(followers) => {
                    one == Some(*id)
                        || followers == Followers::Too && one.is_some() && self.follows(*id) == one
                }
                Reach::All | Reach::Seen(_) | Reach::Heard(..) => {
                    let seen = self.dimension(id.edict(), "dimension_see");
                    seen & audience.dimensions != 0
                        && row
                            .as_ref()
                            .is_none_or(|row| self.is_reached(*id, audience.reach, row))
                }
            })
            .collect()
    }

    /// The client that client `id` follows as a spectator.
    fn follows(&self, id: ClientId) -> Option<ClientId> {
        self.server.clients.get(id).and_then(|slot| slot.followed())
    }

    /// The leaves that a message reaches, a bit each; `None` for a message that reaches all.
    fn leaves_reached(&self, reach: Reach) -> Option<Vec<u8>> {
        if self.is_on("sv_nopvs") {
            return None;
        }
        let vis = &self.server.messages.vis;
        match reach {
            Reach::All | Reach::One(_) => None,
            Reach::Heard(from, _) => {
                let leaf = self.open_leaf(from)?;
                vis.phs.get(leaf).cloned()
            }
            Reach::Seen(from) => vis.leaf_row(self.open_leaf(from)?),
        }
    }

    /// The leaf that `place` is in. The solid leaf, number 0, has no visibility of its own.
    fn open_leaf(&self, place: Vec3) -> Option<usize> {
        let leaf = self.server.messages.vis.point_in_leaf(place);
        leaf.filter(|leaf| *leaf > 0)
    }

    /// Whether client `id` is in one of the leaves of `row`, or hears what is near it.
    fn is_reached(&self, id: ClientId, reach: Reach, row: &[u8]) -> bool {
        let origin = self.vector(id.edict(), "origin");
        let eyes = origin + self.vector(id.edict(), "view_ofs");
        if let Reach::Heard(from, ears) = reach {
            let ear = match ears {
                Ears::Eyes => eyes,
                Ears::Origin => origin,
            };
            if (from - ear).dot(from - ear) <= EARSHOT * EARSHOT {
                return true;
            }
        }
        // A row has a bit for each leaf from number 1 on.
        let bit = self.open_leaf(eyes).map(|leaf| leaf.saturating_sub(1));
        bit.is_none_or(|bit| {
            let byte = row.get(bit >> BYTE_SHIFT).copied().unwrap_or(0);
            byte & (1 << (bit & BIT_MASK)) != 0
        })
    }

    /// `message` to the clients that `audience` is.
    pub(super) fn send_to(&mut self, audience: &Audience, message: &[u8]) -> Result<(), RunError> {
        for id in self.clients_of(audience) {
            self.send(id, audience.delivery, message)?;
        }
        Ok(())
    }

    /// `message` in the buffer that `dest` is, which more than one client is sent (FTEBI-24.8).
    pub(super) fn share(&mut self, dest: MessageDest, message: &[u8]) -> Result<(), RunError> {
        match self.game() {
            Game::QuakeWorld => return self.write_quake_world(dest, message),
            Game::Quake | Game::Hexen2 => {}
        }
        let messages = &mut self.server.messages;
        let buffer = match dest {
            MessageDest::Broadcast => &mut messages.datagram,
            MessageDest::All => &mut messages.reliable_datagram,
            MessageDest::Init => &mut messages.signon,
            MessageDest::Multicast => &mut messages.multicast,
            MessageDest::One => return Ok(()),
        };
        if !buffer.takes(message.len()) {
            let error = format!(
                "SZ_GetSpace: overflow without allowoverflow set ({})",
                buffer.max()
            );
            return Err(self.vm.run_error(ErrorKind::Fatal { message: error }));
        }
        buffer.write_bytes(message);
        // `qc-builtins` counts what is in these buffers too (NET-5.1).
        let messages = &self.server.messages;
        let counts = &mut self.server.builtins.engine_mut().buffers;
        let (count, length) = match dest {
            MessageDest::Broadcast => (&mut counts.unreliable, messages.datagram.len()),
            MessageDest::All => (&mut counts.reliable, messages.reliable_datagram.len()),
            MessageDest::Init => (&mut counts.signon, messages.signon.len()),
            MessageDest::Multicast => (&mut counts.multicast, messages.multicast.len()),
            MessageDest::One => return Ok(()),
        };
        *count = length;
        Ok(())
    }

    /// What the program has written for `multicast`, which is empty after it.
    pub(super) fn take_multicast(&mut self) -> Vec<u8> {
        self.server.builtins.engine_mut().buffers.multicast = 0;
        let messages = &mut self.server.messages;
        match self.vm.machine_view().edicts().layout().game() {
            Game::Quake | Game::Hexen2 => messages.multicast.take(),
            Game::QuakeWorld => {
                let held = messages.quake_world.multicast.data().to_vec();
                messages.quake_world.multicast.clear();
                held
            }
        }
    }

    /// `PF_multicast` (FTEBI-24.6).
    pub(super) fn multicast_fte(&mut self) -> Result<(), RunError> {
        let from = Vec3::from(self.vm.parm_vector(PARM0));
        let to = float_to_int(self.vm.parm_float(PARM1));
        let mut bytes = self.take_multicast();
        if bytes.is_empty() {
            return Ok(());
        }
        if self.is_on("sv_csqcdebug") {
            bytes = sized(bytes);
        }
        let (reach, delivery) = match Multicast::of(to, from) {
            Some(Multicast::To(reach, delivery)) => (reach, delivery),
            Some(Multicast::Kept) => {
                self.share(MessageDest::Init, &bytes)?;
                (Reach::All, Delivery::Reliable)
            }
            None => {
                let message = format!("SV_Multicast: bad to:{to}");
                return Err(self.vm.run_error(ErrorKind::Fatal { message }));
            }
        };
        let audience = Audience {
            reach,
            delivery,
            dimensions: self.sent_dimensions(),
        };
        self.send_to(&audience, &bytes)
    }

    /// Has `run` done while `msg_entity` is the entity number `n`.
    pub(super) fn with_message_entity<T>(
        &mut self,
        n: usize,
        run: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let told = self.global("msg_entity");
        self.set_global("msg_entity", Slot::from_i32(self.value_of(n)));
        let done = run(self);
        self.set_global("msg_entity", told);
        done
    }
}

/// A message to the client program with its length in it, which `sv_csqcdebug` asks for.
fn sized(mut message: Vec<u8>) -> Vec<u8> {
    let kind = match message.first() {
        Some(&SVC_CGAMEPACKET) => SVC_CGAMEPACKET_SIZED,
        Some(&SVC_TEMP_ENTITY) => SVC_TEMP_ENTITY_SIZED,
        _ => return message,
    };
    let rest = message.split_off(1);
    let length = u16::try_from(rest.len()).unwrap_or(u16::MAX);
    [&[kind], length.to_le_bytes().as_slice(), &rest].concat()
}
