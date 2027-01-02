// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_UpdateToReliableMessages, SV_SendClientMessages, SV_CleanupEnts, SV_ModelIndex

//! The messages the server sends its clients (NET-1 to NET-5). A client gets two kinds:
//!
//! - a reliable message, for what it must not miss, such as a print or a change of score;
//! - a datagram each frame, for what the next frame replaces, such as where the entities are.
//!
//! [`ServerCall::send_client_messages`] sends both at the end of each server frame. What is in them
//! is written by the modules below: `signon` as a client enters, `datagram` each frame, and
//! `builtins` when the game's code sends something itself. `quakeworld` and `hexen2` write what those
//! games send differently.

use std::borrow::Cow;

use qc_builtins::FatalError;
use qc_builtins::engine_state::{MessageDest, PlayedProtocol, PlayedServer, Precache};
use qc_progs::{Game, GameProfile};
use qc_types::Slot;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{Builtins as _, ErrorKind, RunError};
use qs_bsp::Bsp;
use qs_units::Vec3;

use crate::HALF;
use crate::clients::{ClientSlot, SlotKind};
use crate::protocol::{EntAlpha, EntScale, Protocol, ProtocolVersion, SVC_UPDATEFRAGS};
use crate::server::ServerCall;

mod builtins;
mod datagram;
mod fteqw;
pub(crate) mod hexen2;
mod message;
mod pvs;
mod quakeworld;
mod signon;

pub(crate) use builtins::SoundStart;
pub(crate) use fteqw::{FteClient, FteLevel, MoveUse, split_block, split_saved};
pub use fteqw::{ToldEntities, Viewer};
pub(crate) use hexen2::Inventory;
pub use message::{Message, Overflow};
#[cfg(test)]
pub(crate) use pvs::Pvs;
pub(crate) use pvs::Vis;
pub(crate) use quakeworld::{Delivery, EntityState, PRINT_HIGH, Redirect, RedirectTo};
use signon::Baseline;

/// `MAX_DATAGRAM`: the unreliable and reliable datagrams' size (NET-1.2).
pub const NET_MAX_DATAGRAM: usize = 1024;
/// `MAX_MSGLEN`: a client's reliable message's size (NET-1.2).
pub const NET_MAX_MSGLEN: usize = 8000;
/// The signon buffer's size (NET-1.2).
pub const NET_SIGNON_SIZE: usize = 8192;
/// `VERSION` as `%4.2f` prints it (NET-2.2).
pub const NET_VERSION: &str = "1.09";
/// `GAME_COOP` (NET-2.2).
pub const NET_GAME_COOP: i32 = 0;
/// `GAME_DEATHMATCH` (NET-2.2).
pub const NET_GAME_DEATHMATCH: i32 = 1;
/// How far from a node's plane the fat PVS walk visits both sides (NET-3.1).
pub const NET_FAT_PVS_DISTANCE: f32 = 8.0;
/// The datagram bytes an entity update needs (NET-3.2).
pub const NET_PACKET_SLACK: usize = 16;
/// `MAX_FORWARD`: the traces `SV_SetIdealPitch` makes (NET-4.2).
pub const NET_MAX_FORWARD: usize = 6;
/// `MAX_LIGHTSTYLES`, the styles the spawn message lists (NET-2.4).
const MAX_LIGHTSTYLES: usize = 64;
/// A leaf's byte in a PVS row, `leaf >> 3`, and its bit, `1 << (leaf & 7)` (NET-3.2).
pub(crate) const BYTE_SHIFT: usize = 3;
pub(crate) const BIT_MASK: usize = 7;
/// `sound`'s and `ambientsound`'s volume, `volume * 255`, and attenuation, `attenuation * 64`
/// (BUILTIN-12.3, BUILTIN-12.4).
const VOLUME_SCALE: f32 = 255.0;
const ATTENUATION_SCALE: f32 = 64.0;
/// How far a sound's entity is shifted above its channel, `(ent << 3) | channel`
/// (BUILTIN-12.3).
const SOUND_CHANNEL_SHIFT: i32 = 3;
/// The `Write*` builtins by number (BUILTIN-13.2).
pub(crate) const WRITE_BYTE: u32 = 52;
const WRITE_CHAR: u32 = 53;
const WRITE_SHORT: u32 = 54;
const WRITE_LONG: u32 = 55;
const WRITE_COORD: u32 = 56;
const WRITE_ANGLE: u32 = 57;
const WRITE_STRING: u32 = 58;
pub(crate) const WRITE_ENTITY: u32 = 59;
/// `SV_WriteEntitiesToClient`: an origin within a tenth of a unit of the baseline is not sent
/// (NET-3.3).
const ORIGIN_TOLERANCE: f64 = 0.1;
/// From entity 256 the number is a short, and from bit 8 the update bits take a second byte
/// (NET-3.3).
const LONG_ENTITY: usize = 256;
const SERVERFLAGS_SHIFT: i32 = 28;
const ITEM_BITS: i32 = 32;
/// `DEFAULT_VIEWHEIGHT` (NET-4.4).
pub const DEFAULT_VIEWHEIGHT: f32 = 22.0;
/// `EF_MUZZLEFLASH` (NET-1.6).
const EF_MUZZLEFLASH: i32 = 2;

