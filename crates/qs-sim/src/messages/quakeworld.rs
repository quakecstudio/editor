// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_send.c, Con_Printf, SV_FlushRedirect, SV_PrintToClient, SV_ClientPrintf, SV_BroadcastPrintf, SV_Multicast, SV_StartSound, SV_FindModelNumbers, SV_WriteClientdataToMessage, SV_UpdateClientStats, SV_SendClientDatagram, SV_UpdateToReliableMessages, SV_SendClientMessages
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_ents.c, SV_AddNailUpdate, SV_EmitNailUpdate, SV_WriteDelta, SV_EmitPacketEntities, SV_WritePlayersToClient, SV_WriteEntitiesToClient
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_main.c, SV_FullClientUpdate, SV_FullClientUpdateToClient
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_user.c, SV_New_f, SV_Soundlist_f, SV_Modellist_f, SV_PreSpawn_f, SV_Spawn_f, SV_Begin_f, SV_TogglePause
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/sv_init.c, SV_CalcPHS, SV_FlushSignon, SV_CreateBaseline
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/server/pr_cmds.c, PF_bprint, PF_sprint, PF_centerprint, PF_stuffcmd, PF_lightstyle, PF_dprint, PF_ambientsound, PF_makestatic, PF_WriteByte, PF_WriteChar, PF_WriteShort, PF_WriteLong, PF_WriteAngle, PF_WriteCoord, PF_WriteString, PF_WriteEntity, PF_multicast

//! What QuakeWorld's server sends each client (`docs/spec/quakeworld.md`, QW-13): its
//! reliable messages and datagrams as id's server writes them, byte for byte, in the server's
//! own buffers, `sv.datagram`, `sv.reliable_datagram`, `sv.multicast` and the signon buffers,
//! and in each client's.

use qc_builtins::EngineProfile;
use qc_builtins::FatalError;
use qc_builtins::engine_state::{MessageDest, Precache};
use qc_builtins::info::{InfoString, InfoTable};
use qc_builtins::userinfo::ClientSlot as InfoSlot;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{double_to_float, double_to_int, float_to_int, int_to_float};
use qs_units::Vec3;

use super::builtins::SoundStart;
use super::{BIT_MASK, BYTE_SHIFT, Baseline, MAX_LIGHTSTYLES, ORIGIN_TOLERANCE, Vis};
use crate::builtins::{PARM0, PARM1, PARM2, PARM3};
use crate::clients::connection::{MAX_MSGLEN, Msg, OnOverflow, SizeBuf, SizeError};
use crate::clients::connection::{NetAdr, Shown};
use crate::clients::{ClientId, ClientSlot, Lifecycle, Link, NO_PING, Role};
use crate::collision::Solid;
use crate::physics::quakeworld::QuakeWorldServer;
use crate::player::motion::PLAYER_FEET;
use crate::pmove::MoveCmd;
use crate::protocol::quakeworld::{
    A2C_PRINT, MAX_CL_STATS, MAX_CLIENTS, MAX_PACKET_ENTITIES, OUT_OF_BAND, PF_COMMAND, PF_DEAD,
    PF_EFFECTS, PF_GIB, PF_MODEL, PF_MSEC, PF_SKINNUM, PF_VELOCITY1, PF_VELOCITY2, PF_VELOCITY3,
    PF_WEAPONFRAME, PROTOCOL_VERSION, SND_ATTENUATION, SND_VOLUME, STAT_ACTIVEWEAPON, STAT_AMMO,
    STAT_ARMOR, STAT_CELLS, STAT_HEALTH, STAT_ITEMS, STAT_MONSTERS, STAT_NAILS, STAT_ROCKETS,
    STAT_SECRETS, STAT_SHELLS, STAT_TOTALMONSTERS, STAT_TOTALSECRETS, STAT_WEAPON, SVC_CDTRACK,
    SVC_CENTERPRINT, SVC_CHOKECOUNT, SVC_DAMAGE, SVC_DELTAPACKETENTITIES, SVC_ENTGRAVITY,
    SVC_LIGHTSTYLE, SVC_MAXSPEED, SVC_MODELLIST, SVC_NAILS, SVC_PACKETENTITIES, SVC_PLAYERINFO,
    SVC_PRINT, SVC_SERVERDATA, SVC_SERVERINFO, SVC_SETANGLE, SVC_SETPAUSE, SVC_SOUND,
    SVC_SOUNDLIST, SVC_SPAWNBASELINE, SVC_SPAWNSTATIC, SVC_SPAWNSTATICSOUND, SVC_STUFFTEXT,
    SVC_UPDATEENTERTIME, SVC_UPDATEFRAGS, SVC_UPDATEPING, SVC_UPDATEPL, SVC_UPDATESTAT,
    SVC_UPDATESTATLONG, SVC_UPDATEUSERINFO, U_ANGLE1, U_ANGLE2, U_ANGLE3, U_COLORMAP, U_EFFECTS,
    U_FRAME, U_MODEL, U_MOREBITS, U_ORIGIN1, U_ORIGIN2, U_ORIGIN3, U_REMOVE, U_SKIN, U_SOLID,
};
use crate::server::ServerCall;

/// `0.5*(other->v.mins[i] + other->v.maxs[i])`, the middle of a box, in double.
const CENTRE: f64 = 0.5;
/// `PRINT_HIGH`, the level of the server's own prints.
pub(crate) const PRINT_HIGH: i32 = 2;
/// `outputbuf[8000]`, the text a user command's prints gather before they are sent.
const REDIRECT_BUFFER: usize = 8000;
/// `svc_print`, its level and the string's NUL, `strlen(string)+3`.
const PRINT_EXTRA: usize = 3;
/// `svc_centerprint` or `svc_stufftext` and the string's NUL, `2 + strlen(s)`.
const TEXT_EXTRA: usize = 2;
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
/// `ClientReliableWrite_Begin (host_client, svc_stufftext, 8)` for `skins\n`.
const SKINS_BYTES: usize = 8;
/// `SV_FullClientUpdateToClient`'s estimate, `24 + strlen(client->userinfo)`.
const FULL_CLIENT_UPDATE_ESTIMATE: usize = 24;
/// `MAX_MSGLEN/2`: a list reply stops once the message holds this much.
const LIST_STOP: usize = MAX_MSGLEN.div_euclid(2);
/// `DEFAULT_SOUND_PACKET_VOLUME`.
const DEFAULT_VOLUME: i32 = 255;
/// `PF_sound`'s `volume = G_FLOAT(OFS_PARM3) * 255;` and `PF_ambientsound`'s `vol*255`.
const VOLUME_SCALE: f32 = 255.0;
/// `attenuation*64`, a sound's attenuation as a byte.
const ATTENUATION_SCALE: f32 = 64.0;
/// A sound channel's flag that breaks the PHS and is reliable, `channel & 8`.
const CHANNEL_RELIABLE: i32 = 8;
/// `channel &= 7`.
const CHANNEL_MASK: i32 = 7;
/// `(ent<<3) | channel`.
const CHANNEL_SHIFT: u32 = 3;
/// The PHS's reach, `if (Length(delta) <= 1024) goto inrange;`.
const PHS_RANGE: f32 = 1024.0;
/// `msg_entity`'s client: `MSG_ONE`.
const MSG_ONE: f32 = 1.0;
/// `#define MSG_BROADCAST 0 // unreliable to all` (`QW/server/pr_cmds.c`).
const MSG_BROADCAST: i32 = 0;
/// `#define MSG_ALL 2 // reliable to all`.
const MSG_ALL: i32 = 2;
/// `#define MSG_INIT 3 // write to the init string`.
const MSG_INIT: i32 = 3;
/// `#define MSG_MULTICAST 4 // for multicast()`.
const MSG_MULTICAST: i32 = 4;
/// `PF_stuffcmd`'s text that drops its client.
const DISCONNECT: &[u8] = b"disconnect\n";
/// The first edict after the clients', `MAX_CLIENTS+1`.
const FIRST_ENTITY: usize = MAX_CLIENTS + 1;
/// `(int)pr_global_struct->serverflags << 28`, the sigils in the items stat.
const SERVERFLAGS_SHIFT: u32 = 28;
/// The highest stat value sent as a byte.
const STAT_BYTE_MAX: i32 = 255;
/// `msec`'s most, `if (msec > 255) msec = 255;`.
const MSEC_MAX: i32 = 255;
/// Milliseconds in a second, `msec = 1000*(sv.time - cl->localtime);`.
const MS_PER_SECOND: f64 = 1000.0;
/// `if (ent->v.mins[2] != -24) pflags |= PF_GIB;`.
const PLAYER_MINS_Z: f32 = -PLAYER_FEET;
/// `client.spectator`'s bit in `SV_New_f`'s player number, `playernum |= 128;`.
const SPECTATOR_BIT: i32 = 128;
/// `MAX_DATAGRAM`, the size of a client's datagram and of the message `SV_SendClientDatagram`
/// builds.
const MAX_DATAGRAM: usize = 1450;
/// `SV_WriteDelta`'s `if (to->number >= 512) SV_Error ("Entity number >= 512");`.
const MAX_DELTA_NUMBER: usize = 512;
/// The number standing for the end of a list, `9999`.
const PAST_THE_END: usize = 9999;
/// `MAX_NAILS`.
const MAX_NAILS: usize = 32;
/// A nail's coordinate bias and step, `(int)(ent->v.origin[0]+4096)>>1`.
const NAIL_BIAS: f32 = 4096.0;
/// A nail's pitch in sixteenths of a turn, `(int)(16*ent->v.angles[0]/360)&15`.
const NAIL_PITCH_STEPS: f32 = 16.0;
/// A nail's yaw in 256ths of a turn, `(int)(256*ent->v.angles[1]/360)&255`.
const NAIL_YAW_STEPS: f32 = 256.0;
/// A turn in degrees.
const FULL_TURN: f32 = 360.0;
/// `&15`.
const NIBBLE: i32 = 15;
/// `&255`.
const BYTE: i32 = 255;
/// A nail's 12-bit fields: `(x>>8) | (y<<4)`, `y>>4`.
const NIBBLE_SHIFT: u32 = 4;
const BYTE_SHIFT_BITS: u32 = 8;
/// `bits&255`, the low byte of an entity's bits.
const LOW_BITS: i32 = 255;
/// `bits & 511`, the bits that need the second byte.
const MORE_BITS_MASK: i32 = 511;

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

