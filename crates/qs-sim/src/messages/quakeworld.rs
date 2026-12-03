// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_send.c, Con_Printf, SV_FlushRedirect, SV_ClientPrintf, SV_BroadcastPrintf, SV_Multicast, SV_StartSound, SV_FindModelNumbers, SV_WriteClientdataToMessage, SV_UpdateClientStats, SV_SendClientDatagram, SV_UpdateToReliableMessages, SV_SendClientMessages
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_ents.c, SV_AddNailUpdate, SV_EmitNailUpdate, SV_WriteDelta, SV_EmitPacketEntities, SV_WritePlayersToClient, SV_WriteEntitiesToClient
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_main.c, SV_FullClientUpdate, SV_FullClientUpdateToClient
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_user.c, SV_New_f, SV_Soundlist_f, SV_Modellist_f, SV_PreSpawn_f, SV_Spawn_f, SV_Begin_f, SV_TogglePause
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_init.c, SV_CalcPHS
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/pr_cmds.c, PF_bprint, PF_sprint, PF_centerprint, PF_stuffcmd, PF_lightstyle, PF_dprint, PF_WriteByte, PF_WriteChar, PF_WriteShort, PF_WriteLong, PF_WriteAngle, PF_WriteCoord, PF_WriteString, PF_WriteEntity, PF_multicast
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/common.c, MSG_WriteDeltaUsercmd

//! What QuakeWorld's server sends each client (`docs/spec/quakeworld.md`, QW-13): the sizes of
//! its reliable messages and datagrams, which decide when the rate choke lets a packet go, and
//! so when a datagram takes a client's `fixangle` and damage (QW-13.6). The bytes are not kept,
//! only how many there are.

use qc_builtins::FatalError;
use qc_builtins::info::{InfoString, InfoTable};
use qc_builtins::mock::{MessageDest, Precache};
use qc_builtins::userinfo::ClientSlot as InfoSlot;
use qc_progs::QW_LIMIT_MAX_CLIENTS;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};

use super::{BIT_MASK, BYTE_SHIFT, Baseline, MAX_LIGHTSTYLES, ORIGIN_TOLERANCE, Vis};
use crate::builtins::{PARM0, PARM1, PARM2, PARM3, PARM4, SimCall};
use crate::clients::connection::{
    MAX_CL_STATS, MAX_MSGLEN, OnOverflow, Packet, SizeBuf, SizeError,
};
use crate::clients::{ClientId, ClientSlot, Link, Role};
use crate::collision::Solid;
use crate::pmove::MoveCmd;

/// `PRINT_HIGH`, the level of the server's own prints.
pub(crate) const PRINT_HIGH: i32 = 2;
/// `MAX_CLIENTS` as the client loops count it.
const MAX_CLIENTS: usize = QW_LIMIT_MAX_CLIENTS;
/// `outputbuf[8000]`, the text a user command's prints gather before they are sent.
const REDIRECT_BUFFER: usize = 8000;
/// A message's type byte.
const SVC: usize = 1;
/// A string's NUL.
const NUL: usize = 1;
/// `svc_print`, its level and the string's NUL, `strlen(string)+3`.
const PRINT_EXTRA: usize = 3;
/// `svc_lightstyle`, the style and the string's NUL, `strlen(val)+3`.
const LIGHTSTYLE_EXTRA: usize = 3;
/// `SV_Spawn_f`'s estimate for a style with no string, `3 + 1`.
const NO_STYLE_ESTIMATE: usize = 4;
/// `svc_updatefrags`, the slot and a short.
const UPDATEFRAGS_BYTES: usize = 4;
/// `svc_maxspeed` or `svc_entgravity` and a float.
const MOVE_LIMIT_BYTES: usize = 5;
/// `svc_updatestat`, the stat and a byte.
const UPDATESTAT_BYTES: usize = 3;
/// `svc_updatestatlong`, the stat and a long.
const UPDATESTATLONG_BYTES: usize = 6;
/// `svc_setpause` and the flag.
const SETPAUSE_BYTES: usize = 2;
/// `svc_stufftext "skins\n"`.
const SKINS_BYTES: usize = 8;
/// `SV_FullClientUpdate`'s bytes but the userinfo's text: `svc_updatefrags` 4, `svc_updateping`
/// 4, `svc_updatepl` 3, `svc_updateentertime` 6, then `svc_updateuserinfo`, the slot, the
/// user id and the string's NUL; and `SV_FullClientUpdateToClient`'s estimate, `24 +
/// strlen(client->userinfo)`.
const FULL_CLIENT_UPDATE_BYTES: usize = 24;
/// `svc_serverdata`, the protocol, the spawn count, the player number and the ten movement
/// floats, besides the game directory's and the level's strings.
const SERVERDATA_BYTES: usize = 50;
/// `svc_cdtrack` and the track.
const CDTRACK_BYTES: usize = 2;
/// `fullserverinfo "` before the server's info, `"\n` after it.
const FULLSERVERINFO_TEXT: usize = 18;
/// `svc_soundlist` or `svc_modellist` and the first index; the empty name and the next index.
const LIST_ENDS: usize = 4;
/// `MAX_MSGLEN/2`: a list reply stops once the message holds this much.
const LIST_STOP: usize = MAX_MSGLEN.div_euclid(2);
/// The four stats `SV_Spawn_f` sends: total secrets and monsters, found and killed.
const SPAWN_STATS: usize = 4;
/// `svc_chokecount` and the count.
const CHOKECOUNT_BYTES: usize = 2;
/// `svc_damage`, the armour and blood and the coordinates it came from.
const DAMAGE_BYTES: usize = 9;
/// `svc_setangle` and three angles.
const SETANGLE_BYTES: usize = 4;
/// `svc_playerinfo`, the slot, the flags, the origin and the frame.
const PLAYERINFO_BYTES: usize = 11;
/// `svc_packetentities`.
const PACKETENTITIES_BYTES: usize = 1;
/// The short that ends the packet entities.
const END_OF_ENTITIES: usize = 2;
/// An entity's number and high bits.
const DELTA_HEADER: usize = 2;
/// `svc_nails` and the count.
const NAILS_HEADER: usize = 2;
/// A nail's 48 bits.
const NAIL_BYTES: usize = 6;
/// `MAX_NAILS`.
const MAX_NAILS: usize = 32;
/// `MAX_PACKET_ENTITIES`.
const MAX_PACKET_ENTITIES: usize = 64;
/// A coordinate's or a short's bytes.
const SHORT: usize = 2;
/// A long's or a float's bytes.
const LONG: usize = 4;
/// `svc_sound`, the channel short, the sound and the three coordinates.
const SOUND_BYTES: usize = 10;
/// `DEFAULT_SOUND_PACKET_VOLUME`.
const DEFAULT_VOLUME: i32 = 255;
/// `PF_sound`'s `volume = G_FLOAT(OFS_PARM3) * 255;`.
const VOLUME_SCALE: f32 = 255.0;
/// A sound channel's flag that breaks the PHS and is reliable, `channel & 8`.
const CHANNEL_RELIABLE: i32 = 8;
/// The PHS's reach, `if (Length(delta) <= 1024) goto inrange;`.
const PHS_RANGE: f32 = 1024.0;
/// `msg_entity`'s client: `MSG_ONE`.
const MSG_ONE: f32 = 1.0;
/// `PF_stuffcmd`'s text that drops its client.
const DISCONNECT: &[u8] = b"disconnect\n";
/// The first edict after the clients', `MAX_CLIENTS+1`.
const FIRST_ENTITY: usize = MAX_CLIENTS + 1;
/// `STAT_HEALTH` and the others `SV_UpdateClientStats` sets.
const STAT_HEALTH: usize = 0;
const STAT_WEAPON: usize = 2;
const STAT_AMMO: usize = 3;
const STAT_ARMOR: usize = 4;
const STAT_SHELLS: usize = 6;
const STAT_NAILS: usize = 7;
const STAT_ROCKETS: usize = 8;
const STAT_CELLS: usize = 9;
const STAT_ACTIVEWEAPON: usize = 10;
const STAT_ITEMS: usize = 15;
/// `(int)pr_global_struct->serverflags << 28`, the sigils in the items stat.
const SERVERFLAGS_SHIFT: i32 = 28;
/// The highest stat value sent as a byte.
const STAT_BYTE_MAX: i32 = 255;