/// Which game the server runs, which changes how the weapon is sent (NET-4.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GameKind {
    /// Standard Quake: the weapon's item bits.
    #[default]
    Standard,
    /// `-rogue` or `-hipnotic`: the weapon's bit number.
    MissionPack,
}

/// The server's message state: the three shared buffers, the client slots, the baselines
/// and the fat PVS data (NET-1.2).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ServerMessages {
    pub(crate) datagram: Message,
    pub(crate) reliable_datagram: Message,
    pub(crate) signon: Message,
    /// vkQuake's `sv.multicast`, which `multicast` sends (BUILTIN-18.48).
    pub(crate) multicast: Message,
    /// QuakeWorld's own buffers (QW-3.10).
    pub(crate) quake_world: quakeworld::QuakeWorldBuffers,
    pub(crate) baselines: Vec<Baseline>,
    pub(crate) vis: Vis,
    /// `standard_quake`: not `-rogue` or `-hipnotic` (NET-4.4).
    pub(crate) game: GameKind,
    /// The progs' two CRCs: the header's names its release, the file's the serverinfo prints.
    pub(crate) crc: ProgsCrc,
    /// `sv.protocol` and `sv.protocolflags` (NET-6.1).
    pub(crate) protocol: Protocol,
    /// The sizes of the server's buffers (NET-6.1, FTEBI-2.3).
    sizes: BufferSizes,
    /// Each edict's `ent->alpha`, QuakeSpasm's byte beside the fields, by edict number
    /// (NET-6.8); an edict past the end is `ENTALPHA_DEFAULT`.
    pub(crate) alphas: Vec<EntAlpha>,
    /// Each edict's last think and whether its next think's time is sent, QuakeSpasm's
    /// `oldthinktime`, `oldframe` and `sendinterval` (NET-6.9).
    thinks: Vec<ThinkMark>,
    send_intervals: Vec<ThinkInterval>,
    /// What this frame gave QuakeSpasm's developer statistics (VIEW-7.11).
    pub(crate) counts: ServerCounts,
    /// What a Hexen II server keeps beside these (H2-13).
    pub(crate) hexen2: hexen2::Hexen2Server,
    pub(crate) listeners: Listeners,
}

/// Whether the local clients are sent their datagrams.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Listeners {
    /// They are, as in id's engine.
    #[default]
    Here,
    /// They are not: no one plays this copy of the game (NAV-3.6).
    Gone,
}

/// A progs' two CRCs, which the engine keeps apart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProgsCrc {
    /// `progs->crc`, the header's, which names the system definitions the progs was compiled
    /// against: Hexen II tests it against `PROGS_V112_CRC` (H2-1.1, H2-17.5).
    pub(crate) header: i32,
    /// `pr_crc`, the CRC of the whole file (PROGS-6.1), which the serverinfo prints (PROGS-6.2).
    pub(crate) file: u16,
}