/// Where the prints being gathered go, `sv_redirected`, and `outputbuf` (QW-13.2, QW-21.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Redirect {
    to: RedirectTo,
    held: Vec<u8>,
}

/// `sv_redirected`'s `RD_CLIENT` and `RD_PACKET`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RedirectTo {
    /// The client whose user command is running (QW-13.2).
    Client(ClientId),
    /// The address an out-of-band `status` or `rcon` came from (QW-21.3).
    Packet(NetAdr),
}

impl Redirect {
    /// `SV_BeginRedirect (rd)`: `outputbuf[0] = 0;`.
    pub(crate) const fn begin(to: RedirectTo) -> Self {
        Self {
            to,
            held: Vec::new(),
        }
    }

    /// `SV_FlushRedirect`'s packet for `RD_PACKET` (QW-21.3): the out-of-band header,
    /// `A2C_PRINT` and `outputbuf` with its 0, `NET_SendPacket (strlen(send)+1, send,
    /// net_from);`, and `outputbuf` emptied.
    fn packet(&mut self) -> Vec<u8> {
        let mut packet = OUT_OF_BAND.to_vec();
        packet.push(A2C_PRINT);
        packet.append(&mut self.held);
        packet.push(0);
        packet
    }
}

impl QuakeWorldServer {
    /// `Con_Printf` of `text` under `RD_PACKET` (QW-21.3): added to `outputbuf`, which is
    /// sent first when the two would not fit; false, with nothing done, under any other
    /// redirect or none.
    pub(crate) fn print_to_packet(&mut self, text: &[u8]) -> bool {
        let Some(redirect) = &mut self.redirect else {
            return false;
        };
        let RedirectTo::Packet(to) = redirect.to else {
            return false;
        };
        let text = text.get(..c_len(text)).unwrap_or_default();
        if text.len().saturating_add(redirect.held.len()) > REDIRECT_BUFFER.saturating_sub(1) {
            let packet = redirect.packet();
            self.send_packet(to, packet);
        }
        if let Some(redirect) = &mut self.redirect {
            redirect.held.extend_from_slice(text);
        }
        true
    }

    /// `SV_EndRedirect` under `RD_PACKET` (QW-21.3): what was gathered sent, an empty print
    /// when nothing was, and the redirect ended.
    pub(crate) fn end_packet_redirect(&mut self) {
        if let Some(mut redirect) = self.redirect.take()
            && let RedirectTo::Packet(to) = redirect.to
        {
            let packet = redirect.packet();
            self.send_packet(to, packet);
        }
    }
}

/// The server's own message buffers (QW-3.10), each `MAX_MSGLEN` bytes: `sv.datagram`, which
/// may overflow, `sv.reliable_datagram` and `sv.multicast`, which may not, and the signon
/// buffers, the last of them `sv.signon`, written to as the level spawns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QuakeWorldBuffers {
    pub(crate) datagram: SizeBuf,
    pub(crate) reliable_datagram: SizeBuf,
    pub(crate) multicast: SizeBuf,
    signon: Vec<SizeBuf>,
}

impl Default for QuakeWorldBuffers {
    fn default() -> Self {
        Self {
            datagram: SizeBuf::new(MAX_MSGLEN, OnOverflow::Clear),
            reliable_datagram: SizeBuf::new(MAX_MSGLEN, OnOverflow::Fail),
            multicast: SizeBuf::new(MAX_MSGLEN, OnOverflow::Fail),
            signon: vec![SizeBuf::new(MAX_MSGLEN, OnOverflow::Fail)],
        }
    }
}

impl QuakeWorldBuffers {
    /// The buffer `dest` names, `None` for `MSG_ONE`, a client's.
    fn of(&mut self, dest: MessageDest) -> Option<&mut SizeBuf> {
        match dest {
            MessageDest::Broadcast => Some(&mut self.datagram),
            MessageDest::All => Some(&mut self.reliable_datagram),
            MessageDest::Init => self.signon.last_mut(),
            MessageDest::Multicast => Some(&mut self.multicast),
            MessageDest::One => None,
        }
    }

    /// `SV_FlushSignon`'s new signon buffer, once `qc-builtins` has moved to it (QW-3.10).
    pub(crate) fn next_signon(&mut self) {
        self.signon.push(SizeBuf::new(MAX_MSGLEN, OnOverflow::Fail));
    }

    /// `sv.signon_buffers[buf]` up to its size, empty past the last.
    pub(crate) fn signon(&self, buf: usize) -> &[u8] {
        self.signon.get(buf).map_or(&[], SizeBuf::data)
    }

    /// `sv.num_signon_buffers`.
    pub(crate) fn signon_buffers(&self) -> usize {
        self.signon.len()
    }
}

impl Vis {
    /// `SV_CalcPHS` (QW-13.4): each leaf's PHS, its PVS row with the PVS row of every leaf it
    /// sees OR-ed in; a bit `j` of a row stands for leaf `j + 1`, and a leaf past the last is
    /// passed over, `if (index >= num) continue;`.
    pub(crate) fn calc_phs(&mut self) {
        let num = self.pvs.len();
        let pvs: Vec<Vec<u8>> = (0..num).filter_map(|leaf| self.pvs.row(leaf)).collect();
        let mut phs = Vec::with_capacity(num);
        for scan in &pvs {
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
                    if let Some(src) = pvs.get(index) {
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
    fn sees(&self, row: &[u8], before: Option<&[u8]>, point: Vec3) -> bool {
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

/// `strlen`: the bytes before the first NUL.
fn c_len(text: &[u8]) -> usize {
    text.iter().position(|&b| b == 0).unwrap_or(text.len())
}

/// What `SV_WriteEntitiesToClient` copies of an entity, `entity_state_t` (QW-13.6): what a
/// client's frame keeps of each entity it was sent, for the next to be sent as a delta from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct EntityState {
    pub(crate) number: usize,
    pub(crate) flags: i32,
    pub(crate) origin: [f32; 3],
    pub(crate) angles: [f32; 3],
    pub(crate) modelindex: i32,
    pub(crate) frame: i32,
    pub(crate) colormap: i32,
    pub(crate) skin: i32,
    pub(crate) effects: i32,
}

impl EntityState {
    /// Edict `number`'s baseline as a delta's start.
    fn of_baseline(number: usize, baseline: &Baseline) -> Self {
        Self {
            number,
            flags: 0,
            origin: baseline.origin,
            angles: baseline.angles,
            modelindex: baseline.modelindex,
            frame: baseline.frame,
            colormap: baseline.colormap,
            skin: baseline.skin,
            effects: baseline.effects,
        }
    }

    /// `SV_WriteDelta (from, self, msg, force)` (QW-13.6): the bits of what differs, each axis
    /// more than 0.1 away and each angle that differs exactly; nothing when none does and the
    /// write is not forced; else the number and the high bits, the low bits when `bits & 511`,
    /// then each field the bits name.
    fn write_delta(&self, from: &Self, send: Send) -> Option<Msg> {
        let mut bits = 0;
        for (i, (to, from)) in self.origin.into_iter().zip(from.origin).enumerate() {
            let miss = to - from;
            if f64::from(miss) < -ORIGIN_TOLERANCE || f64::from(miss) > ORIGIN_TOLERANCE {
                bits |= U_ORIGIN1 << i;
            }
        }
        for ((to, from), bit) in self
            .angles
            .into_iter()
            .zip(from.angles)
            .zip([U_ANGLE1, U_ANGLE2, U_ANGLE3])
        {
            #[expect(
                clippy::float_cmp,
                reason = "spec QW-13.6: an angle is sent when it differs exactly"
            )]
            if to != from {
                bits |= bit;
            }
        }
        for (to, from, bit) in [
            (self.colormap, from.colormap, U_COLORMAP),
            (self.skin, from.skin, U_SKIN),
            (self.frame, from.frame, U_FRAME),
            (self.effects, from.effects, U_EFFECTS),
            (self.modelindex, from.modelindex, U_MODEL),
        ] {
            if to != from {
                bits |= bit;
            }
        }
        if bits & MORE_BITS_MASK != 0 {
            bits |= U_MOREBITS;
        }
        if self.flags & U_SOLID != 0 {
            bits |= U_SOLID;
        }
        if bits == 0 && send == Send::IfChanged {
            return None;
        }
        let number = i32::try_from(self.number).unwrap_or(0);
        let mut msg = Msg::default().short(number | (bits & !MORE_BITS_MASK));
        if bits & U_MOREBITS != 0 {
            msg = msg.byte(bits & LOW_BITS);
        }
        for (bit, value) in [
            (U_MODEL, self.modelindex),
            (U_FRAME, self.frame),
            (U_COLORMAP, self.colormap),
            (U_SKIN, self.skin),
            (U_EFFECTS, self.effects),
        ] {
            if bits & bit != 0 {
                msg = msg.byte(value);
            }
        }
        let [o0, o1, o2] = self.origin;
        let [a0, a1, a2] = self.angles;
        for (origin_bit, origin, angle_bit, angle) in [
            (U_ORIGIN1, o0, U_ANGLE1, a0),
            (U_ORIGIN2, o1, U_ANGLE2, a1),
            (U_ORIGIN3, o2, U_ANGLE3, a2),
        ] {
            if bits & origin_bit != 0 {
                msg = msg.coord(origin);
            }
            if bits & angle_bit != 0 {
                msg = msg.angle(angle);
            }
        }
        Some(msg)
    }
}

/// `SV_WriteDelta`'s `force`: whether an entity that has not changed is still sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Send {
    /// A new entity, sent from its baseline whatever it differs by.
    Always,
    /// An entity the client has, sent only when it changed.
    IfChanged,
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

impl PrecacheList {
    /// `svc_soundlist` or `svc_modellist`.
    const fn svc(self) -> u8 {
        match self {
            Self::Sounds => SVC_SOUNDLIST,
            Self::Models => SVC_MODELLIST,
        }
    }

    const fn precache(self) -> Precache {
        match self {
            Self::Sounds => Precache::Sound,
            Self::Models => Precache::Model,
        }
    }
}

impl ServerCall<'_, '_, '_> {
    /// The run error of `SZ_GetSpace`'s `Sys_Error` for a write of `length` bytes.
    fn size_error(&self, error: SizeError, length: usize) -> RunError {
        self.fatal(&match error {
            SizeError::Full => FatalError::QuakeWorldOverflow,
            SizeError::Larger => FatalError::QuakeWorldLarger { length },
        })
    }

    fn client_link_mut(&mut self, id: ClientId) -> Option<&mut Link> {
        self.server
            .clients
            .get_mut(id)
            .and_then(ClientSlot::link_mut)
    }

    fn client_link(&self, id: ClientId) -> Option<&Link> {
        self.server
            .clients
            .get(id)
            .and_then(|slot| match slot.lifecycle() {
                Lifecycle::QuakeWorld(client) => Some(&**client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            })
            .and_then(|client| client.connection.link())
    }

    /// `ClientReliableWrite_Begin (cl, c, maxsize)` and the writes after it, `bytes`, to
    /// client `id`'s reliable message (QW-12.6); nothing for a slot not in use.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn reliable_block(
        &mut self,
        id: ClientId,
        maxsize: usize,
        bytes: &[u8],
    ) -> Result<(), RunError> {
        let written = self
            .client_link_mut(id)
            .map_or(Ok(()), |link| link.block(maxsize, bytes));
        written.map_err(|error| self.size_error(error, bytes.len()))
    }

    /// `bytes` in client `id`'s datagram, which may be lost; nothing for a slot not in use.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn quake_world_datagram(
        &mut self,
        id: ClientId,
        bytes: &[u8],
    ) -> Result<(), RunError> {
        let written = self
            .client_link_mut(id)
            .map_or(Ok(()), |link| link.datagram.write(bytes));
        written.map_err(|error| self.size_error(error, bytes.len()))
    }