/// What a builtin's edict names among the clients (QW-13.3): `&svs.clients[entnum-1]` for an
/// edict 1 to `MAX_CLIENTS`, whether or not the slot is in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClientEdict {
    /// Outside 1 to `MAX_CLIENTS`, `if (entnum < 1 || entnum > MAX_CLIENTS)`.
    NotClient,
    /// A `client_t` past the world's slots, written to and never read.
    Unused,
    /// The client in the world's slot.
    Slot(ClientId),
}

impl ClientEdict {
    /// The world's slot, `None` for an edict whose writes nothing reads.
    const fn slot(self) -> Option<ClientId> {
        match self {
            Self::Slot(id) => Some(id),
            Self::NotClient | Self::Unused => None,
        }
    }
}

/// `SV_Multicast`'s `to` (QW-13.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Multicast {
    /// `MULTICAST_ALL`, `MULTICAST_PHS`, `MULTICAST_PVS`.
    All,
    Phs,
    Pvs,
}

/// Whether a multicast goes to the clients' datagrams or their reliable messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Delivery {
    Datagram,
    Reliable,
}

/// `MULTICAST_ALL` to `MULTICAST_PVS_R`, 0 to 5.
const MULTICAST_KINDS: [(Multicast, Delivery); 6] = [
    (Multicast::All, Delivery::Datagram),
    (Multicast::Phs, Delivery::Datagram),
    (Multicast::Pvs, Delivery::Datagram),
    (Multicast::All, Delivery::Reliable),
    (Multicast::Phs, Delivery::Reliable),
    (Multicast::Pvs, Delivery::Reliable),
];

/// The user command whose prints are being gathered, `sv_redirected == RD_CLIENT`, and how
/// much `outputbuf` holds (QW-13.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Redirect {
    client: ClientId,
    held: usize,
}

impl Vis {
    /// `SV_CalcPHS` (QW-13.4): each leaf's PHS, its PVS row with the PVS row of every leaf it
    /// sees OR-ed in; a bit `j` of a row stands for leaf `j + 1`, and a leaf past the last is
    /// passed over, `if (index >= num) continue;`.
    pub(crate) fn calc_phs(&mut self) {
        let num = self.pvs.len();
        let mut phs = Vec::with_capacity(num);
        for scan in &self.pvs {
            let mut dest = scan.clone();
            for (j, &bitbyte) in scan.iter().enumerate() {
                for k in 0..=BIT_MASK {
                    if bitbyte & (1 << k) == 0 {
                        continue;
                    }
                    // "+1 because pvs is 1 based"
                    let index = (j << BYTE_SHIFT).saturating_add(k).saturating_add(1);
                    if index >= num {
                        continue;
                    }
                    if let Some(src) = self.pvs.get(index) {
                        for (d, s) in dest.iter_mut().zip(src) {
                            *d |= s;
                        }
                    }
                }
            }
            phs.push(dest);
        }
        self.phs = phs;
    }

    /// Whether a client in the leaf of `point` is in `row`, a PVS or PHS row: `leafnum = leaf -
    /// sv.worldmodel->leafs - 1; if ( !(mask[leafnum>>3] & (1<<(leafnum&7)) ) )`. A client in
    /// leaf 0 reads bit 7 of the byte before the row: the last of the row before it, or for row
    /// 0 the zeroed last byte of `Hunk_AllocName`'s header, `None` here (QW-13.4).
    fn sees(&self, row: &[u8], before: Option<&[u8]>, point: [f32; 3]) -> bool {
        let Some(leaf) = self.point_in_leaf(point) else {
            return true;
        };
        match leaf.checked_sub(1) {
            Some(leafnum) => row
                .get(leafnum >> BYTE_SHIFT)
                .is_some_and(|byte| byte & (1 << (leafnum & BIT_MASK)) != 0),
            None => before
                .and_then(<[u8]>::last)
                .is_some_and(|byte| byte & (1 << BIT_MASK) != 0),
        }
    }
}

impl MoveCmd {
    /// A `MSG_WriteDeltaUsercmd` from `nullcmd` of the command's bytes: the bits, two for each
    /// angle and move that is not 0, a button and impulse byte when set, and `msec`.
    fn delta_bytes(&self) -> usize {
        let mut bytes = SVC.saturating_add(1);
        for angle in self.angles {
            if angle != 0.0 {
                bytes = bytes.saturating_add(SHORT);
            }
        }
        for axis in self.moves {
            if axis != 0 {
                bytes = bytes.saturating_add(SHORT);
            }
        }
        for byte in [self.buttons, self.impulse] {
            if byte != 0 {
                bytes = bytes.saturating_add(1);
            }
        }
        bytes
    }
}

/// `strlen`: the bytes before the first NUL.
fn c_len(text: &[u8]) -> usize {
    text.iter().position(|&b| b == 0).unwrap_or(text.len())
}

/// `Length (v)`, in float.
fn length(v: [f32; 3]) -> f32 {
    let [x, y, z] = v;
    (x * x + y * y + z * z).sqrt()
}

/// `MAX_DATAGRAM`, the size of a client's datagram and of the message `SV_SendClientDatagram`
/// builds.
const MAX_DATAGRAM: usize = 1450;
/// `SV_WriteDelta`'s `if (to->number >= 512) SV_Error ("Entity number >= 512");`.
const MAX_DELTA_NUMBER: usize = 512;
/// `client.spectator`'s bit in `SV_New_f`'s player number, which needs no byte of its own.
const SERVERDATA_STRINGS: usize = 2;

/// What `SV_WriteEntitiesToClient` copies of an entity, `entity_state_t` (QW-13.6).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct EntityState {
    origin: [f32; 3],
    angles: [f32; 3],
    modelindex: i32,
    frame: i32,
    colormap: i32,
    skin: i32,
    effects: i32,
}