/// What one server frame gives QuakeSpasm's developer statistics, `dev_stats` (VIEW-7.11).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerCounts {
    /// The edicts not free once the physics ran, `Host_ServerFrame`'s `active`; `None` when no
    /// server frame ran.
    pub edicts: Option<i32>,
    /// `sv.max_edicts`.
    pub max_edicts: i32,
    /// Each datagram `SV_SendClientDatagram` wrote, in the order sent.
    pub packets: Vec<PacketSize>,
}

/// A datagram's size once `SV_WriteEntitiesToClient` wrote its entities, `msg->cursize`, and
/// its largest size, `msg->maxsize` (VIEW-7.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PacketSize {
    /// `msg->cursize`.
    pub size: i32,
    /// `msg->maxsize`.
    pub max: i32,
}

impl ServerMessages {
    pub(crate) fn new(bsp: &Bsp<'_>, crc: ProgsCrc, game: qc_progs::Game) -> Self {
        Self {
            datagram: Message::new(NET_MAX_DATAGRAM, Overflow::Fatal),
            reliable_datagram: Message::new(NET_MAX_DATAGRAM, Overflow::Fatal),
            signon: Message::new(NET_SIGNON_SIZE, Overflow::Fatal),
            multicast: Message::new(NET_MAX_DATAGRAM, Overflow::Fatal),
            quake_world: quakeworld::QuakeWorldBuffers::default(),
            baselines: Vec::new(),
            vis: Vis::new(bsp, game),
            game: GameKind::Standard,
            crc,
            protocol: Protocol::NETQUAKE,
            sizes: BufferSizes::of(Protocol::NETQUAKE),
            alphas: Vec::new(),
            thinks: Vec::new(),
            send_intervals: Vec::new(),
            counts: ServerCounts::default(),
            hexen2: hexen2::Hexen2Server::default(),
            listeners: Listeners::Here,
        }
    }

    /// Edict `n`'s last think (NET-6.9).
    pub(crate) fn think(&self, n: usize) -> ThinkMark {
        self.thinks.get(n).copied().unwrap_or_default()
    }

    /// Keeps edict `n`'s last think (NET-6.9).
    pub(crate) fn set_think(&mut self, n: usize, mark: ThinkMark) {
        set_at(&mut self.thinks, n, mark);
    }

    /// Whether edict `n`'s next think's time is sent, `sendinterval` (NET-6.9).
    pub(crate) fn send_interval(&self, n: usize) -> ThinkInterval {
        self.send_intervals.get(n).copied().unwrap_or_default()
    }

    /// Sets edict `n`'s `sendinterval` (NET-6.9).
    pub(crate) fn set_send_interval(&mut self, n: usize, interval: ThinkInterval) {
        set_at(&mut self.send_intervals, n, interval);
    }

    /// Every buffer written in `protocol` from now on, at its sizes (NET-6.1); called before
    /// anything is written.
    pub(crate) fn set_protocol(&mut self, protocol: Protocol, profile: GameProfile) {
        let is_fte = profile.starts_as_fte();
        self.protocol = if is_fte {
            protocol.written_by_fte()
        } else {
            protocol
        };
        let sizes = BufferSizes::of(protocol);
        self.sizes = if is_fte { sizes.for_fte() } else { sizes };
        let overflow = if is_fte {
            Overflow::Allowed
        } else {
            Overflow::Fatal
        };
        self.datagram = self.message(self.sizes.datagram, overflow);
        self.reliable_datagram = self.message(self.sizes.shared, Overflow::Fatal);
        self.signon = self.message(self.sizes.signon, Overflow::Fatal);
        self.multicast = self.message(self.sizes.shared, Overflow::Fatal);
    }

    /// The server as vkQuake's builtins are told of it, with the game folders `game_names`
    /// (BUILTIN-18.47); `None` in Hexen II's protocol, which vkQuake does not speak.
    pub(crate) fn played_server(&self, game_names: Vec<String>) -> Option<PlayedServer> {
        let protocol = match self.protocol.version() {
            ProtocolVersion::NetQuake => PlayedProtocol::NetQuake,
            ProtocolVersion::FitzQuake => PlayedProtocol::FitzQuake,
            ProtocolVersion::Rmq => PlayedProtocol::Rmq,
            ProtocolVersion::Hexen2 => return None,
        };
        let sizes = self.sizes;
        Some(PlayedServer {
            datagram: sizes.datagram,
            signon: sizes.signon,
            protocol,
            game_names,
        })
    }