    /// `SV_BeginRedirect (RD_CLIENT)` for client `id`'s user command (QW-13.2).
    pub(crate) fn begin_redirect(&mut self, id: ClientId) {
        self.server.quakeworld.redirect = Some(Redirect::begin(RedirectTo::Client(id)));
    }

    /// `SV_EndRedirect` (QW-13.2): what the command printed sent, an empty print when it
    /// printed nothing.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn end_redirect(&mut self) -> Result<(), RunError> {
        self.flush_redirect()?;
        self.server.quakeworld.redirect = None;
        Ok(())
    }

    /// `SV_FlushRedirect` (QW-13.2, QW-21.3): `svc_print`, `PRINT_HIGH` and `outputbuf` to
    /// the client, or the out-of-band print to the address, then `outputbuf` emptied.
    fn flush_redirect(&mut self) -> Result<(), RunError> {
        let Some(redirect) = &mut self.server.quakeworld.redirect else {
            return Ok(());
        };
        let client = match redirect.to {
            RedirectTo::Client(client) => client,
            RedirectTo::Packet(to) => {
                let packet = redirect.packet();
                self.server.quakeworld.send_packet(to, packet);
                return Ok(());
            }
        };
        let held = core::mem::take(&mut redirect.held);
        let msg = Msg::of(SVC_PRINT).byte(PRINT_HIGH).string(&held);
        self.reliable_block(client, held.len().saturating_add(PRINT_EXTRA), msg.bytes())
    }

    /// `Con_Printf` of `text` (QW-13.2): during a user command, added to `outputbuf`, which is
    /// sent first when the two would not fit; otherwise the console's, which no client sees.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn con_printf(&mut self, text: &[u8]) -> Result<(), RunError> {
        let text = text.get(..c_len(text)).unwrap_or_default();
        // `Sys_Printf ("%s", msg); // also echo to debugging console`: the host's console.
        let Some(redirect) = &self.server.quakeworld.redirect else {
            self.server.console_out.extend_from_slice(text);
            // QW-20.5: `if (sv_logfile) fprintf (sv_logfile, "%s", msg);`.
            let qw = &self.server.quakeworld;
            qw.log.echo(&qw.files, text);
            return Ok(());
        };
        if text.len().saturating_add(redirect.held.len()) > REDIRECT_BUFFER.saturating_sub(1) {
            self.flush_redirect()?;
        }
        if let Some(redirect) = &mut self.server.quakeworld.redirect {
            redirect.held.extend_from_slice(text);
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
            .server
            .builtins
            .engine()
            .cvars
            .value("developer")
            .unwrap_or(0.0);
        if developer == 0.0 {
            return Ok(());
        }
        self.con_printf(text)
    }

    /// `SV_PrintToClient (cl, level, string)`: `svc_print`, the level and the text.
    fn print_to_client(&mut self, id: ClientId, level: i32, text: &[u8]) -> Result<(), RunError> {
        let msg = Msg::of(SVC_PRINT).byte(level).string(text);
        self.reliable_block(id, c_len(text).saturating_add(PRINT_EXTRA), msg.bytes())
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
            .server
            .clients
            .get(id)
            .and_then(|slot| match slot.lifecycle() {
                Lifecycle::QuakeWorld(client) => Some(&**client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            })
            .is_some_and(|client| level < client.message_level);
        if below {
            return Ok(());
        }
        self.print_to_client(id, level, text)
    }

    /// `SV_BroadcastPrintf (level, ...)` (QW-13.3): printed on the host's console, then
    /// `svc_print` to every slot in use whose `msg` is not above `level`, zombies included.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn broadcast_print_quakeworld(
        &mut self,
        level: i32,
        text: &[u8],
    ) -> Result<(), RunError> {
        // `Sys_Printf ("%s", string); // print to the console`: the host's console, never a
        // redirect or the log.
        let printed = text.get(..c_len(text)).unwrap_or_default();
        self.server.console_out.extend_from_slice(printed);
        let ids: Vec<ClientId> = self.server.clients.max().ids().collect();
        for id in ids {
            let send = self
                .server
                .clients
                .get(id)
                .and_then(|slot| match slot.lifecycle() {
                    Lifecycle::QuakeWorld(client) => Some(&**client),
                    Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
                })
                .is_some_and(|client| {
                    level >= client.message_level && client.connection.is_in_use()
                });
            if send {
                self.print_to_client(id, level, text)?;
            }
        }
        Ok(())
    }

    /// QuakeWorld's message builtins once `qc-builtins` has checked and counted them (QW-13.3,
    /// QW-13.4): what each writes to the server's buffers or sends to a client.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn quake_world_message(
        &mut self,
        number: u32,
        signon_before: usize,
    ) -> Result<(), RunError> {
        use crate::builtins::{
            AMBIENTSOUND, BPRINT, CENTERPRINT, DPRINT, LIGHTSTYLE, MULTICAST, SOUND, SPRINT,
            STUFFCMD,
        };
        use crate::messages::{WRITE_BYTE, WRITE_ENTITY};
        match number {
            BPRINT => {
                let level = float_to_int(self.vm.parm_float(PARM0));
                let text = self.joined_text(1);
                self.broadcast_print_quakeworld(level, &text)
            }
            SPRINT => {
                let n = self.edict_of(self.vm.parm_raw(PARM0));
                let level = float_to_int(self.vm.parm_float(PARM1));
                let text = self.joined_text(2);
                match self.quake_world_client(n) {
                    ClientEdict::Slot(id) => self.client_print(id, level, &text),
                    ClientEdict::Unused => Ok(()),
                    ClientEdict::NotClient => self.con_printf(b"tried to sprint to a non-client\n"),
                }
            }
            CENTERPRINT => {
                let n = self.edict_of(self.vm.parm_raw(PARM0));
                let text = self.joined_text(1);
                match self.quake_world_client(n) {
                    ClientEdict::Slot(id) => {
                        if let Some(slot) = self.server.clients.get_mut(id) {
                            slot.show_bot(&text);
                        }
                        let msg = Msg::of(SVC_CENTERPRINT).string(&text);
                        self.reliable_block(
                            id,
                            c_len(&text).saturating_add(TEXT_EXTRA),
                            msg.bytes(),
                        )
                    }
                    ClientEdict::Unused => Ok(()),
                    ClientEdict::NotClient => self.con_printf(b"tried to sprint to a non-client\n"),
                }
            }
            STUFFCMD => {
                let n = self.edict_of(self.vm.parm_raw(PARM0));
                let text = self.string_text(self.vm.parm_raw(PARM1));
                let Some(id) = self.quake_world_client(n).slot() else {
                    return Ok(());
                };
                if text == DISCONNECT {
                    return Ok(());
                }
                if let Some(slot) = self.server.clients.get_mut(id) {
                    slot.stuff_bot(&text);
                }
                let msg = Msg::of(SVC_STUFFTEXT).string(&text);
                self.reliable_block(id, c_len(&text).saturating_add(TEXT_EXTRA), msg.bytes())
            }
            LIGHTSTYLE => self.lightstyle_quakeworld(),
            DPRINT => {
                let text = self.joined_text(0);
                self.con_printf(&text)
            }
            SOUND => {
                let sound = self.sound_asked_for();
                self.start_sound_quakeworld(&sound)
            }
            // `qc-builtins` counted it in the signon buffer: the sound was precached.
            AMBIENTSOUND if self.server.builtins.engine().buffers.signon != signon_before => {
                self.ambientsound_quakeworld();
                Ok(())
            }
            MULTICAST => self.multicast_builtin(),
            WRITE_BYTE..=WRITE_ENTITY => self.write_quakeworld(number),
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
            .filter(|&id| self.server.clients.get(id).is_some())
            .map_or(ClientEdict::Unused, ClientEdict::Slot)
    }

    /// A `PF_Write*` (QW-3.10): to `MSG_ONE`, `ClientReliableCheckBlock(cl, len)` and the write
    /// to `msg_entity`'s client; to any other destination, the bytes `qc-builtins` counted, in the
    /// server's buffer.
    fn write_quakeworld(&mut self, number: u32) -> Result<(), RunError> {
        use crate::messages::{
            WRITE_ANGLE, WRITE_BYTE, WRITE_CHAR, WRITE_COORD, WRITE_ENTITY, WRITE_LONG,
            WRITE_SHORT, WRITE_STRING,
        };
        let value = self.vm.parm_float(PARM1);
        let raw = self.vm.parm_raw(PARM1);
        let msg = match number {
            WRITE_BYTE | WRITE_CHAR => Msg::default().byte(float_to_int(value)),
            WRITE_SHORT => Msg::default().short(float_to_int(value)),
            WRITE_LONG => Msg::default().long(float_to_int(value)),
            WRITE_COORD => Msg::default().coord(value),
            WRITE_ANGLE => Msg::default().angle(value),
            WRITE_STRING => Msg::default().string(&self.string_text(raw)),
            WRITE_ENTITY => Msg::default().short(i32::try_from(self.edict_of(raw)).unwrap_or(0)),
            _ => return Ok(()),
        };
        #[expect(
            clippy::float_cmp_const,
            reason = "spec QW-3.10: `G_FLOAT(OFS_PARM0) == MSG_ONE`, exactly 1.0"
        )]
        let one = self.vm.parm_float(PARM0) == MSG_ONE;
        if one {
            let n = self.edict_of(self.global("msg_entity").as_i32());
            let Some(id) = self.quake_world_client(n).slot() else {
                return Ok(());
            };
            return self.reliable_block(id, msg.len(), msg.bytes());
        }
        let dest = match float_to_int(self.vm.parm_float(PARM0)) {
            MSG_BROADCAST => MessageDest::Broadcast,
            MSG_ALL => MessageDest::All,
            MSG_INIT => MessageDest::Init,
            MSG_MULTICAST => MessageDest::Multicast,
            _ => return Ok(()),
        };
        // `qc-builtins` checked the write fits: only `sv.datagram` may overflow, and it empties.
        if let Some(buf) = self.server.messages.quake_world.of(dest) {
            let _written = buf.write(msg.bytes());
        }
        Ok(())
    }

    /// `PF_ambientsound` once `qc-builtins` has counted it (QW-3.10): `svc_spawnstaticsound`, the
    /// position, the sound's entry, the volume and the attenuation in the signon buffer.
    fn ambientsound_quakeworld(&mut self) {
        let [x, y, z] = self.vm.parm_vector(PARM0);
        let sample = self.string_text(self.vm.parm_raw(PARM1));
        let vol = self.vm.parm_float(PARM2);
        let attenuation = self.vm.parm_float(PARM3);
        let name = String::from_utf8_lossy(&sample).into_owned();
        let soundnum = self
            .server
            .builtins
            .engine()
            .precache_index(Precache::Sound, &name)
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(0);
        let msg = Msg::of(SVC_SPAWNSTATICSOUND)
            .coord(x)
            .coord(y)
            .coord(z)
            .byte(soundnum)
            .byte(float_to_int(vol * VOLUME_SCALE))
            .byte(float_to_int(attenuation * ATTENUATION_SCALE));
        if let Some(signon) = self.server.messages.quake_world.of(MessageDest::Init) {
            let _written = signon.write(msg.bytes());
        }
    }

    /// `PF_makestatic`'s bytes for edict `n` (QW-3.10), read before `qc-builtins` frees it:
    /// `svc_spawnstatic`, the model's entry, the frame, colormap and skin, then each axis's
    /// coordinate and angle.
    ///
    /// # Errors
    ///
    /// `SV_ModelIndex`'s for a model not precached.
    pub(crate) fn static_bytes_quakeworld(&mut self, n: usize) -> Result<Vec<u8>, RunError> {
        let name = self.string_text(self.entity_raw(n, "model"));
        let model = self.model_index(&name)?;
        let mut msg = Msg::of(SVC_SPAWNSTATIC)
            .byte(model)
            .byte(float_to_int(self.float(n, "frame")))
            .byte(float_to_int(self.float(n, "colormap")))
            .byte(float_to_int(self.float(n, "skin")));
        for (origin, angle) in self
            .vector(n, "origin")
            .get()
            .into_iter()
            .zip(self.angles(n, "angles"))
        {
            msg = msg.coord(origin).angle(angle);
        }
        Ok(msg.into_bytes())
    }

    /// `bytes` `qc-builtins` counted in the signon buffer, there.
    pub(crate) fn signon_write_quakeworld(&mut self, bytes: &[u8]) {
        if let Some(signon) = self.server.messages.quake_world.of(MessageDest::Init) {
            let _written = signon.write(bytes);
        }
    }

    /// `bytes` the server writes to its buffer `dest` (QW-3.10): counted by `qc-builtins`, failing
    /// as `SZ_GetSpace` does when they do not fit, then written.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn write_quake_world(
        &mut self,
        dest: MessageDest,
        bytes: &[u8],
    ) -> Result<(), RunError> {
        self.append_quake_world(dest, bytes.len())?;
        if let Some(buf) = self.server.messages.quake_world.of(dest) {
            // `qc-builtins` has checked they fit, or emptied the datagram for them.
            let _written = buf.write(bytes);
        }
        Ok(())
    }

    /// `SV_BroadcastCommand` (QW-22.2): `svc_stufftext` and `text` in `sv.reliable_datagram`,
    /// which every client connected or spawned is sent.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error, for a reliable datagram that cannot take it.
    pub(crate) fn broadcast_command(&mut self, text: &[u8]) -> Result<(), RunError> {
        self.write_quake_world(
            MessageDest::All,
            Msg::of(SVC_STUFFTEXT).string(text).bytes(),
        )
    }

    /// `SV_SendServerInfoChange (key, value)`'s bytes (QW-9.9) when the `Cvar_Set` of `qc-builtins`
    /// counted them, its reliable datagram no longer `before`: `svc_serverinfo`, the key and
    /// the value in `sv.reliable_datagram`.
    pub(crate) fn serverinfo_change_quakeworld(&mut self, key: &[u8], value: &[u8], before: usize) {
        if self.server.builtins.engine().buffers.reliable == before {
            return;
        }
        let msg = Msg::of(SVC_SERVERINFO).string(key).string(value);
        let _written = self
            .server
            .messages
            .quake_world
            .reliable_datagram
            .write(msg.bytes());
    }

    /// QuakeWorld's `SV_CreateBaseline` for edict `n` (QW-3.10): `SV_FlushSignon ();`, then
    /// `svc_spawnbaseline`, the edict, its model, frame, colormap and skin, and each axis's
    /// coordinate and angle in the signon buffer.
    ///
    /// # Errors
    ///
    /// The fatal error of a signon buffer past the seventh, or of a full one.
    pub(crate) fn quake_world_baseline_signon(
        &mut self,
        n: usize,
        baseline: &Baseline,
    ) -> Result<(), RunError> {
        if self.server.flush_quake_world_signon().is_err() {
            return Err(self.fatal(&FatalError::QuakeWorldSignonBuffers));
        }
        let mut msg = Msg::of(SVC_SPAWNBASELINE)
            .short(i32::try_from(n).unwrap_or(0))
            .byte(baseline.modelindex)
            .byte(baseline.frame)
            .byte(baseline.colormap)
            .byte(baseline.skin);
        for (origin, angle) in baseline.origin.into_iter().zip(baseline.angles) {
            msg = msg.coord(origin).angle(angle);
        }
        self.write_quake_world(MessageDest::Init, msg.bytes())
    }

    /// `PF_lightstyle` (QW-13.3): once the server is active, `svc_lightstyle` to every spawned
    /// client.
    fn lightstyle_quakeworld(&mut self) -> Result<(), RunError> {
        if !self.server.builtins.engine().server_active {
            return Ok(());
        }
        let style = float_to_int(self.vm.parm_float(PARM0));
        let text = self.string_text(self.vm.parm_raw(PARM1));
        let msg = Msg::of(SVC_LIGHTSTYLE).byte(style).string(&text);
        let maxsize = c_len(&text).saturating_add(LIGHTSTYLE_EXTRA);
        let ids: Vec<ClientId> = self.server.clients.max().ids().collect();
        for id in ids {
            if self
                .server
                .clients
                .get(id)
                .is_some_and(ClientSlot::is_spawned)
            {
                self.reliable_block(id, maxsize, msg.bytes())?;
            }
        }
        Ok(())
    }

    /// `SV_StartSound` (QW-13.4) once `qc-builtins` has checked the call: a precached sound's
    /// `svc_sound` written to the multicast buffer, after what QuakeC wrote there, and the
    /// buffer multicast from the entity's origin, a brush entity's centre, to the clients that
    /// may hear it, or to every client and reliably for a channel with 8 set or with `sv_phs`
    /// 0.
    pub(crate) fn start_sound_quakeworld(&mut self, sound: &SoundStart) -> Result<(), RunError> {
        let SoundStart {
            entity,
            channel,
            ref sample,
            volume,
            attenuation,
        } = *sound;
        let ent = entity.index();
        let name = String::from_utf8_lossy(sample).into_owned();
        let sound_num = self
            .server
            .builtins
            .engine()
            .precache_index(Precache::Sound, &name)
            .filter(|&i| i >= 1)
            .and_then(|i| i32::try_from(i).ok());
        let Some(sound_num) = sound_num else {
            let mut text = b"SV_StartSound: ".to_vec();
            text.extend_from_slice(sample);
            text.extend_from_slice(b" not precacheed\n");
            return self.con_printf(&text);
        };
        let phs_on = self
            .server
            .builtins
            .engine()
            .cvars
            .value("sv_phs")
            .unwrap_or(0.0)
            != 0.0;
        let reliable = channel & CHANNEL_RELIABLE != 0;
        let (kind, delivery, channel) = if reliable || !phs_on {
            let delivery = if reliable {
                Delivery::Reliable
            } else {
                Delivery::Datagram
            };
            (Multicast::All, delivery, channel & CHANNEL_MASK)
        } else {
            (Multicast::Phs, Delivery::Datagram, channel)
        };
        let mut channel = i32::try_from(ent).unwrap_or(0).wrapping_shl(CHANNEL_SHIFT) | channel;
        if volume != DEFAULT_VOLUME {
            channel |= SND_VOLUME;
        }
        #[expect(
            clippy::float_cmp,
            reason = "spec QW-13.4: the attenuation byte is sent when it is not 1.0 exactly"
        )]
        if attenuation != 1.0 {
            channel |= SND_ATTENUATION;
        }
        let origin = if Solid::from_float(self.float(ent, "solid")) == Solid::Bsp {
            self.centre(ent)
        } else {
            self.vector(ent, "origin")
        };
        let mut msg = Msg::of(SVC_SOUND).short(channel);
        if channel & SND_VOLUME != 0 {
            msg = msg.byte(volume);
        }
        if channel & SND_ATTENUATION != 0 {
            msg = msg.byte(float_to_int(attenuation * ATTENUATION_SCALE));
        }
        let [x, y, z] = origin.get();
        msg = msg.byte(sound_num).coord(x).coord(y).coord(z);
        // `MSG_WriteByte (&sv.multicast, svc_sound);` and the rest, after what QuakeC has
        // written there, then `SV_Multicast` sends the whole buffer and clears it.
        self.write_quake_world(MessageDest::Multicast, msg.bytes())?;
        self.server.builtins.engine_mut().buffers.multicast = 0;
        self.multicast(origin, kind, delivery)
    }

    /// `multicast(org, to)` once `qc-builtins` has checked `to` and emptied its count (QW-13.4).
    fn multicast_builtin(&mut self) -> Result<(), RunError> {
        let origin = Vec3::from(self.vm.parm_vector(PARM0));
        let to = float_to_int(self.vm.parm_float(PARM1));
        let Some(&(kind, delivery)) = usize::try_from(to)
            .ok()
            .and_then(|to| MULTICAST_KINDS.get(to))
        else {
            return Ok(());
        };
        self.multicast(origin, kind, delivery)
    }

    /// `SV_Multicast (origin, to)` (QW-13.4): `sv.multicast` to every spawned client in the
    /// row of `origin`'s leaf, the PHS's or the PVS's, or row 0's, which has every leaf, for
    /// all; for the PHS, also to every client within 1024 units; then `sv.multicast` cleared.
    fn multicast(
        &mut self,
        origin: Vec3,
        kind: Multicast,
        delivery: Delivery,
    ) -> Result<(), RunError> {
        let vis = &self.server.messages.vis;
        let leaf = vis.point_in_leaf(origin).unwrap_or(0);
        let row_at = |leaf: usize| match kind {
            Multicast::All | Multicast::Pvs => vis.pvs.row(leaf),
            Multicast::Phs => vis.phs.get(leaf).cloned(),
        };
        let row_of = match kind {
            Multicast::All => 0,
            Multicast::Phs | Multicast::Pvs => leaf,
        };
        let row = row_at(row_of).unwrap_or_default();
        let before = row_of.checked_sub(1).and_then(row_at);
        let mut targets = Vec::new();
        for id in self.server.clients.max().ids() {
            if !self
                .server
                .clients
                .get(id)
                .is_some_and(ClientSlot::is_spawned)
            {
                continue;
            }
            let at = self.vector(id.edict(), "origin");
            if kind == Multicast::Phs && (origin - at).length() <= PHS_RANGE {
                targets.push(id);
                continue;
            }
            if vis.sees(&row, before.as_deref(), at) {
                targets.push(id);
            }
        }
        let held = self.server.messages.quake_world.multicast.data().to_vec();
        self.server.messages.quake_world.multicast.clear();
        for id in targets {
            match delivery {
                Delivery::Reliable => self.reliable_block(id, held.len(), &held)?,
                Delivery::Datagram => self.quake_world_datagram(id, &held)?,
            }
        }
        Ok(())
    }

    /// `SV_FindModelNumbers`: the last precache entry of each name.
    fn model_numbers(&self) -> ModelNumbers {
        let names = self
            .server
            .builtins
            .engine()
            .precache_names(Precache::Model);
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
        self.server.collision.in_pvs(n, pvs)
    }

    /// Slot `slot`'s userinfo, empty for a slot the world does not have.
    pub(crate) fn userinfo(&self, slot: InfoSlot) -> &InfoString {
        self.server
            .builtins
            .engine()
            .cvars
            .info()
            .table(InfoTable::User(slot))
    }

    /// `SV_FullClientUpdate (client, buf)` (QW-13.5) of the client in slot `slot`: its frags,
    /// ping, loss, time connected and userinfo without its keys starting `_`. A slot the world
    /// does not have is a `client_t` left as `memset` made it.
    fn full_client_update(&self, slot: InfoSlot) -> Msg {
        let i = i32::try_from(slot.get()).unwrap_or(0);
        let id = ClientId::of_edict(slot.get().saturating_add(1));
        let client = id.and_then(|id| self.server.clients.get(id));
        let state = client.and_then(|slot| match slot.lifecycle() {
            Lifecycle::QuakeWorld(client) => Some(&**client),
            Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
        });
        let old_frags = client.map_or(0, |slot| slot.old_frags);
        let ping = state
            .and_then(|state| state.connection.link())
            .map_or(NO_PING, Link::ping);
        let lossage = state.map_or(0, |state| i32::from(state.lossage));
        let realtime = self.server.quakeworld.realtime;
        let connected =
            double_to_float(realtime - state.map_or(0.0, |state| state.connection_started));
        let userid = state.map_or(0, |state| state.userid);
        let mut info = self.userinfo(slot).clone();
        // "server passwords, etc"
        info.remove_prefixed_keys(b'_');
        Msg::of(SVC_UPDATEFRAGS)
            .byte(i)
            .short(old_frags)
            .byte(i32::from(SVC_UPDATEPING))
            .byte(i)
            .short(ping)
            .byte(i32::from(SVC_UPDATEPL))
            .byte(i)
            .byte(lossage)
            .byte(i32::from(SVC_UPDATEENTERTIME))
            .byte(i)
            .float(connected)
            .byte(i32::from(SVC_UPDATEUSERINFO))
            .byte(i)
            .long(userid)
            .string(info.as_bytes())
    }

    /// `SV_FullClientUpdate (client, &sv.reliable_datagram)` (QW-13.5).
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn full_client_update_all(&mut self, id: ClientId) -> Result<(), RunError> {
        let msg = self.full_client_update(id.info_slot());
        self.write_quake_world(MessageDest::All, msg.bytes())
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
        self.tell_centres()?;
        let ids: Vec<ClientId> = self.server.clients.max().ids().collect();
        for &id in &ids {
            if !self
                .server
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
            let old = self.server.clients.get(id).map_or(0, |slot| slot.old_frags);
            // `host_client->old_frags != host_client->edict->v.frags`, the int made a float.
            #[expect(
                clippy::float_cmp,
                reason = "spec QW-13.5: the frags are compared exactly, as floats"
            )]
            let changed = int_to_float(old) != frags;
            if changed {
                let i = i32::try_from(id.slot()).unwrap_or(0);
                let msg = Msg::of(SVC_UPDATEFRAGS).byte(i).short(float_to_int(frags));
                for &other in &ids {
                    if self
                        .server
                        .clients
                        .get(other)
                        .is_some_and(ClientSlot::is_active)
                    {
                        self.reliable_block(other, UPDATEFRAGS_BYTES, msg.bytes())?;
                    }
                }
                if let Some(slot) = self.server.clients.get_mut(id) {
                    slot.old_frags = float_to_int(frags);
                }
            }
            self.update_move_limits(id)?;
        }
        let buffers = &mut self.server.messages.quake_world;
        if buffers.datagram.overflowed() {
            buffers.datagram.clear();
        }
        let reliable = buffers.reliable_datagram.data().to_vec();
        let datagram = buffers.datagram.data().to_vec();
        for &id in &ids {
            let Some(slot) = self.server.clients.get(id) else {
                continue;
            };
            if !slot.is_active() {
                continue;
            }
            let spawned = slot.is_spawned();
            self.reliable_block(id, reliable.len(), &reliable)?;
            if spawned {
                let written = self
                    .client_link_mut(id)
                    .map_or(Ok(()), |link| link.datagram.write(&datagram));
                written.map_err(|error| self.size_error(error, datagram.len()))?;
            }
        }
        let engine = &mut self.server.builtins.engine_mut().buffers;
        engine.unreliable = 0;
        engine.unreliable_overflowed = false;
        engine.reliable = 0;
        let buffers = &mut self.server.messages.quake_world;
        buffers.reliable_datagram.clear();
        buffers.datagram.clear();
        Ok(())
    }

    /// `SV_UpdateToReliableMessages`' `maxspeed/entgravity changes` (QW-11.4, QW-13.5): each
    /// spawned client's move takes its edict's `gravity` and `maxspeed` when the progs has the
    /// fields and they changed, each sent to it.
    fn update_move_limits(&mut self, id: ClientId) -> Result<(), RunError> {
        let player = id.edict();
        let gravity = self.progs_field(player, "gravity").map(Slot::as_f32);
        let maxspeed = self.progs_field(player, "maxspeed").map(Slot::as_f32);
        let Some(state) =
            self.server
                .clients
                .get_mut(id)
                .and_then(|slot| match slot.lifecycle_mut() {
                    Lifecycle::QuakeWorld(client) => Some(&mut **client),
                    Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
                })
        else {
            return Ok(());
        };
        let mut sends = Vec::new();
        #[expect(
            clippy::float_cmp,
            reason = "spec QW-11.4: `host_client->entgravity != val->_float`, exactly"
        )]
        if let Some(gravity) = gravity
            && state.entgravity != gravity
        {
            state.entgravity = gravity;
            sends.push(Msg::of(SVC_ENTGRAVITY).float(gravity));
        }
        #[expect(
            clippy::float_cmp,
            reason = "spec QW-11.4: `host_client->maxspeed != val->_float`, exactly"
        )]
        if let Some(maxspeed) = maxspeed
            && state.maxspeed != maxspeed
        {
            state.maxspeed = maxspeed;
            sends.push(Msg::of(SVC_MAXSPEED).float(maxspeed));
        }
        for msg in sends {
            self.reliable_block(id, MOVE_LIMIT_BYTES, msg.bytes())?;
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
    ) -> Result<Option<Vec<u8>>, RunError> {
        let profile = self.profile();
        let mut msg = match profile {
            EngineProfile::Id | EngineProfile::VkQuake => {
                SizeBuf::new(MAX_DATAGRAM, OnOverflow::Clear)
            }
            EngineProfile::Fteqw => {
                let mut msg = SizeBuf::new(usize::MAX, OnOverflow::Clear);
                let part = self.stats_message(id)?;
                self.datagram_write(&mut msg, &part)?;
                msg
            }
        };
        for part in self.client_data(id) {
            self.datagram_write(&mut msg, &part)?;
        }
        match profile {
            EngineProfile::Id | EngineProfile::VkQuake => self.entities_to_client(id, &mut msg)?,
            EngineProfile::Fteqw => {
                let part = self.entities_message(id)?;
                self.datagram_write(&mut msg, &part)?;
            }
        }
        // A datagram that overflowed is not copied: `Con_Printf ("WARNING: datagram
        // overflowed for %s\n", client->name);`, which no client sees.
        let held = self
            .client_link(id)
            .map(|link| &link.datagram)
            .filter(|d| !d.overflowed())
            .map_or_default(|d| d.data().to_vec());
        self.datagram_write(&mut msg, &held)?;
        if let Some(link) = self.client_link_mut(id) {
            link.datagram.clear();
        }
        match profile {
            EngineProfile::Id | EngineProfile::VkQuake => {
                let link = self.client_link(id);
                if link.is_some_and(|link| link.netchan.can_reliable(realtime)) {
                    self.update_client_stats(id)?;
                }
            }
            EngineProfile::Fteqw => {}
        }
        if msg.overflowed() {
            msg.clear();
        }
        let shown = self.shown();
        let packet = self
            .client_link_mut(id)
            .and_then(|link| link.netchan.transmit(msg.data(), realtime, shown));
        self.print_netchan(id)?;
        Ok(packet)
    }

    /// `showpackets` and `showdrop` as the server reads them (QW-12.9).
    pub(crate) fn shown(&self) -> Shown {
        Shown::read(&|name| self.server.builtins.engine().cvars.value(name))
    }

    /// What the server's end of client `id`'s channel printed, `Con_Printf`'s (QW-12.9).
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error, from a redirect.
    pub(crate) fn print_netchan(&mut self, id: ClientId) -> Result<(), RunError> {
        let printed = self
            .client_link_mut(id)
            .map_or_default(|link| link.netchan.take_printed());
        if printed.is_empty() {
            return Ok(());
        }
        self.con_printf(&printed)
    }

    /// `bytes` to the datagram `msg`.
    fn datagram_write(&self, msg: &mut SizeBuf, bytes: &[u8]) -> Result<(), RunError> {
        msg.write(bytes)
            .map_err(|error| self.size_error(error, bytes.len()))
    }

    /// `SV_WriteClientdataToMessage` (QW-13.6): the chokes since the last datagram, a hit's
    /// damage from the centre of `dmg_inflictor` and a set view angle, each cleared once
    /// written.
    fn client_data(&mut self, id: ClientId) -> Vec<Vec<u8>> {
        let ent = id.edict();
        let mut parts = Vec::new();
        let choked = self
            .client_link_mut(id)
            .map_or(0, |link| core::mem::take(&mut link.chokecount));
        if choked != 0 {
            parts.push(Msg::of(SVC_CHOKECOUNT).byte(choked).into_bytes());
        }
        let take = self.float(ent, "dmg_take");
        let save = self.float(ent, "dmg_save");
        if take != 0.0 || save != 0.0 {
            let other = self.edict_of(self.entity_raw(ent, "dmg_inflictor"));
            let origin = self.vector(other, "origin").get();
            let mins = self.vector(other, "mins").get();
            let maxs = self.vector(other, "maxs").get();
            let mut msg = Msg::of(SVC_DAMAGE)
                .byte(float_to_int(save))
                .byte(float_to_int(take));
            for ((o, lo), hi) in origin.into_iter().zip(mins).zip(maxs) {
                // `other->v.origin[i] + 0.5*(other->v.mins[i] + other->v.maxs[i])`, in double.
                msg = msg.coord(double_to_float(f64::from(o) + CENTRE * f64::from(lo + hi)));
            }
            parts.push(msg.into_bytes());
            self.set_float(ent, "dmg_take", 0.0);
            self.set_float(ent, "dmg_save", 0.0);
        }
        if self.float(ent, "fixangle") != 0.0 {
            let [a0, a1, a2] = self.angles(ent, "angles");
            parts.push(
                Msg::of(SVC_SETANGLE)
                    .angle(a0)
                    .angle(a1)
                    .angle(a2)
                    .into_bytes(),
            );
            self.set_float(ent, "fixangle", 0.0);
        }
        parts
    }

    /// `SV_WriteEntitiesToClient` (QW-13.6): the players, then the other entities with a
    /// model that touch a leaf of the fat PVS at the client's eye, at most 64, kept as the
    /// frame of the client's last sequence and sent as a delta from the frame it asked for or
    /// each from its baseline, then the nails, at most 32.
    fn entities_to_client(&mut self, id: ClientId, msg: &mut SizeBuf) -> Result<(), RunError> {
        let clent = id.edict();
        let eye = self.vector(clent, "origin") + self.vector(clent, "view_ofs");
        let pvs = self.server.messages.vis.fat_pvs(eye);
        let numbers = self.model_numbers();
        for part in self.players(id, &pvs, &numbers) {
            self.datagram_write(msg, &part)?;
        }
        let count = self.vm.machine_view().edicts().num_edicts();
        let mut pack: Vec<EntityState> = Vec::new();
        let mut nails = Vec::new();
        for e in FIRST_ENTITY..count {
            let modelindex = self.float(e, "modelindex");
            if modelindex == 0.0 || self.string_text(self.entity_raw(e, "model")).is_empty() {
                continue;
            }
            if !self.touches(e, &pvs) {
                continue;
            }
            #[expect(
                clippy::float_cmp,
                reason = "spec QW-13.6: `ent->v.modelindex != sv_nailmodel`, the int made a float"
            )]
            let nail = modelindex == int_to_float(numbers.nail)
                || modelindex == int_to_float(numbers.supernail);
            if nail {
                if nails.len() < MAX_NAILS {
                    nails.push(e);
                }
                continue;
            }
            if pack.len() == MAX_PACKET_ENTITIES {
                continue;
            }
            pack.push(EntityState {
                number: e,
                flags: 0,
                origin: self.vector(e, "origin").get(),
                angles: self.angles(e, "angles"),
                modelindex: float_to_int(modelindex),
                frame: float_to_int(self.float(e, "frame")),
                colormap: float_to_int(self.float(e, "colormap")),
                skin: float_to_int(self.float(e, "skin")),
                effects: float_to_int(self.float(e, "effects")),
            });
        }
        for part in self.packet_entities(id, &pack)? {
            self.datagram_write(msg, &part)?;
        }
        if let Some(link) = self.client_link_mut(id) {
            let sequence = link.netchan.incoming_sequence;
            link.set_frame_entities(sequence, pack);
        }
        if !nails.is_empty() {
            let nails = self.nail_update(&nails);
            self.datagram_write(msg, &nails)?;
        }
        Ok(())
    }

    /// `SV_EmitPacketEntities` (QW-13.6): `svc_deltapacketentities` and the frame asked for,
    /// each entity as a delta from that frame's or, new, from its baseline, and each of that
    /// frame's not in `to` removed; or with no frame asked for, `svc_packetentities` and each
    /// entity from its baseline; then the short 0.
    fn packet_entities(&self, id: ClientId, to: &[EntityState]) -> Result<Vec<Vec<u8>>, RunError> {
        let link = self.client_link(id);
        let from = link.and_then(|link| {
            link.delta_sequence
                .map(|sequence| (sequence, link.frame_entities(u32::from(sequence))))
        });
        let mut parts = Vec::new();
        let from: &[EntityState] = match from {
            Some((sequence, entities)) => {
                parts.push(
                    Msg::of(SVC_DELTAPACKETENTITIES)
                        .byte(i32::from(sequence))
                        .into_bytes(),
                );
                entities
            }
            None => {
                parts.push(vec![SVC_PACKETENTITIES]);
                &[]
            }
        };
        let (mut newindex, mut oldindex) = (0, 0);
        while newindex < to.len() || oldindex < from.len() {
            let new = to.get(newindex);
            let old = from.get(oldindex);
            let newnum = new.map_or(PAST_THE_END, |state| state.number);
            let oldnum = old.map_or(PAST_THE_END, |state| state.number);
            if let Some(new) = new
                && new.number >= MAX_DELTA_NUMBER
            {
                return Err(self.vm.run_error(qc_vm::ErrorKind::Fatal {
                    message: "Entity number >= 512".to_owned(),
                }));
            }
            match (new, old) {
                (Some(new), Some(old)) if newnum == oldnum => {
                    // "delta update from old position"
                    if let Some(msg) = new.write_delta(old, Send::IfChanged) {
                        parts.push(msg.into_bytes());
                    }
                    oldindex = oldindex.saturating_add(1);
                    newindex = newindex.saturating_add(1);
                }
                (Some(new), _) if newnum < oldnum => {
                    // "this is a new entity, send it from the baseline"
                    let baseline = self
                        .server
                        .messages
                        .baselines
                        .get(newnum)
                        .copied()
                        .unwrap_or_default();
                    let from = EntityState::of_baseline(newnum, &baseline);
                    if let Some(msg) = new.write_delta(&from, Send::Always) {
                        parts.push(msg.into_bytes());
                    }
                    newindex = newindex.saturating_add(1);
                }
                _ => {
                    // "the old entity isn't present in the new message"
                    let number = i32::try_from(oldnum).unwrap_or(0);
                    parts.push(Msg::default().short(number | U_REMOVE).into_bytes());
                    oldindex = oldindex.saturating_add(1);
                }
            }
        }
        // "end of packetentities"
        parts.push(Msg::default().short(0).into_bytes());
        Ok(parts)
    }

    /// `SV_EmitNailUpdate` (QW-13.6): `svc_nails`, the count and each nail's 48 bits, its
    /// coordinates in 12 bits each, `(int)(ent->v.origin[0]+4096)>>1`, its pitch in 4 and
    /// yaw in 8.
    fn nail_update(&self, nails: &[usize]) -> Vec<u8> {
        let count = i32::try_from(nails.len()).unwrap_or(0);
        let mut msg = Msg::of(SVC_NAILS).byte(count);
        for &ent in nails {
            let [x, y, z] = self
                .vector(ent, "origin")
                .get()
                .map(|o| float_to_int(o + NAIL_BIAS) >> 1);
            let [pitch, yaw, _] = self.angles(ent, "angles");
            let p = float_to_int(NAIL_PITCH_STEPS * pitch / FULL_TURN) & NIBBLE;
            let yaw = float_to_int(NAIL_YAW_STEPS * yaw / FULL_TURN) & BYTE;
            msg = msg
                .byte(x)
                .byte((x >> BYTE_SHIFT_BITS) | (y << NIBBLE_SHIFT))
                .byte(y >> NIBBLE_SHIFT)
                .byte(z)
                .byte((z >> BYTE_SHIFT_BITS) | (p << NIBBLE_SHIFT))
                .byte(yaw);
        }
        msg.into_bytes()
    }

    /// `SV_WritePlayersToClient` (QW-13.6): each spawned client's `svc_playerinfo` to client
    /// `id`, its own always, the one it tracks as a spectator always (QW-13.13), another's
    /// when it is a player touching a leaf of `pvs`: the slot, the flags, the origin and the
    /// frame; for another player its time and last command; its velocity, model, skin and
    /// effects when they are not the usual, and its own or the tracked one's weapon frame; a
    /// spectator's velocity alone.
    fn players(&self, id: ClientId, pvs: &[u8], numbers: &ModelNumbers) -> Vec<Vec<u8>> {
        let clent = id.edict();
        let tracked = self
            .server
            .clients
            .get(id)
            .and_then(|slot| match slot.lifecycle() {
                Lifecycle::QuakeWorld(client) => Some(&**client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            })
            .and_then(|state| state.spec_track);
        let sv_time = self.server.builtins.engine().clock;
        let mut parts = Vec::new();
        for j in self.server.clients.max().ids() {
            let Some(cl) = self.server.clients.get(j) else {
                continue;
            };
            let Some(state) = (match cl.lifecycle() {
                Lifecycle::QuakeWorld(client) => Some(&**client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            }) else {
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
            let velocity = self.vector(ent, "velocity").get();
            let mut pflags = PF_MSEC | PF_COMMAND;
            #[expect(
                clippy::float_cmp,
                reason = "spec QW-13.6: `ent->v.modelindex != sv_playermodel`, the int made a float"
            )]
            if self.float(ent, "modelindex") != int_to_float(numbers.player) {
                pflags |= PF_MODEL;
            }
            for (v, bit) in velocity
                .into_iter()
                .zip([PF_VELOCITY1, PF_VELOCITY2, PF_VELOCITY3])
            {
                if v != 0.0 {
                    pflags |= bit;
                }
            }
            if self.float(ent, "effects") != 0.0 {
                pflags |= PF_EFFECTS;
            }
            if self.float(ent, "skin") != 0.0 {
                pflags |= PF_SKINNUM;
            }
            let health = self.float(ent, "health");
            if health <= 0.0 {
                pflags |= PF_DEAD;
            }
            let [_, _, mins_z] = self.vector(ent, "mins").get();
            #[expect(
                clippy::float_cmp_const,
                reason = "spec QW-13.6: `ent->v.mins[2] != -24`, exactly"
            )]
            if mins_z != PLAYER_MINS_Z {
                pflags |= PF_GIB;
            }
            let weaponframe = self.float(ent, "weaponframe");
            if spectator {
                // "only sent origin and velocity to spectators"
                pflags &= PF_VELOCITY1 | PF_VELOCITY2 | PF_VELOCITY3;
            } else if ent == clent {
                // "don't send a lot of data on personal entity"
                pflags &= !(PF_MSEC | PF_COMMAND);
                if weaponframe != 0.0 {
                    pflags |= PF_WEAPONFRAME;
                }
            }
            if is_tracked && weaponframe != 0.0 {
                pflags |= PF_WEAPONFRAME;
            }
            let [o0, o1, o2] = self.vector(ent, "origin").get();
            let mut msg = Msg::of(SVC_PLAYERINFO)
                .byte(i32::try_from(j.slot()).unwrap_or(0))
                .short(pflags)
                .coord(o0)
                .coord(o1)
                .coord(o2)
                .byte(float_to_int(self.float(ent, "frame")));
            if pflags & PF_MSEC != 0 {
                let msec = double_to_int(
                    MS_PER_SECOND
                        * (sv_time - state.connection.link().map_or(0.0, |link| link.localtime)),
                );
                msg = msg.byte(msec.min(MSEC_MAX));
            }
            if pflags & PF_COMMAND != 0 {
                let mut cmd = state.lastcmd;
                if health <= 0.0 {
                    // "don't show the corpse looking around...", which sets `angles[0]`
                    // twice and leaves `angles[2]`.
                    cmd.angles[0] = 0.0;
                    cmd.angles[1] = self.angles(ent, "angles")[1];
                }
                cmd.buttons = 0;
                cmd.impulse = 0;
                let mut bytes = Vec::new();
                cmd.write_delta(&MoveCmd::default(), &mut bytes);
                msg = msg.raw(&bytes);
            }
            for (v, bit) in velocity
                .into_iter()
                .zip([PF_VELOCITY1, PF_VELOCITY2, PF_VELOCITY3])
            {
                if pflags & bit != 0 {
                    msg = msg.short(float_to_int(v));
                }
            }
            for (bit, value) in [
                (PF_MODEL, self.float(ent, "modelindex")),
                (PF_SKINNUM, self.float(ent, "skin")),
                (PF_EFFECTS, self.float(ent, "effects")),
                (PF_WEAPONFRAME, weaponframe),
            ] {
                if pflags & bit != 0 {
                    msg = msg.byte(float_to_int(value));
                }
            }
            parts.push(msg.into_bytes());
        }
        parts
    }

    /// `SV_UpdateClientStats` (QW-13.7): each stat of the client's edict, or for a spectator
    /// tracking a client that client's (QW-13.13), that changed since it was last sent, a
    /// byte for 0 to 255 and a long for any other.
    fn update_client_stats(&mut self, id: ClientId) -> Result<(), RunError> {
        let state = self
            .server
            .clients
            .get(id)
            .and_then(|slot| match slot.lifecycle() {
                Lifecycle::QuakeWorld(client) => Some(&**client),
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
            });
        let spectator = state.is_some_and(|state| state.role == Role::Spectator);
        // `if (client->spectator && client->spec_track > 0) ent =
        // svs.clients[client->spec_track - 1].edict;`
        let ent = match state.and_then(|state| state.spec_track) {
            Some(tracked) if spectator => tracked.edict(),
            _ => id.edict(),
        };
        let mut stats = [0_i32; MAX_CL_STATS];
        let weaponmodel = self.string_text(self.entity_raw(ent, "weaponmodel"));
        let weapon = self.model_index(&weaponmodel)?;
        let serverflags = float_to_int(self.global("serverflags").as_f32());
        let items =
            float_to_int(self.float(ent, "items")) | serverflags.wrapping_shl(SERVERFLAGS_SHIFT);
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
            for (i, (sent, now)) in link.stats.iter_mut().zip(stats).enumerate() {
                if *sent != now {
                    *sent = now;
                    let i = i32::try_from(i).unwrap_or(0);
                    sends.push(if (0..=STAT_BYTE_MAX).contains(&now) {
                        (UPDATESTAT_BYTES, Msg::of(SVC_UPDATESTAT).byte(i).byte(now))
                    } else {
                        (
                            UPDATESTATLONG_BYTES,
                            Msg::of(SVC_UPDATESTATLONG).byte(i).long(now),
                        )
                    });
                }
            }
        }
        for (maxsize, msg) in sends {
            self.reliable_block(id, maxsize, msg.bytes())?;
        }
        Ok(())
    }

    /// `msg` to client `id`'s reliable message itself, past the backbuffers, as the signon
    /// replies write: "These functions are written to not overflow".
    fn message_write(&mut self, id: ClientId, msg: &Msg) -> Result<(), RunError> {
        let written = self
            .client_link_mut(id)
            .map_or(Ok(()), |link| link.netchan.message.write(msg.bytes()));
        written.map_err(|error| self.size_error(error, msg.len()))
    }

    /// The signon replies' `if (host_client->num_backbuf) { ... host_client->num_backbuf = 0;
    /// SZ_Clear(&host_client->netchan.message); }`.
    fn drop_backbufs_for_reply(&mut self, id: ClientId) {
        if let Some(link) = self.client_link_mut(id) {
            link.drop_backbufs();
        }
    }

    /// `SV_New_f` (QW-13.8): nothing for a spawned client; otherwise its time connected from
    /// now, then the server's data, the CD track and the serverinfo to its reliable message.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn new_reply(&mut self, id: ClientId) -> Result<(), RunError> {
        if self
            .server
            .clients
            .get(id)
            .is_some_and(ClientSlot::is_spawned)
        {
            return Ok(());
        }
        let realtime = self.server.quakeworld.realtime;
        let spectator =
            match self
                .server
                .clients
                .get_mut(id)
                .and_then(|slot| match slot.lifecycle_mut() {
                    Lifecycle::QuakeWorld(client) => Some(&mut **client),
                    Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
                }) {
                Some(state) => {
                    state.connection_started = realtime;
                    state.role == Role::Spectator
                }
                None => false,
            };
        let engine = self.server.builtins.engine_mut();
        let mut gamedir = engine
            .cvars
            .info_mut()
            .value_for_key(InfoTable::Server, b"*gamedir")
            .text()
            .to_vec();
        engine.sync_info_buffers();
        if gamedir.is_empty() {
            gamedir = b"qw".to_vec();
        }
        let info = engine
            .cvars
            .info()
            .table(InfoTable::Server)
            .as_bytes()
            .to_vec();
        self.drop_backbufs_for_reply(id);
        let mut playernum = i32::try_from(id.slot()).unwrap_or(0);
        if spectator {
            playernum |= SPECTATOR_BIT;
        }
        let level = self.string_text(self.entity_raw(0, "message"));
        let vars = self.server.quakeworld.movevars;
        let serverdata = Msg::of(SVC_SERVERDATA)
            .long(PROTOCOL_VERSION)
            .long(self.server.quakeworld.spawncount)
            .string(&gamedir)
            .byte(playernum)
            .string(&level)
            .float(vars.gravity)
            .float(vars.stopspeed)
            .float(vars.maxspeed)
            .float(vars.spectatormaxspeed)
            .float(vars.accelerate)
            .float(vars.airaccelerate)
            .float(vars.wateraccelerate)
            .float(vars.friction)
            .float(vars.waterfriction)
            .float(vars.entgravity);
        self.message_write(id, &serverdata)?;
        let sounds = float_to_int(self.float(0, "sounds"));
        self.message_write(id, &Msg::of(SVC_CDTRACK).byte(sounds))?;
        let mut text = b"fullserverinfo \"".to_vec();
        text.extend_from_slice(&info);
        text.extend_from_slice(b"\"\n");
        self.message_write(id, &Msg::of(SVC_STUFFTEXT).string(&text))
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
        let names: Vec<Vec<u8>> = self
            .server
            .builtins
            .engine()
            .precache_names(list.precache())
            .iter()
            .skip(n.saturating_add(1))
            .map(|name| name.as_bytes().to_vec())
            .collect();
        let start = i32::try_from(n).unwrap_or(0);
        self.message_write(id, &Msg::of(list.svc()).byte(start))?;
        let mut next = n;
        let mut more = false;
        for name in names {
            let held = self
                .client_link(id)
                .map_or(0, |link| link.netchan.message.len());
            if held >= LIST_STOP {
                more = true;
                break;
            }
            self.message_write(id, &Msg::default().string(&name))?;
            next = next.saturating_add(1);
        }
        let next = if more {
            i32::try_from(next).unwrap_or(0)
        } else {
            0
        };
        self.message_write(id, &Msg::default().byte(0).byte(next))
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
        let buffers = &self.server.messages.quake_world;
        let count = buffers.signon_buffers();
        let signon = Msg::default().raw(buffers.signon(buf));
        self.message_write(id, &signon)?;
        let next = buf.saturating_add(1);
        let text = if next == count {
            format!("cmd spawn {spawncount} 0\n")
        } else {
            format!("cmd prespawn {spawncount} {next}\n")
        };
        self.message_write(id, &Msg::of(SVC_STUFFTEXT).string(text.as_bytes()))
    }

    /// The number of signon buffers, `sv.num_signon_buffers`.
    pub(crate) fn signon_buffers(&self) -> usize {
        self.server.messages.quake_world.signon_buffers()
    }

    /// `svc_lightstyle` for each of id's styles, as `SV_Spawn_f` sends them.
    fn tell_standard_styles(&mut self, id: ClientId) -> Result<(), RunError> {
        let styles: Vec<Option<Vec<u8>>> = self
            .server
            .builtins
            .engine()
            .lightstyles
            .iter()
            .take(MAX_LIGHTSTYLES)
            .map(|style| style.as_ref().map(|text| text.as_bytes().to_vec()))
            .collect();
        for (i, style) in styles.into_iter().enumerate() {
            let estimate = style.as_ref().map_or(NO_STYLE_ESTIMATE, |text| {
                text.len().saturating_add(LIGHTSTYLE_EXTRA)
            });
            // `ClientReliableWrite_String (host_client, sv.lightstyles[i])`: an empty string for
            // a style with none.
            let msg = Msg::of(SVC_LIGHTSTYLE)
                .byte(i32::try_from(i).unwrap_or(0))
                .string(&style.unwrap_or_default());
            self.reliable_block(id, estimate, msg.bytes())?;
        }
        Ok(())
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
                FULL_CLIENT_UPDATE_ESTIMATE.saturating_add(self.userinfo(other).as_bytes().len());
            let msg = self.full_client_update(other);
            self.reliable_block(id, estimate, msg.bytes())?;
        }
        match self.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => self.tell_standard_styles(id)?,
            EngineProfile::Fteqw => {
                for style in self.style_messages() {
                    self.reliable_block(id, style.len(), &style)?;
                }
            }
        }
        if let Some(link) = self.client_link_mut(id) {
            link.stats = [0; MAX_CL_STATS];
        }
        let global = |call: &Self, name: &str| float_to_int(call.global(name).as_f32());
        for (stat, value) in [
            (STAT_TOTALSECRETS, global(self, "total_secrets")),
            (STAT_TOTALMONSTERS, global(self, "total_monsters")),
            (STAT_SECRETS, global(self, "found_secrets")),
            (STAT_MONSTERS, global(self, "killed_monsters")),
        ] {
            let msg = Msg::of(SVC_UPDATESTATLONG)
                .byte(i32::try_from(stat).unwrap_or(0))
                .long(value);
            self.reliable_block(id, UPDATESTATLONG_BYTES, msg.bytes())?;
        }
        let msg = Msg::of(SVC_STUFFTEXT).string(b"skins\n");
        self.reliable_block(id, SKINS_BYTES, msg.bytes())
    }

    /// `SV_Begin_f`'s messages once the client has begun (QW-13.8): a warning to everyone
    /// when its `pmodel` or `emodel` is not the server's checksum of the model, and for a
    /// paused server the pause and its print.
    ///
    /// # Errors
    ///
    /// `SZ_GetSpace`'s fatal error.
    pub(crate) fn begin_reply(&mut self, id: ClientId, models: (u32, u32)) -> Result<(), RunError> {
        let checks = self.server.quakeworld.model_checks;
        if models.0 != u32::from(checks.player) || models.1 != u32::from(checks.eyes) {
            let mut text = self
                .server
                .clients
                .get(id)
                .map_or_default(|slot| slot.name.clone());
            text.extend_from_slice(b" WARNING: non standard player/eyes model detected\n");
            self.broadcast_print_quakeworld(PRINT_HIGH, &text)?;
        }
        if self.server.paused {
            let msg = Msg::of(SVC_SETPAUSE).byte(1);
            self.reliable_block(id, SETPAUSE_BYTES, msg.bytes())?;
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
        self.server.paused = !self.server.paused;
        self.broadcast_print_quakeworld(PRINT_HIGH, msg)?;
        let pause = Msg::of(SVC_SETPAUSE).byte(i32::from(self.server.paused));
        let ids: Vec<ClientId> = self.server.clients.max().ids().collect();
        for id in ids {
            if !self
                .server
                .clients
                .get(id)
                .and_then(|slot| match slot.lifecycle() {
                    Lifecycle::QuakeWorld(client) => Some(&**client),
                    Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => None,
                })
                .is_some_and(|client| client.connection.is_in_use())
            {
                continue;
            }
            self.reliable_block(id, SETPAUSE_BYTES, pause.bytes())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