impl EntityState {
    /// The bytes of `SV_WriteDelta (from, self, msg, true)`: the number and its high bits, a
    /// byte of low bits when one is set, a byte for each of the model, frame, colormap, skin and
    /// effects that differ, a coordinate for each axis more than 0.1 away and an angle for each
    /// that differs.
    fn delta_bytes(&self, from: &Baseline) -> usize {
        let mut bytes = DELTA_HEADER;
        let mut more = false;
        for (to, from) in self.origin.into_iter().zip(from.origin) {
            let miss = to - from;
            if f64::from(miss) < -ORIGIN_TOLERANCE || f64::from(miss) > ORIGIN_TOLERANCE {
                bytes = bytes.saturating_add(SHORT);
            }
        }
        for (axis, (to, from)) in self.angles.into_iter().zip(from.angles).enumerate() {
            #[expect(
                clippy::float_cmp,
                reason = "spec QW-13.6: an angle is sent when it differs exactly"
            )]
            let differs = to != from;
            if differs {
                bytes = bytes.saturating_add(1);
                // `U_ANGLE1` and `U_ANGLE3` are low bits, `U_ANGLE2` a high one.
                more |= axis != 1;
            }
        }
        for (to, from, low) in [
            (self.modelindex, from.modelindex, true),
            (self.frame, from.frame, false),
            (self.colormap, from.colormap, true),
            (self.skin, from.skin, true),
            (self.effects, from.effects, true),
        ] {
            if to != from {
                bytes = bytes.saturating_add(1);
                more |= low;
            }
        }
        if more {
            bytes = bytes.saturating_add(1);
        }
        bytes
    }
}

/// The model indexes `SV_FindModelNumbers` looks up for the frame's messages, `-1` for one
/// not precached.
struct ModelNumbers {
    nail: i32,
    supernail: i32,
    player: i32,
}

/// Which list `SV_Soundlist_f` or `SV_Modellist_f` sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrecacheList {
    Sounds,
    Models,
}