    /// A client's own datagram at the protocol's size (BUILTIN-18.48).
    pub(crate) fn new_client_datagram(&self) -> Message {
        self.message(self.sizes.datagram, Overflow::Allowed)
    }

    /// A client's reliable message at the protocol's size, which may overflow
    /// (`SV_ConnectClient`'s `allowoverflow = true`).
    pub(crate) fn new_client_message(&self) -> Message {
        self.message(self.sizes.msglen, Overflow::Allowed)
    }

    /// A new buffer of `max` bytes in the server's protocol.
    fn message(&self, max: usize, overflow: Overflow) -> Message {
        Message::new(max, overflow).with_protocol(self.protocol)
    }

    /// Edict `n`'s `ent->alpha` (NET-6.8).
    pub(crate) fn alpha(&self, n: usize) -> EntAlpha {
        self.alphas.get(n).copied().unwrap_or_default()
    }

    /// Sets edict `n`'s `ent->alpha` (NET-6.8).
    pub(crate) fn set_alpha(&mut self, n: usize, alpha: EntAlpha) {
        set_at(&mut self.alphas, n, alpha);
    }
}

impl ServerCall<'_, '_, '_> {
    /// Whether edict `e` has a model a client could draw, a `modelindex` and a `model` text:
    /// `SV_WriteEntitiesToClient` sends no other edict but the client's own (NET-3.2).
    pub(crate) fn has_model(&self, e: usize) -> bool {
        self.float(e, "modelindex") != 0.0
            && !self.string_text(self.entity_raw(e, "model")).is_empty()
    }

    /// The text of a QuakeC string value: a progs string, or an engine string.
    pub(crate) fn string_text(&self, value: i32) -> Vec<u8> {
        if value >= 0 {
            self.vm
                .machine_view()
                .string(self.vm.progs(), value)
                .map_or_default(Cow::into_owned)
        } else {
            self.server
                .engine_string(value)
                .map_or_default(<[u8]>::to_vec)
        }
    }

    /// `SV_ModelIndex`: 0 for an empty name, else the precache entry; a name not precached
    /// is the fatal error (NET-2.1), and in Hexen II a line on the console and 0 (H2-13.9).
    pub(crate) fn model_index(&mut self, name: &[u8]) -> Result<i32, RunError> {
        if name.is_empty() {
            return Ok(0);
        }
        let text = String::from_utf8_lossy(name).into_owned();
        let index = self
            .server
            .builtins
            .engine()
            .precache_index(Precache::Model, &text)
            .and_then(|i| i32::try_from(i).ok());
        match index {
            Some(index) => Ok(index),
            None if self.server.builtins.engine().profile.starts_as_fte() => {
                self.late_model_number(&text)
            }
            None => match self.game() {
                Game::Hexen2 => Ok(self.hexen2_model_not_precached(name)),
                Game::Quake | Game::QuakeWorld => {
                    Err(self.vm.run_error(qc_vm::ErrorKind::Builtin {
                        message: format!("SV_ModelIndex: model {text} not precached"),
                    }))
                }
            },
        }
    }

    /// The centre of edict `n`: `origin + 0.5 * (mins + maxs)` (BUILTIN-12.3, NET-4.1).
    fn centre(&self, n: usize) -> Vec3 {
        let origin = self.vector(n, "origin");
        let mins = self.vector(n, "mins");
        let maxs = self.vector(n, "maxs");
        origin + (mins + maxs) * HALF
    }

    fn maxclients(&self) -> usize {
        self.server.clients.max().get()
    }

    /// Whether edict number `n` is a client slot, 1 to `maxclients`.
    fn is_client_slot(&self, n: usize) -> bool {
        n >= 1 && n <= self.maxclients()
    }

    // ---- the builtins' bytes (NET-5.1) ----

    /// `ent->scale` from the progs' `scale` field, `ENTSCALE_DEFAULT` when the progs has none
    /// (NET-6.8).
    fn scale_of(&self, ent: usize) -> EntScale {
        self.progs_field(ent, "scale")
            .map_or(EntScale::DEFAULT, |value| EntScale::encode(value.as_f32()))
    }

    /// The items past the first ones, `items2`, `None` for a program that has none (NET-4.5). FTE
    /// gives every program the field, and asks for it among the names that the program declares
    /// (FTEBI-16.9).
    pub(crate) fn second_items(&self, ent: usize) -> Option<Slot> {
        let is_declared = !self.server.builtins.engine().profile.runs_fte_vm()
            || self.vm.progs().ed_find_global(b"items2").is_some();
        is_declared.then(|| self.progs_field(ent, "items2"))?
    }

    /// `ent->alpha` as `SV_WriteEntitiesToClient` makes it when the progs has an `alpha`
    /// field, `pr_alpha_supported`; else the byte the edict holds (NET-6.8).
    fn alpha_of(&mut self, ent: usize) -> EntAlpha {
        if let Some(value) = self.progs_field(ent, "alpha") {
            self.server
                .messages
                .set_alpha(ent, EntAlpha::encode(value.as_f32()));
        }
        self.server.messages.alpha(ent)
    }

    /// `ent->alpha` outside an entity's update: QuakeSpasm's byte as the last update left it, and
    /// FTE's field, which every program has (FTEBI-16.9).
    fn kept_alpha(&mut self, ent: usize) -> EntAlpha {
        if self.server.builtins.engine().profile.runs_fte_vm() {
            return self.alpha_of(ent);
        }
        self.server.messages.alpha(ent)
    }

    /// `len` bytes the server writes to QuakeWorld's buffer `dest` (QW-3.10), failing as
    /// `SZ_GetSpace` does when they do not fit.
    pub(crate) fn append_quake_world(
        &mut self,
        dest: MessageDest,
        len: usize,
    ) -> Result<(), RunError> {
        let appended = self
            .server
            .builtins
            .engine_mut()
            .append_quake_world_message(dest, len);
        appended.map_err(|overflow| self.fatal(&overflow.fatal(len)))
    }

    /// `Cvar_Set (name, value)` through [`EngineState::cvar_set`] (QW-9.4): whether the setting
    /// existed, failing as `SZ_GetSpace` does when a serverinfo change does not fit.
    ///
    /// [`EngineState::cvar_set`]: qc_builtins::engine_state::EngineState::cvar_set
    pub(crate) fn cvar_set(&mut self, name: &str, value: &str) -> Result<bool, RunError> {
        let before = self.server.builtins.engine().buffers.reliable;
        let set = self.server.builtins.engine_mut().cvar_set(name, value);
        let existed = set.map_err(|fatal| self.fatal(&fatal))?;
        self.serverinfo_change_quakeworld(name.as_bytes(), value.as_bytes(), before);
        Ok(existed)
    }

    /// `SV_SendServerInfoChange (key, value)` through
    /// [`EngineState::send_server_info_change`] (QW-15.5), failing as `SZ_GetSpace` does when the
    /// change does not fit.
    ///
    /// [`EngineState::send_server_info_change`]:
    /// qc_builtins::engine_state::EngineState::send_server_info_change
    pub(crate) fn send_server_info_change(
        &mut self,
        key: &[u8],
        value: &[u8],
    ) -> Result<(), RunError> {
        let before = self.server.builtins.engine().buffers.reliable;
        let sent = self
            .server
            .builtins
            .engine_mut()
            .send_server_info_change(key, value);
        sent.map_err(|fatal| self.fatal(&fatal))?;
        self.serverinfo_change_quakeworld(key, value, before);
        Ok(())
    }

    /// The run error of the engine's fatal error `fatal`.
    fn fatal(&self, fatal: &FatalError) -> RunError {
        self.vm.run_error(ErrorKind::Fatal {
            message: fatal.to_string(),
        })
    }

    /// `SV_SendClientMessages` (NET-1.6): the reliable updates, then for each active client
    /// its datagram when it is spawned, and its message when it holds anything, then the
    /// muzzle flashes cleared.
    pub(crate) fn send_client_messages(&mut self) -> Result<(), RunError> {
        self.start_fte_messages()?;
        let datagram = &mut self.server.messages.datagram;
        // FTEBI-24.7: one that overflowed has the end of a message, and is not sent.
        if datagram.overflowed() {
            datagram.clear();
        }
        self.update_to_reliable_messages();
        for id in self.server.clients.max().ids() {
            let Some(slot) = self.server.clients.get(id) else {
                continue;
            };
            if !slot.is_active() {
                continue;
            }
            let is_listening = self.server.messages.listeners == Listeners::Here;
            let is_sent = slot.kind == SlotKind::Local && is_listening;
            let is_driven = slot.is_spawned()
                && match slot.kind {
                    SlotKind::Local => !is_listening,
                    SlotKind::HostBot => true,
                    // Its mod turns it (BUILTIN-18.45).
                    SlotKind::Bot => false,
                };
            // NET-7.3: a bot is sent no datagram.
            if slot.is_spawned() && is_sent {
                let datagram = self.client_datagram(id)?;
                let time = double_to_float(self.clock());
                if let Some(slot) = self.server.clients.get_mut(id) {
                    slot.send_packet(datagram);
                    slot.last_time = time;
                }
            }
            // BOT-1.10: a client is told its new angles once, in its datagram, and turns to them.
            if is_driven && self.float(id.edict(), "fixangle") != 0.0 {
                let angles = self.angles(id.edict(), "angles");
                self.set_angles(id.edict(), "v_angle", angles);
                self.set_float(id.edict(), "fixangle", 0.0);
            }
            let Some(slot) = self.server.clients.get_mut(id) else {
                continue;
            };
            if slot.is_spawned() || slot.sendsignon {
                if slot.message.overflowed() {
                    // `SV_DropClient` and `overflowed = false`: a local client stays, its
                    // message starts over (NET-1.6).
                    slot.message.clear();
                    slot.message.reset_overflow();
                } else if !slot.message.is_empty() {
                    slot.send_message();
                }
                slot.sendsignon = false;
            }
        }
        if self.is_ftes() {
            self.clear_send_flags();
            return Ok(());
        }
        // SV_CleanupEnts.
        let count = self.vm.machine_view().edicts().num_edicts();
        // `ent->v.effects = (int)ent->v.effects & ~EF_MUZZLEFLASH` for every edict: a
        // fractional `effects` is truncated whether or not the flash is set.
        for n in 1..count {
            let effects = self.float(n, "effects");
            let cleaned = int_to_float(float_to_int(effects) & !EF_MUZZLEFLASH);
            if cleaned.to_bits() != effects.to_bits() {
                self.set_float(n, "effects", cleaned);
            }
        }
        Ok(())
    }

    /// `SV_UpdateToReliableMessages` (NET-1.4): each slot whose edict's `frags` changed sends
    /// `svc_updatefrags` to every active client, then the reliable datagram goes to every
    /// active client and is cleared.
    pub(crate) fn update_to_reliable_messages(&mut self) {
        for id in self.server.clients.max().ids() {
            let value = self.float(id.edict(), "frags");
            let frags = float_to_int(value);
            let clients = &mut self.server.clients;
            // `host_client->old_frags != host_client->edict->v.frags`: the int compared as a
            // float, so a fractional count is sent again each frame.
            #[expect(
                clippy::float_cmp,
                reason = "spec NET-1.4: id compares old_frags exactly"
            )]
            let changed = |slot: &ClientSlot| int_to_float(slot.old_frags) != value;
            if !clients.get(id).is_some_and(changed) {
                continue;
            }
            for client in clients.iter_mut() {
                if client.is_active() {
                    client.message.write_byte(SVC_UPDATEFRAGS);
                    client.message.write_byte(id.byte());
                    client.message.write_short(frags);
                }
            }
            if let Some(slot) = clients.get_mut(id) {
                slot.old_frags = frags;
            }
        }
        let reliable = self.server.messages.reliable_datagram.take();
        for client in self.server.clients.iter_mut() {
            if client.is_active() {
                client.message.write_bytes(&reliable);
            }
        }
    }
}

/// Sets entry `n` of a per-edict table, growing it with defaults to reach it.
fn set_at<T: Copy + Default>(table: &mut Vec<T>, n: usize, value: T) {
    if table.len() <= n {
        table.resize(n.saturating_add(1), T::default());
    }
    if let Some(slot) = table.get_mut(n) {
        *slot = value;
    }
}

/// The sizes of the server's buffers (NET-1.2, NET-6.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct BufferSizes {
    datagram: usize,
    /// What every client is sent and may not be lost, and what waits for `multicast`.
    shared: usize,
    msglen: usize,
    signon: usize,
}

impl BufferSizes {
    /// Id's under 15; QuakeSpasm's under 666 and 999, "`#define MAX_DATAGRAM 64000`", "`#define
    /// MAX_MSGLEN 64000`" and "`#define SIGNON_SIZE 31500`", so that no message its larger
    /// encodings make is cut short where id's engine kept it whole.
    ///
    /// Hexen II's 19 has uHexen2's (H2-13.15): `datagram_buf[NET_MAXMESSAGE]` for the datagrams
    /// and the signon, and `msgbuf[MAX_MSGLEN]` with `MAX_MSGLEN 20000`.
    const fn of(protocol: Protocol) -> Self {
        match protocol.version() {
            ProtocolVersion::NetQuake => Self {
                datagram: NET_MAX_DATAGRAM,
                shared: NET_MAX_DATAGRAM,
                msglen: NET_MAX_MSGLEN,
                signon: NET_SIGNON_SIZE,
            },
            ProtocolVersion::Hexen2 => Self {
                datagram: hexen2::H2_NET_MAXMESSAGE,
                shared: hexen2::H2_NET_MAXMESSAGE,
                msglen: hexen2::H2_MAX_MSGLEN,
                signon: hexen2::H2_NET_MAXMESSAGE,
            },
            ProtocolVersion::FitzQuake | ProtocolVersion::Rmq => Self {
                datagram: FITZ_MAX_DATAGRAM,
                shared: FITZ_MAX_DATAGRAM,
                msglen: FITZ_MAX_MSGLEN,
                signon: FITZ_SIGNON_SIZE,
            },
        }
    }