impl SimCall<'_, '_, '_> {
    /// The run error of `SZ_GetSpace`'s `Sys_Error` for a write of `length` bytes.
    fn size_error(&self, error: SizeError, length: usize) -> RunError {
        self.fatal(&match error {
            SizeError::Full => FatalError::QuakeWorldOverflow,
            SizeError::Larger => FatalError::QuakeWorldLarger { length },
        })
    }

    fn client_link_mut(&mut self, id: ClientId) -> Option<&mut Link> {
        self.sim
            .messages
            .clients
            .get_mut(id)
            .and_then(ClientSlot::link_mut)
    }

    fn client_link(&self, id: ClientId) -> Option<&Link> {
        self.sim
            .messages
            .clients
            .get(id)
            .and_then(ClientSlot::quake_world)
            .and_then(|client| client.connection.link())
    }

    /// `ClientReliableWrite_Begin (cl, c, maxsize)` and the writes after it, `len` bytes, to
    /// client `id`'s reliable message (QW-12.6); nothing for a slot not in use.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn reliable_block(
        &mut self,
        id: ClientId,
        maxsize: usize,
        len: usize,
    ) -> Result<(), RunError> {
        let written = self
            .client_link_mut(id)
            .map_or(Ok(()), |link| link.block(maxsize, len));
        written.map_err(|error| self.size_error(error, len))
    }

    /// `ClientReliableWrite_*` of `len` bytes alone, after a check another call made.
    fn reliable_write(&mut self, id: ClientId, len: usize) -> Result<(), RunError> {
        let written = self
            .client_link_mut(id)
            .map_or(Ok(()), |link| link.write(len));
        written.map_err(|error| self.size_error(error, len))
    }

    /// `SV_BeginRedirect (RD_CLIENT)` for client `id`'s user command (QW-13.2).
    pub(crate) fn begin_redirect(&mut self, id: ClientId) {
        self.sim.quakeworld.redirect = Some(Redirect {
            client: id,
            held: 0,
        });
    }

    /// `SV_EndRedirect` (QW-13.2): what the command printed sent, an empty print when it
    /// printed nothing.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn end_redirect(&mut self) -> Result<(), RunError> {
        self.flush_redirect()?;
        self.sim.quakeworld.redirect = None;
        Ok(())
    }

    /// `SV_FlushRedirect` (QW-13.2): `svc_print`, `PRINT_HIGH` and `outputbuf` to the client,
    /// then `outputbuf` emptied.
    fn flush_redirect(&mut self) -> Result<(), RunError> {
        let Some(redirect) = self.sim.quakeworld.redirect else {
            return Ok(());
        };
        let len = redirect.held.saturating_add(PRINT_EXTRA);
        self.reliable_block(redirect.client, len, len)?;
        self.sim.quakeworld.redirect = Some(Redirect {
            held: 0,
            ..redirect
        });
        Ok(())
    }

    /// `Con_Printf` of `text` (QW-13.2): during a user command, added to `outputbuf`, which is
    /// sent first when the two would not fit; otherwise the console's, which no client sees.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn con_printf(&mut self, text: &[u8]) -> Result<(), RunError> {
        let len = c_len(text);
        let Some(redirect) = self.sim.quakeworld.redirect else {
            return Ok(());
        };
        if len.saturating_add(redirect.held) > REDIRECT_BUFFER.saturating_sub(1) {
            self.flush_redirect()?;
        }
        if let Some(redirect) = &mut self.sim.quakeworld.redirect {
            redirect.held = redirect.held.saturating_add(len);
        }
        Ok(())
    }

    /// `Con_DPrintf` of `text` (QW-11.5): [`Self::con_printf`] with `developer` set, else
    /// nothing, `if (!developer.value) return;`.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn con_dprintf(&mut self, text: &[u8]) -> Result<(), RunError> {
        let developer = self
            .sim
            .mock
            .engine()
            .cvars
            .value("developer")
            .unwrap_or(0.0);
        if developer == 0.0 {
            return Ok(());
        }
        self.con_printf(text)
    }

    /// `SV_ClientPrintf (cl, level, ...)` (QW-13.3): `svc_print` to client `id` unless `level`
    /// is below its `msg`.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn client_print(
        &mut self,
        id: ClientId,
        level: i32,
        text: &[u8],
    ) -> Result<(), RunError> {
        let below = self
            .sim
            .messages
            .clients
            .get(id)
            .and_then(ClientSlot::quake_world)
            .is_some_and(|client| level < client.message_level);
        if below {
            return Ok(());
        }
        let len = c_len(text).saturating_add(PRINT_EXTRA);
        self.reliable_block(id, len, len)
    }

    /// `SV_BroadcastPrintf (level, ...)` (QW-13.3): `svc_print` to every slot in use whose
    /// `msg` is not above `level`, zombies included.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn broadcast_print_quakeworld(
        &mut self,
        level: i32,
        text: &[u8],
    ) -> Result<(), RunError> {
        let len = c_len(text).saturating_add(PRINT_EXTRA);
        let ids: Vec<ClientId> = self.sim.messages.clients.max().ids().collect();
        for id in ids {
            let send = self
                .sim
                .messages
                .clients
                .get(id)
                .and_then(ClientSlot::quake_world)
                .is_some_and(|client| {
                    level >= client.message_level && client.connection.is_in_use()
                });
            if send {
                self.reliable_block(id, len, len)?;
            }
        }
        Ok(())
    }

    /// QuakeWorld's message builtins once the mock has checked and counted them (QW-13.3,
    /// QW-13.4): what each sends to a client's reliable message or datagram.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn quake_world_message(
        &mut self,
        number: u32,
        multicast: usize,
    ) -> Result<(), RunError> {
        use crate::builtins::{
            BPRINT, CENTERPRINT, DPRINT, LIGHTSTYLE, MULTICAST, SOUND, SPRINT, STUFFCMD,
        };
        use crate::messages::{
            WRITE_ANGLE, WRITE_BYTE, WRITE_CHAR, WRITE_COORD, WRITE_ENTITY, WRITE_LONG,
            WRITE_SHORT, WRITE_STRING,
        };
        match number {
            BPRINT => {
                let level = float_to_int(self.context.parm_float(PARM0));
                let text = self.joined_text(1);
                self.broadcast_print_quakeworld(level, &text)
            }
            SPRINT => {
                let n = self.edict_of(self.context.parm_raw(PARM0));
                let level = float_to_int(self.context.parm_float(PARM1));
                let text = self.joined_text(2);
                match self.quake_world_client(n) {
                    ClientEdict::Slot(id) => self.client_print(id, level, &text),
                    ClientEdict::Unused => Ok(()),
                    ClientEdict::NotClient => self.con_printf(b"tried to sprint to a non-client\n"),
                }
            }
            CENTERPRINT => {
                let n = self.edict_of(self.context.parm_raw(PARM0));
                let text = self.joined_text(1);
                match self.quake_world_client(n) {
                    ClientEdict::Slot(id) => {
                        let len = c_len(&text).saturating_add(SVC).saturating_add(NUL);
                        self.reliable_block(id, len, len)
                    }
                    ClientEdict::Unused => Ok(()),
                    ClientEdict::NotClient => self.con_printf(b"tried to sprint to a non-client\n"),
                }
            }
            STUFFCMD => {
                let n = self.edict_of(self.context.parm_raw(PARM0));
                let text = self.string_text(self.context.parm_raw(PARM1));
                let Some(id) = self.quake_world_client(n).slot() else {
                    return Ok(());
                };
                if text == DISCONNECT {
                    return Ok(());
                }
                let len = c_len(&text).saturating_add(SVC).saturating_add(NUL);
                self.reliable_block(id, len, len)
            }
            LIGHTSTYLE => self.lightstyle_quakeworld(),
            DPRINT => {
                let text = self.joined_text(0);
                self.con_printf(&text)
            }
            SOUND => self.start_sound_quakeworld(),
            MULTICAST => self.multicast_builtin(multicast),
            WRITE_BYTE | WRITE_CHAR | WRITE_ANGLE => self.write_one(1),
            WRITE_SHORT | WRITE_COORD | WRITE_ENTITY => self.write_one(SHORT),
            WRITE_LONG => self.write_one(LONG),
            WRITE_STRING => {
                let text = self.string_text(self.context.parm_raw(PARM1));
                self.write_one(c_len(&text).saturating_add(NUL))
            }
            _ => Ok(()),
        }
    }

    /// What edict `n` names among the clients: a client 1 to `MAX_CLIENTS`, in the world's
    /// slot or past them.
    fn quake_world_client(&self, n: usize) -> ClientEdict {
        if !(1..=MAX_CLIENTS).contains(&n) {
            return ClientEdict::NotClient;
        }
        ClientId::of_edict(n)
            .filter(|&id| self.sim.messages.clients.get(id).is_some())
            .map_or(ClientEdict::Unused, ClientEdict::Slot)
    }

    /// `PF_Write*` to `MSG_ONE` (QW-3.10): `ClientReliableCheckBlock(cl, len)` and the write,
    /// to `msg_entity`'s client; any other destination the mock counted.
    fn write_one(&mut self, len: usize) -> Result<(), RunError> {
        #[expect(
            clippy::float_cmp_const,
            reason = "spec QW-3.10: `G_FLOAT(OFS_PARM0) == MSG_ONE`, exactly 1.0"
        )]
        let one = self.context.parm_float(PARM0) == MSG_ONE;
        if !one {
            return Ok(());
        }
        let n = self.edict_of(self.global("msg_entity").as_i32());
        let Some(id) = self.quake_world_client(n).slot() else {
            return Ok(());
        };
        if let Some(link) = self.client_link_mut(id) {
            link.check_block(len);
        }
        self.reliable_write(id, len)
    }

    /// `PF_lightstyle` (QW-13.3): once the server is active, `svc_lightstyle` to every spawned
    /// client.
    fn lightstyle_quakeworld(&mut self) -> Result<(), RunError> {
        if !self.sim.mock.engine().server_active {
            return Ok(());
        }
        let text = self.string_text(self.context.parm_raw(PARM1));
        let len = c_len(&text).saturating_add(LIGHTSTYLE_EXTRA);
        let ids: Vec<ClientId> = self.sim.messages.clients.max().ids().collect();
        for id in ids {
            if self
                .sim
                .messages
                .clients
                .get(id)
                .is_some_and(ClientSlot::is_spawned)
            {
                self.reliable_block(id, len, len)?;
            }
        }
        Ok(())
    }

    /// `SV_StartSound` (QW-13.4) once the mock has checked the call: a precached sound's
    /// `svc_sound` written to the multicast buffer, after what QuakeC wrote there, and the
    /// buffer multicast from the entity's origin, a brush entity's centre, to the clients that
    /// may hear it, or to every client and reliably for a channel with 8 set or with `sv_phs`
    /// 0.
    fn start_sound_quakeworld(&mut self) -> Result<(), RunError> {
        let ent = self.edict_of(self.context.parm_raw(PARM0));
        let channel = float_to_int(self.context.parm_float(PARM1));
        let sample = self.string_text(self.context.parm_raw(PARM2));
        let volume = float_to_int(self.context.parm_float(PARM3) * VOLUME_SCALE);
        let attenuation = self.context.parm_float(PARM4);
        let name = String::from_utf8_lossy(&sample).into_owned();
        let precached = self
            .sim
            .mock
            .engine()
            .precache_index(Precache::Sound, &name)
            .is_some_and(|i| i >= 1);
        if !precached {
            let mut text = b"SV_StartSound: ".to_vec();
            text.extend_from_slice(&sample);
            text.extend_from_slice(b" not precacheed\n");
            return self.con_printf(&text);
        }
        let phs_on = self.sim.mock.engine().cvars.value("sv_phs").unwrap_or(0.0) != 0.0;
        let reliable = channel & CHANNEL_RELIABLE != 0;
        let (kind, delivery) = if reliable || !phs_on {
            let delivery = if reliable {
                Delivery::Reliable
            } else {
                Delivery::Datagram
            };
            (Multicast::All, delivery)
        } else {
            (Multicast::Phs, Delivery::Datagram)
        };
        let mut len = SOUND_BYTES;
        if volume != DEFAULT_VOLUME {
            len = len.saturating_add(1);
        }
        #[expect(
            clippy::float_cmp,
            reason = "spec QW-13.4: the attenuation byte is sent when it is not 1.0 exactly"
        )]
        if attenuation != 1.0 {
            len = len.saturating_add(1);
        }
        let origin = if Solid::from_float(self.float(ent, "solid")) == Solid::Bsp {
            self.centre(ent)
        } else {
            self.vector(ent, "origin")
        };
        // `MSG_WriteByte (&sv.multicast, svc_sound);` and the rest, after what QuakeC has
        // written there, then `SV_Multicast` sends the whole buffer and clears it.
        self.append_quake_world(MessageDest::Multicast, len)?;
        let held = core::mem::take(&mut self.sim.mock.engine_mut().buffers.multicast);
        self.multicast(origin, kind, delivery, held)
    }

    /// `multicast(org, to)` once the mock has checked `to` and emptied the buffer of `len`
    /// bytes (QW-13.4).
    fn multicast_builtin(&mut self, len: usize) -> Result<(), RunError> {
        let origin = self.context.parm_vector(PARM0);
        let to = float_to_int(self.context.parm_float(PARM1));
        let Some(&(kind, delivery)) = usize::try_from(to)
            .ok()
            .and_then(|to| MULTICAST_KINDS.get(to))
        else {
            return Ok(());
        };
        self.multicast(origin, kind, delivery, len)
    }

    /// `SV_Multicast (origin, to)` of `len` bytes (QW-13.4): to every spawned client in the
    /// row of `origin`'s leaf, the PHS's or the PVS's, or row 0's, which has every leaf, for
    /// all; for the PHS, also to every client within 1024 units.
    fn multicast(
        &mut self,
        origin: [f32; 3],
        kind: Multicast,
        delivery: Delivery,
        len: usize,
    ) -> Result<(), RunError> {
        let vis = &self.sim.messages.vis;
        let leaf = vis.point_in_leaf(origin).unwrap_or(0);
        let rows = match kind {
            Multicast::All => &vis.pvs,
            Multicast::Phs => &vis.phs,
            Multicast::Pvs => &vis.pvs,
        };
        let row_of = match kind {
            Multicast::All => 0,
            Multicast::Phs | Multicast::Pvs => leaf,
        };
        let mut targets = Vec::new();
        for id in self.sim.messages.clients.max().ids() {
            if !self
                .sim
                .messages
                .clients
                .get(id)
                .is_some_and(ClientSlot::is_spawned)
            {
                continue;
            }
            let at = self.vector(id.edict(), "origin");
            if kind == Multicast::Phs {
                let [ox, oy, oz] = origin;
                let [ax, ay, az] = at;
                if length([ox - ax, oy - ay, oz - az]) <= PHS_RANGE {
                    targets.push(id);
                    continue;
                }
            }
            let row = rows.get(row_of).map_or(&[][..], Vec::as_slice);
            let before = row_of
                .checked_sub(1)
                .and_then(|n| rows.get(n))
                .map(Vec::as_slice);
            if vis.sees(row, before, at) {
                targets.push(id);
            }
        }
        for id in targets {
            match delivery {
                Delivery::Reliable => {
                    if let Some(link) = self.client_link_mut(id) {
                        link.check_block(len);
                    }
                    self.reliable_write(id, len)?;
                }
                Delivery::Datagram => {
                    let written = self
                        .client_link_mut(id)
                        .map_or(Ok(()), |link| link.datagram.write(len));
                    written.map_err(|error| self.size_error(error, len))?;
                }
            }
        }
        Ok(())
    }

    /// `SV_FindModelNumbers`: the last precache entry of each name.
    fn model_numbers(&self) -> ModelNumbers {
        let names = self.sim.mock.engine().precache_names(Precache::Model);
        let find = |wanted: &str| {
            names
                .iter()
                .rposition(|name| name == wanted)
                .and_then(|i| i32::try_from(i).ok())
                .unwrap_or(-1)
        };
        ModelNumbers {
            nail: find("progs/spike.mdl"),
            supernail: find("progs/s_spike.mdl"),
            player: find("progs/player.mdl"),
        }
    }

    /// Whether edict `n` touches a leaf `pvs` has: `if (pvs[ent->leafnums[i] >> 3] & (1 <<
    /// (ent->leafnums[i]&7) ))`.
    fn touches(&self, n: usize, pvs: &[u8]) -> bool {
        self.sim.collision.leafs_of(n).iter().any(|&leaf| {
            usize::try_from(leaf).ok().is_some_and(|leaf| {
                pvs.get(leaf >> BYTE_SHIFT)
                    .is_some_and(|byte| byte & (1 << (leaf & BIT_MASK)) != 0)
            })
        })
    }

    /// Slot `slot`'s userinfo, empty for a slot the world does not have.
    fn userinfo(&self, slot: InfoSlot) -> &InfoString {
        self.sim
            .mock
            .engine()
            .cvars
            .info()
            .table(InfoTable::User(slot))
    }

    /// `SV_FullClientUpdate (client, buf)`'s bytes (QW-13.5): 24 and the userinfo without its
    /// keys starting `_`.
    fn full_client_update_bytes(&self, slot: InfoSlot) -> usize {
        let mut info = self.userinfo(slot).clone();
        info.remove_prefixed_keys(b'_');
        FULL_CLIENT_UPDATE_BYTES.saturating_add(info.as_bytes().len())
    }

    /// `SV_FullClientUpdate (client, &sv.reliable_datagram)` (QW-13.5).
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn full_client_update_all(&mut self, id: ClientId) -> Result<(), RunError> {
        let len = self.full_client_update_bytes(id.info_slot());
        self.append_quake_world(MessageDest::All, len)
    }

    /// `SV_UpdateToReliableMessages` (QW-13.5): for each spawned client, its details to
    /// everyone when it has just connected, its frags to every connected client when they
    /// changed, and its gravity and speed limit to itself when its edict's changed; then the
    /// server's reliable datagram to every connected client and its datagram, unless it
    /// overflowed, to every spawned one, and both emptied.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn update_to_reliable(&mut self) -> Result<(), RunError> {
        let ids: Vec<ClientId> = self.sim.messages.clients.max().ids().collect();
        for &id in &ids {
            if !self
                .sim
                .messages
                .clients
                .get(id)
                .is_some_and(ClientSlot::is_spawned)
            {
                continue;
            }
            let sendinfo = self
                .client_link_mut(id)
                .is_some_and(|link| core::mem::take(&mut link.sendinfo));
            if sendinfo {
                self.full_client_update_all(id)?;
            }
            let frags = self.float(id.edict(), "frags");
            let old = self
                .sim
                .messages
                .clients
                .get(id)
                .map_or(0, |slot| slot.old_frags);
            // `host_client->old_frags != host_client->edict->v.frags`, the int made a float.
            #[expect(
                clippy::float_cmp,
                reason = "spec QW-13.5: the frags are compared exactly, as floats"
            )]
            let changed = int_to_float(old) != frags;
            if changed {
                for &other in &ids {
                    if self
                        .sim
                        .messages
                        .clients
                        .get(other)
                        .is_some_and(ClientSlot::is_active)
                    {
                        self.reliable_block(other, UPDATEFRAGS_BYTES, UPDATEFRAGS_BYTES)?;
                    }
                }
                if let Some(slot) = self.sim.messages.clients.get_mut(id) {
                    slot.old_frags = float_to_int(frags);
                }
            }
            self.update_move_limits(id)?;
        }
        let buffers = self.sim.mock.engine().buffers;
        let datagram = if buffers.unreliable_overflowed {
            0
        } else {
            buffers.unreliable
        };
        for &id in &ids {
            let Some(slot) = self.sim.messages.clients.get(id) else {
                continue;
            };
            if !slot.is_active() {
                continue;
            }
            let spawned = slot.is_spawned();
            if let Some(link) = self.client_link_mut(id) {
                link.check_block(buffers.reliable);
            }
            self.reliable_write(id, buffers.reliable)?;
            if spawned {
                let written = self
                    .client_link_mut(id)
                    .map_or(Ok(()), |link| link.datagram.write(datagram));
                written.map_err(|error| self.size_error(error, datagram))?;
            }
        }
        let buffers = &mut self.sim.mock.engine_mut().buffers;
        buffers.unreliable = 0;
        buffers.unreliable_overflowed = false;
        buffers.reliable = 0;
        let messages = &mut self.sim.messages;
        messages.datagram.clear();
        messages.reliable_datagram.clear();
        Ok(())
    }

    /// `SV_UpdateToReliableMessages`' `maxspeed/entgravity changes` (QW-11.4, QW-13.5): each
    /// spawned client's move takes its edict's `gravity` and `maxspeed` when the progs has the
    /// fields and they changed, each sent to it.
    fn update_move_limits(&mut self, id: ClientId) -> Result<(), RunError> {
        let player = id.edict();
        let gravity = self.progs_field(player, "gravity").map(Slot::as_f32);
        let maxspeed = self.progs_field(player, "maxspeed").map(Slot::as_f32);
        let Some(state) = self
            .sim
            .messages
            .clients
            .get_mut(id)
            .and_then(ClientSlot::quake_world_mut)
        else {
            return Ok(());
        };
        let mut sends = 0_usize;
        #[expect(
            clippy::float_cmp,
            reason = "spec QW-11.4: `host_client->entgravity != val->_float`, exactly"
        )]
        if let Some(gravity) = gravity
            && state.entgravity != gravity
        {
            state.entgravity = gravity;
            sends = sends.saturating_add(1);
        }
        #[expect(
            clippy::float_cmp,
            reason = "spec QW-11.4: `host_client->maxspeed != val->_float`, exactly"
        )]
        if let Some(maxspeed) = maxspeed
            && state.maxspeed != maxspeed
        {
            state.maxspeed = maxspeed;
            sends = sends.saturating_add(1);
        }
        for _ in 0..sends {
            self.reliable_block(id, MOVE_LIMIT_BYTES, MOVE_LIMIT_BYTES)?;
        }
        Ok(())
    }

    /// `SV_SendClientDatagram (client)` (QW-13.6): the client's data, the players and entities
    /// it can see and what was multicast to it, in a message of [`MAX_DATAGRAM`] that is
    /// emptied when it overflows; its stats to its reliable message when the netchan can take
    /// one; then the packet, `None` when the reliable message overflowed.
    ///
    /// # Errors
    ///
    /// `SV_Error` for an entity numbered 512 or more, and `SV_ModelIndex`'s for a weapon model
    /// not precached.
    pub(crate) fn send_client_datagram(
        &mut self,
        id: ClientId,
        realtime: f64,
    ) -> Result<Option<Packet>, RunError> {
        let mut msg = SizeBuf::new(MAX_DATAGRAM, OnOverflow::Clear);
        let len = self.client_data_bytes(id);
        self.datagram_write(&mut msg, len)?;
        self.entities_to_client(id, &mut msg)?;
        let held = self.client_link(id).map(|link| &link.datagram);
        let copied = held.filter(|d| !d.overflowed()).map_or(0, SizeBuf::len);
        self.datagram_write(&mut msg, copied)?;
        if let Some(link) = self.client_link_mut(id) {
            link.datagram.clear();
        }
        if self
            .client_link(id)
            .is_some_and(|link| link.netchan.can_reliable(realtime))
        {
            self.update_client_stats(id)?;
        }
        if msg.overflowed() {
            msg.clear();
        }
        Ok(self
            .client_link_mut(id)
            .and_then(|link| link.netchan.transmit(msg.len(), realtime)))
    }

    /// `len` bytes to the datagram `msg`.
    fn datagram_write(&self, msg: &mut SizeBuf, len: usize) -> Result<(), RunError> {
        msg.write(len).map_err(|error| self.size_error(error, len))
    }

    /// `SV_WriteClientdataToMessage` (QW-13.6): the chokes since the last datagram, a hit's
    /// damage and a set view angle, each cleared once written.
    fn client_data_bytes(&mut self, id: ClientId) -> usize {
        let ent = id.edict();
        let mut bytes = 0_usize;
        let choked = self
            .client_link_mut(id)
            .map_or(0, |link| core::mem::take(&mut link.chokecount));
        if choked != 0 {
            bytes = bytes.saturating_add(CHOKECOUNT_BYTES);
        }
        if self.float(ent, "dmg_take") != 0.0 || self.float(ent, "dmg_save") != 0.0 {
            bytes = bytes.saturating_add(DAMAGE_BYTES);
            self.set_float(ent, "dmg_take", 0.0);
            self.set_float(ent, "dmg_save", 0.0);
        }
        if self.float(ent, "fixangle") != 0.0 {
            bytes = bytes.saturating_add(SETANGLE_BYTES);
            self.set_float(ent, "fixangle", 0.0);
        }
        bytes
    }

    /// `SV_WriteEntitiesToClient` (QW-13.6): the players, then the other entities with a
    /// model that touch a leaf of the fat PVS at the client's eye, each from its baseline, at
    /// most 64, then the nails, at most 32.
    fn entities_to_client(&mut self, id: ClientId, msg: &mut SizeBuf) -> Result<(), RunError> {
        let clent = id.edict();
        let [ox, oy, oz] = self.vector(clent, "origin");
        let [vx, vy, vz] = self.vector(clent, "view_ofs");
        let pvs = self.sim.messages.vis.fat_pvs([ox + vx, oy + vy, oz + vz]);
        let numbers = self.model_numbers();
        let players = self.players_bytes(id, &pvs, &numbers);
        self.datagram_write(msg, players)?;
        let count = self.context.machine_view().edicts().num_edicts();
        let mut entities = 0_usize;
        let mut nails = 0_usize;
        let mut bytes = PACKETENTITIES_BYTES;
        for e in FIRST_ENTITY..count {
            let modelindex = self.float(e, "modelindex");
            if modelindex == 0.0 || self.string_text(self.entity_raw(e, "model")).is_empty() {
                continue;
            }
            if !self.touches(e, &pvs) {
                continue;
            }
            let index = float_to_int(modelindex);
            #[expect(
                clippy::float_cmp,
                reason = "spec QW-13.6: `ent->v.modelindex != sv_nailmodel`, the int made a float"
            )]
            let nail = modelindex == int_to_float(numbers.nail)
                || modelindex == int_to_float(numbers.supernail);
            if nail {
                nails = nails.saturating_add(1).min(MAX_NAILS);
                continue;
            }
            if entities == MAX_PACKET_ENTITIES {
                continue;
            }
            entities = entities.saturating_add(1);
            if e >= MAX_DELTA_NUMBER {
                return Err(self.context.run_error(qc_vm::ErrorKind::Fatal {
                    message: "Entity number >= 512".to_owned(),
                }));
            }
            let state = EntityState {
                origin: self.vector(e, "origin"),
                angles: self.vector(e, "angles"),
                modelindex: index,
                frame: float_to_int(self.float(e, "frame")),
                colormap: float_to_int(self.float(e, "colormap")),
                skin: float_to_int(self.float(e, "skin")),
                effects: float_to_int(self.float(e, "effects")),
            };
            let baseline = self
                .sim
                .messages
                .baselines
                .get(e)
                .copied()
                .unwrap_or_default();
            bytes = bytes.saturating_add(state.delta_bytes(&baseline));
        }
        bytes = bytes.saturating_add(END_OF_ENTITIES);
        if nails != 0 {
            bytes = bytes
                .saturating_add(NAILS_HEADER)
                .saturating_add(nails.saturating_mul(NAIL_BYTES));
        }
        self.datagram_write(msg, bytes)
    }

    /// `SV_WritePlayersToClient` (QW-13.6): each spawned client's `svc_playerinfo` to client
    /// `id`, its own always, the one it tracks as a spectator always (QW-13.13), another's
    /// when it is a player touching a leaf of `pvs`; its time and last command for another
    /// player, its velocity, model, skin and effects when they are not the usual, and its own
    /// or the tracked one's weapon frame; a spectator's velocity alone.
    fn players_bytes(&self, id: ClientId, pvs: &[u8], numbers: &ModelNumbers) -> usize {
        let clent = id.edict();
        let tracked = self
            .sim
            .messages
            .clients
            .get(id)
            .and_then(ClientSlot::quake_world)
            .and_then(|state| state.spec_track);
        let mut bytes = 0_usize;
        for j in self.sim.messages.clients.max().ids() {
            let Some(cl) = self.sim.messages.clients.get(j) else {
                continue;
            };
            let Some(state) = cl.quake_world() else {
                continue;
            };
            if !state.connection.is_spawned() {
                continue;
            }
            let ent = j.edict();
            let spectator = state.role == Role::Spectator;
            // "ZOID visibility tracking": `!(client->spec_track && client->spec_track - 1 ==
            // j)`.
            let is_tracked = tracked == Some(j);
            if ent != clent && !is_tracked && (spectator || !self.touches(ent, pvs)) {
                continue;
            }
            let velocity = self.vector(ent, "velocity");
            let moving = velocity.iter().filter(|&&v| v != 0.0).count();
            let mut len = PLAYERINFO_BYTES.saturating_add(moving.saturating_mul(SHORT));
            // `if (client->spec_track && client->spec_track - 1 == j && ent->v.weaponframe)
            // pflags |= PF_WEAPONFRAME;`, after a spectator's flags are cut to its velocity,
            // and once with the client's own.
            let tracked_frame = is_tracked && self.float(ent, "weaponframe") != 0.0;
            if spectator {
                if tracked_frame {
                    len = len.saturating_add(1);
                }
                bytes = bytes.saturating_add(len);
                continue;
            }
            #[expect(
                clippy::float_cmp,
                reason = "spec QW-13.6: `ent->v.modelindex != sv_playermodel`, the int made a float"
            )]
            let other_model = self.float(ent, "modelindex") != int_to_float(numbers.player);
            for sent in [
                other_model,
                self.float(ent, "skin") != 0.0,
                self.float(ent, "effects") != 0.0,
            ] {
                if sent {
                    len = len.saturating_add(1);
                }
            }
            if ent == clent {
                if self.float(ent, "weaponframe") != 0.0 {
                    len = len.saturating_add(1);
                }
            } else {
                if tracked_frame {
                    len = len.saturating_add(1);
                }
                let mut cmd = state.lastcmd;
                if self.float(ent, "health") <= 0.0 {
                    // "don't show the corpse looking around...", which sets `angles[0]`
                    // twice and leaves `angles[2]`.
                    cmd.angles[0] = 0.0;
                    cmd.angles[1] = self.vector(ent, "angles")[1];
                }
                cmd.buttons = 0;
                cmd.impulse = 0;
                // `msec`, then the command.
                len = len.saturating_add(1).saturating_add(cmd.delta_bytes());
            }
            bytes = bytes.saturating_add(len);
        }
        bytes
    }

    /// `SV_UpdateClientStats` (QW-13.7): each stat of the client's edict, or for a spectator
    /// tracking a client that client's (QW-13.13), that changed since it was last sent, a
    /// byte for 0 to 255 and a long for any other.
    fn update_client_stats(&mut self, id: ClientId) -> Result<(), RunError> {
        let state = self
            .sim
            .messages
            .clients
            .get(id)
            .and_then(ClientSlot::quake_world);
        let spectator = state.is_some_and(|state| state.role == Role::Spectator);
        // `if (client->spectator && client->spec_track > 0) ent =
        // svs.clients[client->spec_track - 1].edict;`
        let ent = match state.and_then(|state| state.spec_track) {
            Some(tracked) if spectator => tracked.edict(),
            _ => id.edict(),
        };
        let mut stats = [0_i32; MAX_CL_STATS];
        let weapon = self.model_index(&self.string_text(self.entity_raw(ent, "weaponmodel")))?;
        let serverflags = float_to_int(self.global("serverflags").as_f32());
        let items = float_to_int(self.float(ent, "items"))
            | serverflags.wrapping_shl(SERVERFLAGS_SHIFT.unsigned_abs());
        for (stat, value) in [
            (STAT_HEALTH, float_to_int(self.float(ent, "health"))),
            (STAT_WEAPON, weapon),
            (STAT_AMMO, float_to_int(self.float(ent, "currentammo"))),
            (STAT_ARMOR, float_to_int(self.float(ent, "armorvalue"))),
            (STAT_SHELLS, float_to_int(self.float(ent, "ammo_shells"))),
            (STAT_NAILS, float_to_int(self.float(ent, "ammo_nails"))),
            (STAT_ROCKETS, float_to_int(self.float(ent, "ammo_rockets"))),
            (STAT_CELLS, float_to_int(self.float(ent, "ammo_cells"))),
            (STAT_ITEMS, items),
        ] {
            if let Some(slot) = stats.get_mut(stat) {
                *slot = value;
            }
        }
        if !spectator && let Some(slot) = stats.get_mut(STAT_ACTIVEWEAPON) {
            *slot = float_to_int(self.float(ent, "weapon"));
        }
        let mut sends = Vec::new();
        if let Some(link) = self.client_link_mut(id) {
            for (sent, now) in link.stats.iter_mut().zip(stats) {
                if *sent != now {
                    *sent = now;
                    sends.push(if (0..=STAT_BYTE_MAX).contains(&now) {
                        UPDATESTAT_BYTES
                    } else {
                        UPDATESTATLONG_BYTES
                    });
                }
            }
        }
        for len in sends {
            self.reliable_block(id, len, len)?;
        }
        Ok(())
    }

    /// `len` bytes to client `id`'s reliable message itself, past the backbuffers, as the
    /// signon replies write: "These functions are written to not overflow".
    fn message_write(&mut self, id: ClientId, len: usize) -> Result<(), RunError> {
        let written = self
            .client_link_mut(id)
            .map_or(Ok(()), |link| link.netchan.message.write(len));
        written.map_err(|error| self.size_error(error, len))
    }

    /// The signon replies' `if (host_client->num_backbuf) { host_client->num_backbuf = 0;
    /// SZ_Clear(&host_client->netchan.message); }`.
    fn drop_backbufs_for_reply(&mut self, id: ClientId) {
        if let Some(link) = self.client_link_mut(id) {
            link.drop_backbufs();
        }
    }

    /// `SV_New_f` (QW-13.8): nothing for a spawned client; otherwise the server's data, the
    /// CD track and the serverinfo to its reliable message.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn new_reply(&mut self, id: ClientId) -> Result<(), RunError> {
        if self
            .sim
            .messages
            .clients
            .get(id)
            .is_some_and(ClientSlot::is_spawned)
        {
            return Ok(());
        }
        let engine = self.sim.mock.engine_mut();
        let gamedir = engine
            .cvars
            .info_mut()
            .value_for_key(InfoTable::Server, b"*gamedir")
            .text()
            .len();
        engine.sync_info_buffers();
        let gamedir = if gamedir == 0 { b"qw".len() } else { gamedir };
        let info = engine
            .cvars
            .info()
            .table(InfoTable::Server)
            .as_bytes()
            .len();
        self.drop_backbufs_for_reply(id);
        let level = c_len(&self.string_text(self.entity_raw(0, "message")));
        let serverdata = SERVERDATA_BYTES
            .saturating_add(gamedir)
            .saturating_add(level)
            .saturating_add(SERVERDATA_STRINGS);
        self.message_write(id, serverdata)?;
        self.message_write(id, CDTRACK_BYTES)?;
        let stufftext = SVC
            .saturating_add(FULLSERVERINFO_TEXT)
            .saturating_add(info)
            .saturating_add(NUL);
        self.message_write(id, stufftext)
    }

    /// `SV_Soundlist_f` or `SV_Modellist_f` from entry `n` (QW-13.8): the names after it
    /// while the message holds less than half its size, then the next entry to ask for, 0
    /// after the last.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn list_reply(
        &mut self,
        id: ClientId,
        list: PrecacheList,
        n: usize,
    ) -> Result<(), RunError> {
        self.drop_backbufs_for_reply(id);
        let kind = match list {
            PrecacheList::Sounds => Precache::Sound,
            PrecacheList::Models => Precache::Model,
        };
        let names: Vec<usize> = self
            .sim
            .mock
            .engine()
            .precache_names(kind)
            .iter()
            .skip(n.saturating_add(1))
            .map(String::len)
            .collect();
        self.message_write(id, SVC.saturating_add(1))?;
        for len in names {
            let held = self
                .client_link(id)
                .map_or(0, |link| link.netchan.message.len());
            if held >= LIST_STOP {
                break;
            }
            self.message_write(id, len.saturating_add(NUL))?;
        }
        self.message_write(id, LIST_ENDS.saturating_sub(SVC).saturating_sub(1))
    }

    /// `SV_PreSpawn_f`'s reply for signon buffer `buf` (QW-13.8): the buffer, then the
    /// command to ask for the next or to spawn.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn prespawn_reply(
        &mut self,
        id: ClientId,
        buf: usize,
        spawncount: i32,
    ) -> Result<(), RunError> {
        self.drop_backbufs_for_reply(id);
        let buffers = self.sim.mock.engine().buffers;
        let count = buffers.extra_signon_buffers.saturating_add(1);
        let size = if buf == buffers.extra_signon_buffers {
            buffers.signon
        } else {
            buffers
                .quake_world_signon_sizes
                .get(buf)
                .copied()
                .unwrap_or(0)
        };
        self.message_write(id, size)?;
        let next = buf.saturating_add(1);
        let text = if next == count {
            format!("cmd spawn {spawncount} 0\n")
        } else {
            format!("cmd prespawn {spawncount} {next}\n")
        };
        self.message_write(id, SVC.saturating_add(text.len()).saturating_add(NUL))
    }

    /// The number of signon buffers, `sv.num_signon_buffers`.
    pub(crate) fn signon_buffers(&self) -> usize {
        self.sim
            .mock
            .engine()
            .buffers
            .extra_signon_buffers
            .saturating_add(1)
    }

    /// `SV_Spawn_f`'s reply (QW-13.8): the message emptied, each client's details from slot
    /// `n`, the 64 lightstyles, four level stats and `skins`.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn spawn_reply(&mut self, id: ClientId, n: usize) -> Result<(), RunError> {
        if let Some(link) = self.client_link_mut(id) {
            link.netchan.message.clear();
        }
        // Every one of `MAX_CLIENTS` slots, whether the world has it or not.
        for other in (n..MAX_CLIENTS).map(InfoSlot::new) {
            let estimate =
                FULL_CLIENT_UPDATE_BYTES.saturating_add(self.userinfo(other).as_bytes().len());
            let len = self.full_client_update_bytes(other);
            self.reliable_block(id, estimate, len)?;
        }
        let styles: Vec<Option<usize>> = self
            .sim
            .mock
            .engine()
            .lightstyles
            .iter()
            .take(MAX_LIGHTSTYLES)
            .map(|style| style.as_ref().map(String::len))
            .collect();
        for style in styles {
            let estimate = style.map_or(NO_STYLE_ESTIMATE, |len| {
                len.saturating_add(LIGHTSTYLE_EXTRA)
            });
            let len = style.unwrap_or(0).saturating_add(LIGHTSTYLE_EXTRA);
            self.reliable_block(id, estimate, len)?;
        }
        for _ in 0..SPAWN_STATS {
            self.reliable_block(id, UPDATESTATLONG_BYTES, UPDATESTATLONG_BYTES)?;
        }
        if let Some(link) = self.client_link_mut(id) {
            link.stats = [0; MAX_CL_STATS];
        }
        self.reliable_block(id, SKINS_BYTES, SKINS_BYTES)
    }

    /// `SV_Begin_f`'s messages once the client has begun (QW-13.8): a warning to everyone
    /// when its `pmodel` or `emodel` is not the server's checksum of the model, and for a
    /// paused server the pause and its print.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn begin_reply(&mut self, id: ClientId, models: (u32, u32)) -> Result<(), RunError> {
        let checks = self.sim.quakeworld.model_checks;
        if models.0 != u32::from(checks.player) || models.1 != u32::from(checks.eyes) {
            let mut text = self
                .sim
                .messages
                .clients
                .get(id)
                .map_or_default(|slot| slot.name.clone());
            text.extend_from_slice(b" WARNING: non standard player/eyes model detected\n");
            self.broadcast_print_quakeworld(PRINT_HIGH, &text)?;
        }
        if self.sim.paused {
            self.reliable_block(id, SETPAUSE_BYTES, SETPAUSE_BYTES)?;
            self.client_print(id, PRINT_HIGH, b"Server is paused.\n")?;
        }
        Ok(())
    }

    /// `SV_TogglePause (msg)` (QW-9.7): the server paused or unpaused, `msg` printed to every
    /// slot not free, `SV_BroadcastPrintf (PRINT_HIGH, "%s", msg);`, and `svc_setpause` with
    /// the new state to each, `ClientReliableWrite_Begin (cl, svc_setpause, 2);`.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn toggle_pause_quakeworld(&mut self, msg: &[u8]) -> Result<(), RunError> {
        self.sim.paused = !self.sim.paused;
        self.broadcast_print_quakeworld(PRINT_HIGH, msg)?;
        let ids: Vec<ClientId> = self.sim.messages.clients.max().ids().collect();
        for id in ids {
            self.reliable_block(id, SETPAUSE_BYTES, SETPAUSE_BYTES)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