    /// The sizes in FTE, where only what may be lost has the protocol's (FTEBI-2.3).
    const fn for_fte(self) -> Self {
        Self {
            shared: fteqw::LONGEST_MESSAGE,
            msglen: fteqw::LONGEST_MESSAGE,
            signon: fteqw::LONGEST_MESSAGE,
            ..self
        }
    }
}

/// QuakeSpasm's `MAX_DATAGRAM`, `MAX_MSGLEN` and `SIGNON_SIZE` (NET-6.1).
const FITZ_MAX_DATAGRAM: usize = 64000;
const FITZ_MAX_MSGLEN: usize = 64000;
const FITZ_SIGNON_SIZE: usize = 31500;

/// What QuakeSpasm's `SV_RunThink` keeps of an entity's last think, `oldthinktime` and
/// `oldframe` (NET-6.9).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ThinkMark {
    /// The time the think ran at.
    pub(crate) time: f32,
    /// The entity's frame before it.
    pub(crate) frame: f32,
}

/// Whether an entity's next think's time goes to the client, QuakeSpasm's `sendinterval`
/// (NET-6.9).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ThinkInterval {
    /// Not sent: the client assumes a tenth of a second.
    #[default]
    Assumed,
    /// Sent with `U_LERPFINISH`.
    Sent,
}

/// `U_LERPFINISH`'s steps a second, "0.0-1.0 maps to 0-255" (NET-6.9).
pub(crate) const LERP_FINISH_STEPS: f32 = 255.0;
/// The intervals "close enough to 0.1 to not send", `i != 25 && i != 26` (NET-6.9).
pub(crate) const TENTH_STEPS: [i32; 2] = [25, 26];

/// A world's messages to its client, in sending order (NET-1.6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientMessages {
    /// Each packet: a reliable message or a datagram, oldest first.
    pub packets: Vec<Vec<u8>>,
}

#[cfg(test)]
mod tests;
