// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/common.c, MSG_WriteChar, MSG_WriteByte, MSG_WriteShort, MSG_WriteLong, MSG_WriteFloat, MSG_WriteString, MSG_WriteCoord, MSG_WriteAngle, SZ_GetSpace
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_FatPVS, SV_AddToFatPVS, SV_WriteEntitiesToClient, SV_WriteClientdataToMessage, SV_SendClientDatagram, SV_UpdateToReliableMessages, SV_SendClientMessages, SV_CleanupEnts, SV_CreateBaseline, SV_ModelIndex, SV_SendServerinfo, SV_StartSound, SV_StartParticle, SV_BroadcastPrintf
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/host_cmd.c, Host_PreSpawn_f, Host_Spawn_f, Host_Begin_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_user.c, SV_SetIdealPitch
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_cmds.c, PF_bprint, PF_sprint, PF_centerprint, PF_stuffcmd, PF_sound, PF_ambientsound, PF_particle, PF_lightstyle, PF_makestatic, PF_WriteByte, PF_WriteChar, PF_WriteShort, PF_WriteLong, PF_WriteCoord, PF_WriteAngle, PF_WriteString, PF_WriteEntity
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/pr_cmds.c, PF_localsound
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/sv_main.c, SV_LocalSound, SV_WriteEntitiesToClient
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/pr_edict.c, NUM_FOR_EDICT
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_SendServerinfo
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/host_cmd.c, Host_Spawn_f

//! The messages the server sends its client (`docs/spec/engine/net.md`, NET-1 to NET-5):
//! the writers and buffers, the baselines and the signon sequence, each frame's datagram of
//! time, client data and entity updates, the reliable messages, and the bytes the builtins
//! write beside the mock engine's counts.
//!
//! Implements NET-1 to NET-5.

use qc_builtins::FatalError;
use qc_builtins::mock::{MessageDest, Precache};
use qc_edict::EdictNumber;
use qc_progs::Game;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{Builtins as _, ErrorKind, RunError};
use qs_bsp::Bsp;
use qs_units::Vec3;

use crate::builtins::{FL_ONGROUND, SimCall};
use crate::builtins::{PARM0, PARM1, PARM2, PARM3, PARM4};
use crate::clients::{ClientId, ClientSlot, Clients, Lifecycle, MaxPlayers, SlotKind};
use crate::collision::{CONTENTS_SOLID, MoveKind};
use crate::physics::MoveType;
use crate::protocol::hexen2::{SVC_MIDI_NAME, SVC_UPDATECLASS};
use crate::protocol::{
    B_ALPHA, B_LARGEFRAME, B_LARGEMODEL, B_SCALE, EntAlpha, EntScale, FOURTH_BYTE, FOURTH_SHIFT,
    HIGH_BYTE, HIGH_SHIFT, Protocol, ProtocolVersion, SND_LARGEENTITY, SND_LARGESOUND, SU_AMMO2,
    SU_ARMOR2, SU_CELLS2, SU_EXTEND1, SU_EXTEND2, SU_NAILS2, SU_ROCKETS2, SU_SHELLS2, SU_WEAPON2,
    SU_WEAPONALPHA, SU_WEAPONFRAME2, SVC_SPAWNBASELINE2, SVC_SPAWNSTATIC2, SVC_SPAWNSTATICSOUND2,
    THIRD_BYTE, THIRD_SHIFT, U_ALPHA, U_EXTEND1, U_EXTEND2, U_FRAME2, U_LERPFINISH, U_MODEL2,
    U_SCALE, WireAngle, WireCoord, q_rint_f64,
};
use crate::settings::Setting;
use crate::spawn::c_atof;
use crate::{HALF, POINT};
use pvs::Pvs;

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
/// A turn of 360 degrees (NET-4.2).
const FULL_TURN_DEGREES: i32 = 360;
/// A PVS row's bytes: `(numleafs + 31) >> 3`, a leaf a bit (NET-3.1).
const ROW_ROUND_UP: usize = 31;
/// A leaf's byte in a PVS row, `leaf >> 3`, and its bit, `1 << (leaf & 7)` (NET-3.2).
pub(crate) const BYTE_SHIFT: usize = 3;
pub(crate) const BIT_MASK: usize = 7;
/// The bytes `SV_LocalSound` writes, which must fit (RRE-2.4).
const LOCALSOUND_BYTES: usize = 4;
/// `sound`'s and `ambientsound`'s volume, `volume * 255`, and attenuation, `attenuation * 64`
/// (BUILTIN-12.3, BUILTIN-12.4).
const VOLUME_SCALE: f32 = 255.0;
const ATTENUATION_SCALE: f32 = 64.0;
/// How far a sound's entity is shifted above its channel, `(ent << 3) | channel`
/// (BUILTIN-12.3).
const SOUND_CHANNEL_SHIFT: i32 = 3;
/// `particle`'s direction, `dir * 16` as a signed byte (BUILTIN-12.5).
const PARTICLE_DIR_SCALE: f32 = 16.0;
/// The `Write*` builtins by number (BUILTIN-13.2).
pub(crate) const WRITE_BYTE: u32 = 52;
const WRITE_CHAR: u32 = 53;
const WRITE_SHORT: u32 = 54;
const WRITE_LONG: u32 = 55;
const WRITE_COORD: u32 = 56;
const WRITE_ANGLE: u32 = 57;
const WRITE_STRING: u32 = 58;
pub(crate) const WRITE_ENTITY: u32 = 59;
/// `svc_signonnum`'s last stage, sent with the spawn message (NET-2.4).
const SIGNON_BEGIN: i32 = 3;
/// `SV_WriteEntitiesToClient`: an origin within a tenth of a unit of the baseline is not sent
/// (NET-3.3).
const ORIGIN_TOLERANCE: f64 = 0.1;
/// From entity 256 the number is a short, and from bit 8 the update bits take a second byte
/// (NET-3.3).
const LONG_ENTITY: usize = 256;
const MORE_BITS: i32 = 256;
const SECOND_BYTE_SHIFT: i32 = 8;
/// `SV_WriteClientdataToMessage`: velocity in sixteenths, `items2` above bit 23, the
/// `serverflags` above bit 28, and the item bits a mission pack's weapon is found in
/// (NET-4.4, NET-4.5).
const VELOCITY_SCALE: f32 = 16.0;
const ITEMS2_SHIFT: i32 = 23;
const SERVERFLAGS_SHIFT: i32 = 28;
const ITEM_BITS: i32 = 32;
/// `SV_SetIdealPitch`: the probes' spacing and first step, and how far down each looks
/// (NET-4.2).
const PROBE_SPACING: f32 = 12.0;
const PROBE_FIRST: i32 = 3;
const PROBE_DEPTH: f32 = 160.0;
/// `DEFAULT_VIEWHEIGHT` (NET-4.4).
pub const DEFAULT_VIEWHEIGHT: f32 = 22.0;
/// `EF_MUZZLEFLASH` (NET-1.6).
const EF_MUZZLEFLASH: i32 = 2;

const STAT_TOTALSECRETS: i32 = 11;
const STAT_TOTALMONSTERS: i32 = 12;
const STAT_SECRETS: i32 = 13;
const STAT_MONSTERS: i32 = 14;

const SVC_UPDATESTAT: i32 = 3;
/// `svc_disconnect` (`WinQuake/protocol.h`).
pub(crate) const SVC_DISCONNECT: i32 = 2;
const SVC_SETVIEW: i32 = 5;
const SVC_SOUND: i32 = 6;
const SVC_TIME: i32 = 7;
pub(crate) const SVC_PRINT: i32 = 8;
const SVC_STUFFTEXT: i32 = 9;
/// `svc_localsound`, the rerelease's (RRE-2.1).
const SVC_LOCALSOUND: i32 = 56;
const SVC_SETANGLE: i32 = 10;
const SVC_SERVERINFO: i32 = 11;
const SVC_LIGHTSTYLE: i32 = 12;
pub(crate) const SVC_UPDATENAME: i32 = 13;
pub(crate) const SVC_UPDATEFRAGS: i32 = 14;
const SVC_CLIENTDATA: i32 = 15;
pub(crate) const SVC_UPDATECOLORS: i32 = 17;
const SVC_PARTICLE: i32 = 18;
const SVC_DAMAGE: i32 = 19;
const SVC_SPAWNSTATIC: i32 = 20;
const SVC_SPAWNBASELINE: i32 = 22;
const SVC_SIGNONNUM: i32 = 25;
pub(crate) const SVC_CENTERPRINT: i32 = 26;
const SVC_SPAWNSTATICSOUND: i32 = 29;
const SVC_CDTRACK: i32 = 32;

const U_MOREBITS: i32 = 1 << 0;
const U_ORIGIN1: i32 = 1 << 1;
const U_ANGLE2: i32 = 1 << 4;
const U_NOLERP: i32 = 1 << 5;
const U_FRAME: i32 = 1 << 6;
const U_SIGNAL: i32 = 1 << 7;
const U_ANGLE1: i32 = 1 << 8;
const U_ANGLE3: i32 = 1 << 9;
const U_MODEL: i32 = 1 << 10;
const U_COLORMAP: i32 = 1 << 11;
const U_SKIN: i32 = 1 << 12;
const U_EFFECTS: i32 = 1 << 13;
const U_LONGENTITY: i32 = 1 << 14;

const SU_VIEWHEIGHT: i32 = 1 << 0;
const SU_IDEALPITCH: i32 = 1 << 1;
const SU_PUNCH1: i32 = 1 << 2;
const SU_VELOCITY1: i32 = 1 << 5;
const SU_ITEMS: i32 = 1 << 9;
const SU_ONGROUND: i32 = 1 << 10;
const SU_INWATER: i32 = 1 << 11;
const SU_WEAPONFRAME: i32 = 1 << 12;
const SU_ARMOR: i32 = 1 << 13;
const SU_WEAPON: i32 = 1 << 14;

const SND_VOLUME: i32 = 1;
const SND_ATTENUATION: i32 = 2;
const DEFAULT_SOUND_PACKET_VOLUME: i32 = 255;
/// The first entity a sound's short cannot carry beside its channel, `ent >= 8192` (NET-6.7).
const LARGE_SOUND_ENTITY: i32 = 8192;
/// The channels a sound's short carries, `channel >= 8` (NET-6.7).
const SOUND_CHANNELS: i32 = 8;
/// What an entity update can take at most, QuakeSpasm's "For float coords and angles the
/// limit is 40" (NET-6.3).
const FITZ_PACKET_SLACK: usize = 40;

/// What a [`Message`] does with a write that does not fit: `allowoverflow` (BUILTIN-13.3,
/// BUILTIN-13.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overflow {
    /// The buffer is emptied and marked overflowed.
    Allowed,
    /// The write is dropped, the fatal error the mock engine reports first.
    #[default]
    Fatal,
}

/// Which game the server runs, which changes how the weapon is sent (NET-4.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GameKind {
    /// Standard Quake: the weapon's item bits.
    #[default]
    Standard,
    /// `-rogue` or `-hipnotic`: the weapon's bit number.
    MissionPack,
}

/// A `sizebuf_t`: bytes written with id's `MSG_Write*` (NET-1.1), up to a size (NET-1.2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    bytes: Vec<u8>,
    max: usize,
    overflow: Overflow,
    overflowed: bool,
    /// The protocol its coordinates and angles are written in (NET-6.2).
    protocol: Protocol,
}

impl Message {
    /// An empty buffer of `max` bytes; one that may overflow is emptied and marked when a
    /// write does not fit (BUILTIN-13.4), one that may not drops the write, which the mock
    /// engine reports as the fatal error first (BUILTIN-13.3).
    #[must_use]
    pub const fn new(max: usize, overflow: Overflow) -> Self {
        Self {
            bytes: Vec::new(),
            max,
            overflow,
            overflowed: false,
            protocol: Protocol::NETQUAKE,
        }
    }

    /// The buffer writing its coordinates and angles in `protocol` (NET-6.2); id's 15 until
    /// it is given one.
    #[must_use]
    pub const fn with_protocol(mut self, protocol: Protocol) -> Self {
        self.protocol = protocol;
        self
    }

    /// The protocol it writes in.
    #[must_use]
    pub const fn protocol(&self) -> Protocol {
        self.protocol
    }

    /// The bytes written so far.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// How many bytes are written, `cursize`.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Whether nothing is written.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// The size, `maxsize`.
    #[must_use]
    pub const fn max(&self) -> usize {
        self.max
    }

    /// Whether a write overflowed since the flag was last reset (BUILTIN-13.4); `SZ_Clear`
    /// leaves it, [`Message::reset_overflow`] clears it.
    #[must_use]
    pub const fn overflowed(&self) -> bool {
        self.overflowed
    }

    /// `overflowed = false`, as `SV_SendClientMessages` does after dropping the client.
    pub const fn reset_overflow(&mut self) {
        self.overflowed = false;
    }

    /// `SZ_Clear`.
    pub fn clear(&mut self) {
        self.bytes.clear();
    }

    /// The bytes, leaving the buffer empty.
    pub fn take(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.bytes)
    }

    /// `SZ_GetSpace` then the copy: `data` appended when it fits; else an overflowing buffer
    /// is emptied, marked and takes `data`, and any other drops it (NET-1.2).
    pub fn write_bytes(&mut self, data: &[u8]) {
        let fits = self
            .bytes
            .len()
            .checked_add(data.len())
            .is_some_and(|total| total <= self.max);
        if !fits {
            if self.overflow == Overflow::Fatal || data.len() > self.max {
                return;
            }
            self.overflowed = true;
            self.bytes.clear();
        }
        self.bytes.extend_from_slice(data);
    }

    /// `MSG_WriteChar` and `MSG_WriteByte`: the low 8 bits (NET-1.1).
    pub fn write_byte(&mut self, c: i32) {
        let [low, ..] = c.to_le_bytes();
        self.write_bytes(&[low]);
    }

    /// `MSG_WriteShort`: the low 16 bits, little-endian (NET-1.1).
    pub fn write_short(&mut self, c: i32) {
        let [a, b, ..] = c.to_le_bytes();
        self.write_bytes(&[a, b]);
    }

    /// `MSG_WriteLong`: all 32 bits, little-endian (NET-1.1).
    pub fn write_long(&mut self, c: i32) {
        self.write_bytes(&c.to_le_bytes());
    }

    /// `MSG_WriteFloat`: the float's bytes, little-endian (NET-1.1).
    pub fn write_float(&mut self, f: f32) {
        self.write_bytes(&f.to_le_bytes());
    }

    /// `MSG_WriteString`: the text and its NUL (NET-1.1).
    pub fn write_string(&mut self, s: &[u8]) {
        let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
        let mut text = s.get(..end).unwrap_or_default().to_vec();
        text.push(0);
        self.write_bytes(&text);
    }

    /// `MSG_WriteCoord`: under 15 the short `(int) (f * 8)` (NET-1.1), under the others as
    /// the protocol's flags say (NET-6.2).
    pub fn write_coord(&mut self, f: f32) {
        match self.protocol.coord(f) {
            WireCoord::Short(v) => self.write_short(v),
            WireCoord::Short24(v, fraction) => {
                self.write_short(v);
                self.write_byte(fraction);
            }
            WireCoord::Long(v) => self.write_long(v),
            WireCoord::Float(v) => self.write_float(v),
        }
    }

    /// `MSG_WriteAngle`: under 15 the byte `((int) f * 256 / 360) & 255` (NET-1.1), under the
    /// others as the protocol's flags say (NET-6.2).
    pub fn write_angle(&mut self, f: f32) {
        let angle = self.protocol.angle(f);
        self.write_wire_angle(angle);
    }

    /// `MSG_WriteAngle16` (NET-6.2).
    pub fn write_angle16(&mut self, f: f32) {
        let angle = self.protocol.angle16(f);
        self.write_wire_angle(angle);
    }

    /// A value as a short when `bits` has `flag`, else a byte (NET-6.4).
    fn write_sized(&mut self, (bits, flag): (i32, i32), value: i32) {
        if bits & flag != 0 {
            self.write_short(value);
        } else {
            self.write_byte(value);
        }
    }

    fn write_wire_angle(&mut self, angle: WireAngle) {
        match angle {
            WireAngle::Byte(v) => self.write_byte(v),
            WireAngle::Short(v) => self.write_short(v),
            WireAngle::Float(v) => self.write_float(v),
        }
    }
}

/// What the world keeps of its BSP for the fat PVS (NET-3.1): the nodes, their planes, each
/// leaf's contents and each leaf's PVS.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Vis {
    /// Each node's plane and children: a node when 0 or more, else leaf `-1 - c`.
    nodes: Vec<(usize, [i32; 2])>,
    planes: Vec<(Vec3, f32)>,
    /// Each leaf's contents.
    leafs: Vec<i32>,
    /// Each leaf's PVS row.
    pvs: Pvs,
    /// Each leaf's PHS row, QuakeWorld's alone (`SV_CalcPHS`, QW-13.4).
    phs: Vec<Vec<u8>>,
    row: usize,
}

impl Vis {
    /// The map's nodes, leafs and PVS, and for QuakeWorld's server its PHS (QW-13.4).
    pub(crate) fn new(bsp: &Bsp<'_>, game: qc_progs::Game) -> Self {
        // `fatbytes = (numleafs + 31) >> 3`; a map without visibility sees everything.
        let row = bsp.leafs.len().saturating_add(ROW_ROUND_UP) >> BYTE_SHIFT;
        let mut vis = Self {
            nodes: bsp.nodes.iter().map(|n| (n.planenum, n.children)).collect(),
            planes: bsp
                .planes
                .iter()
                .map(|p| (Vec3::from(p.normal), p.dist))
                .collect(),
            leafs: bsp.leafs.iter().map(|l| l.contents).collect(),
            pvs: Pvs::new(bsp, row),
            phs: Vec::new(),
            row,
        };
        match game {
            qc_progs::Game::Quake | qc_progs::Game::Hexen2 => {}
            qc_progs::Game::QuakeWorld => vis.calc_phs(),
        }
        vis
    }

    /// `Mod_PointInLeaf (p, sv.worldmodel)`: the leaf `p` is in, walking to a node's front
    /// child when `p` is strictly in front of its plane (BSP-21.1); `None` with no nodes.
    pub(crate) fn point_in_leaf(&self, p: Vec3) -> Option<usize> {
        let mut child = 0_i32;
        for _ in 0..=self.nodes.len() {
            let Ok(node) = usize::try_from(child) else {
                return usize::try_from((-1_i32).wrapping_sub(child)).ok();
            };
            let &(planenum, children) = self.nodes.get(node)?;
            let (normal, dist) = self.planes.get(planenum).copied()?;
            let d = p.dot(normal) - dist;
            child = if d > 0.0 { children[0] } else { children[1] };
        }
        None
    }

    /// Leaf `leaf`'s PVS row, `Mod_LeafPVS` (BSP-6.2): every leaf's for leaf 0.
    pub(crate) fn leaf_row(&self, leaf: usize) -> Option<Vec<u8>> {
        self.pvs.row(leaf)
    }

    /// `SV_FatPVS (org)`: the PVS of every non-solid leaf within 8 units of `org` (NET-3.1).
    pub(crate) fn fat_pvs(&self, org: Vec3) -> Vec<u8> {
        let mut fat = vec![0; self.row];
        if self.nodes.is_empty() {
            return fat;
        }
        let mut stack = vec![0_i32];
        while let Some(child) = stack.pop() {
            let Ok(node) = usize::try_from(child) else {
                // A leaf: `-1 - c`.
                let leaf = usize::try_from((-1_i32).wrapping_sub(child)).unwrap_or(usize::MAX);
                if self.leafs.get(leaf).copied() != Some(CONTENTS_SOLID)
                    && let Some(row) = self.pvs.row(leaf)
                {
                    for (byte, bit) in fat.iter_mut().zip(&row) {
                        *byte |= bit;
                    }
                }
                continue;
            };
            let Some(&(planenum, children)) = self.nodes.get(node) else {
                continue;
            };
            let (normal, dist) = self.planes.get(planenum).copied().unwrap_or_default();
            let d = org.dot(normal) - dist;
            if d > NET_FAT_PVS_DISTANCE {
                stack.push(children[0]);
            } else if d < -NET_FAT_PVS_DISTANCE {
                stack.push(children[1]);
            } else {
                stack.push(children[1]);
                stack.push(children[0]);
            }
        }
        fat
    }
}

/// An edict's `entity_state_t` baseline (NET-2.1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Baseline {
    origin: [f32; 3],
    angles: [f32; 3],
    modelindex: i32,
    frame: i32,
    colormap: i32,
    skin: i32,
    /// Never set by `SV_CreateBaseline`, so 0.
    effects: i32,
    /// FitzQuake's `baseline.alpha` and `baseline.scale` (NET-6.4).
    alpha: EntAlpha,
    scale: EntScale,
    /// Hexen II's bytes beside them (H2-13.2).
    hexen2: hexen2::Hexen2Look,
}

/// The server's message state: the three shared buffers, the client slots, the baselines
/// and the fat PVS data (NET-1.2).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ServerMessages {
    pub(crate) datagram: Message,
    pub(crate) reliable_datagram: Message,
    pub(crate) signon: Message,
    /// QuakeWorld's own buffers (QW-3.10).
    pub(crate) quake_world: quakeworld::QuakeWorldBuffers,
    pub(crate) clients: Clients,
    pub(crate) baselines: Vec<Baseline>,
    pub(crate) vis: Vis,
    /// `standard_quake`: not `-rogue` or `-hipnotic` (NET-4.4).
    pub(crate) game: GameKind,
    /// The progs' two CRCs: the header's names its release, the file's the serverinfo prints.
    pub(crate) crc: ProgsCrc,
    /// `sv.protocol` and `sv.protocolflags` (NET-6.1).
    pub(crate) protocol: Protocol,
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
    pub(crate) fn new(bsp: &Bsp<'_>, crc: ProgsCrc, max: MaxPlayers, game: qc_progs::Game) -> Self {
        Self {
            datagram: Message::new(NET_MAX_DATAGRAM, Overflow::Fatal),
            reliable_datagram: Message::new(NET_MAX_DATAGRAM, Overflow::Fatal),
            signon: Message::new(NET_SIGNON_SIZE, Overflow::Fatal),
            quake_world: quakeworld::QuakeWorldBuffers::default(),
            clients: Clients::new(max, game),
            baselines: Vec::new(),
            vis: Vis::new(bsp, game),
            game: GameKind::Standard,
            crc,
            protocol: Protocol::NETQUAKE,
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
    pub(crate) fn set_protocol(&mut self, protocol: Protocol) {
        self.protocol = protocol;
        let sizes = BufferSizes::of(protocol);
        self.datagram = self.message(sizes.datagram, Overflow::Fatal);
        self.reliable_datagram = self.message(sizes.datagram, Overflow::Fatal);
        self.signon = self.message(sizes.signon, Overflow::Fatal);
        let message = self.message(sizes.msglen, Overflow::Allowed);
        for slot in self.clients.iter_mut() {
            slot.message = message.clone();
        }
    }

    /// A client's reliable message at the protocol's size, which may overflow
    /// (`SV_ConnectClient`'s `allowoverflow = true`).
    pub(crate) fn new_client_message(&self) -> Message {
        self.message(self.sizes().msglen, Overflow::Allowed)
    }

    /// The sizes of the server's buffers in its protocol (NET-6.1).
    fn sizes(&self) -> BufferSizes {
        BufferSizes::of(self.protocol)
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

impl SimCall<'_, '_, '_> {
    /// Whether edict `e` has a model a client could draw, a `modelindex` and a `model` text:
    /// `SV_WriteEntitiesToClient` sends no other edict but the client's own (NET-3.2).
    pub(crate) fn has_model(&self, e: usize) -> bool {
        self.float(e, "modelindex") != 0.0
            && !self.string_text(self.entity_raw(e, "model")).is_empty()
    }

    /// The text of a QuakeC string value: a progs string, or an engine string.
    pub(crate) fn string_text(&self, value: i32) -> Vec<u8> {
        if value >= 0 {
            self.context
                .progs()
                .string(value)
                .map_or_default(<[u8]>::to_vec)
        } else {
            self.sim.engine_string(value).map_or_default(<[u8]>::to_vec)
        }
    }

    /// The joined text of the string parameters from `first` (BUILTIN-7.3); with a
    /// localization loaded, `PF_VarString`'s localized text (RRE-1.9, RRE-1.6).
    fn joined_text(&self, first: u16) -> Vec<u8> {
        let argc = u16::try_from(self.context.machine_view().argc()).unwrap_or(u16::MAX);
        let parms: Vec<Vec<u8>> = (first..argc)
            .map(|n| self.string_text(self.context.parm_raw(n)))
            .collect();
        let localization = &self.sim.mock.engine().localization;
        if localization.is_empty() {
            return parms.concat();
        }
        localization.pf_var_string(&parms)
    }

    /// `WriteString`'s string: localized when a localization is loaded (RRE-1.9, RRE-1.6).
    fn written_text(&self, value: i32) -> Vec<u8> {
        let text = self.string_text(value);
        let localization = &self.sim.mock.engine().localization;
        if localization.is_empty() {
            return text;
        }
        localization.loc_get_string(&text).to_vec()
    }

    /// `SV_ModelIndex`: 0 for an empty name, else the precache entry; a name not precached
    /// is the fatal error (NET-2.1), and in Hexen II a line on the console and 0 (H2-13.9).
    pub(crate) fn model_index(&mut self, name: &[u8]) -> Result<i32, RunError> {
        if name.is_empty() {
            return Ok(0);
        }
        let text = String::from_utf8_lossy(name).into_owned();
        let index = self
            .sim
            .mock
            .engine()
            .precache_index(Precache::Model, &text)
            .and_then(|i| i32::try_from(i).ok());
        match index {
            Some(index) => Ok(index),
            None => match self.game() {
                Game::Hexen2 => Ok(self.hexen2_model_not_precached(name)),
                Game::Quake | Game::QuakeWorld => {
                    Err(self.context.run_error(qc_vm::ErrorKind::Builtin {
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
        self.sim.messages.clients.max().get()
    }

    /// Whether edict number `n` is a client slot, 1 to `maxclients`.
    fn is_client_slot(&self, n: usize) -> bool {
        n >= 1 && n <= self.maxclients()
    }

    // ---- the builtins' bytes (NET-5.1) ----

    /// `bprint`: `svc_print` and the joined text to every active, spawned client
    /// (BUILTIN-11.1).
    pub(crate) fn mirror_bprint(&mut self) {
        let text = self.joined_text(0);
        self.broadcast_print(&text);
    }

    /// `SV_BroadcastPrintf`: `svc_print` and `text` to every active, spawned client
    /// (BUILTIN-11.1, NET-7.6).
    pub(crate) fn broadcast_print(&mut self, text: &[u8]) {
        for client in self.sim.messages.clients.iter_mut() {
            if client.is_active() && client.is_spawned() {
                client.message.write_byte(SVC_PRINT);
                client.message.write_string(text);
            }
        }
    }

    /// `sprint` and `centerprint`: `svc` and the joined text from PARM1 to the client slot
    /// PARM0 names, when it is one (BUILTIN-11.2).
    pub(crate) fn mirror_client_print(&mut self, svc: i32) {
        let value = self.context.parm_raw(PARM0);
        let n = self.edict_of(value);
        if !self.is_client_slot(n) {
            return;
        }
        let text = self.joined_text(1);
        if let Some(client) = self.sim.messages.clients.of_edict_mut(n) {
            client.message.write_byte(svc);
            client.message.write_string(&text);
            if svc == SVC_CENTERPRINT {
                client.show_bot(&text);
            }
        }
    }

    /// `localsound (client, sample)`, `PF_localsound` and `SV_LocalSound` (RRE-2.1): to a
    /// client, `svc_localsound`, a field byte and the sample's precache index as a byte; an
    /// edict that is no client, a sample not precached, an index of 256 or more under
    /// protocol 15, or a message with fewer than 4 bytes free sends nothing.
    ///
    /// # Errors
    ///
    /// The host error `NUM_FOR_EDICT: bad pointer` for an entity outside the edicts in use
    /// (RRE-2.4).
    pub(crate) fn local_sound(&mut self) -> Result<(), RunError> {
        let n = self.num_for_edict(self.context.parm_raw(PARM0))?;
        let sample = self.string_text(self.context.parm_raw(PARM1));
        if !self.is_client_slot(n) {
            // "tried to localsound to a non-client"
            return Ok(());
        }
        let name = String::from_utf8_lossy(&sample).into_owned();
        let Some(index) = self
            .sim
            .mock
            .engine()
            .precache_index(Precache::Sound, &name)
            .filter(|&i| i >= 1)
        else {
            // "SV_LocalSound: <sample> not precached"
            return Ok(());
        };
        // PROTOCOL_NETQUAKE has no SND_LARGESOUND (NET-6.7).
        let large = index > usize::from(u8::MAX);
        if large && self.sim.messages.protocol.is_netquake() {
            return Ok(());
        }
        let index = i32::try_from(index).unwrap_or(0);
        let Some(client) = self.sim.messages.clients.of_edict_mut(n) else {
            return Ok(());
        };
        let message = &mut client.message;
        if message.len() > message.max().saturating_sub(LOCALSOUND_BYTES) {
            return Ok(());
        }
        message.write_byte(SVC_LOCALSOUND);
        if large {
            message.write_byte(SND_LARGESOUND);
            message.write_short(index);
        } else {
            message.write_byte(0);
            message.write_byte(index);
        }
        Ok(())
    }

    /// QuakeSpasm's `G_EDICTNUM` (RRE-2.4): the entity's byte offset divided by the edict size,
    /// truncated as C's `/` is, with no check that it falls on an edict; a number below 0 or at
    /// or past `num_edicts` is the host error `NUM_FOR_EDICT: bad pointer`.
    fn num_for_edict(&self, value: i32) -> Result<usize, RunError> {
        let edicts = self.context.machine_view().edicts();
        value
            .checked_div(edicts.layout().edict_size())
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n < edicts.num_edicts())
            .ok_or_else(|| {
                self.context.run_error(qc_vm::ErrorKind::Host {
                    message: "NUM_FOR_EDICT: bad pointer".to_owned(),
                })
            })
    }

    /// `stuffcmd`: `svc_stufftext` and PARM1 to the client (BUILTIN-11.4).
    pub(crate) fn mirror_stuffcmd(&mut self) {
        let value = self.context.parm_raw(PARM0);
        let n = self.edict_of(value);
        let text = self.string_text(self.context.parm_raw(PARM1));
        if let Some(client) = self.sim.messages.clients.of_edict_mut(n) {
            client.message.write_byte(SVC_STUFFTEXT);
            client.message.write_string(&text);
            client.stuff_bot(&text);
        }
    }

    /// `sound`'s bytes to the unreliable datagram (BUILTIN-12.3), once the mock has
    /// accepted the call.
    pub(crate) fn mirror_sound(&mut self) {
        let ent = self.edict_of(self.context.parm_raw(PARM0));
        let channel = float_to_int(self.context.parm_float(PARM1));
        let sample = self.string_text(self.context.parm_raw(PARM2));
        let volume = float_to_int(self.context.parm_float(PARM3) * VOLUME_SCALE);
        let attenuation = self.context.parm_float(PARM4);
        let name = String::from_utf8_lossy(&sample).into_owned();
        let Some(sound_num) = self
            .sim
            .mock
            .engine()
            .precache_index(Precache::Sound, &name)
            .filter(|&i| i >= 1)
            .and_then(|i| i32::try_from(i).ok())
        else {
            return;
        };
        let centre = self.centre(ent);
        let mut field_mask = 0;
        if volume != DEFAULT_SOUND_PACKET_VOLUME {
            field_mask |= SND_VOLUME;
        }
        #[expect(
            clippy::float_cmp,
            reason = "spec BUILTIN-12.3: the attenuation flag is set when atten is not 1.0 exactly"
        )]
        if attenuation != 1.0 {
            field_mask |= SND_ATTENUATION;
        }
        let number = i32::try_from(ent).unwrap_or(0);
        // NET-6.7: FitzQuake's large entity and sound, which 15 does not send at all.
        let netquake = self.sim.messages.protocol.is_netquake();
        if number >= LARGE_SOUND_ENTITY {
            if netquake {
                return;
            }
            field_mask |= SND_LARGEENTITY;
        }
        if sound_num > i32::from(u8::MAX) || channel >= SOUND_CHANNELS {
            if netquake {
                return;
            }
            field_mask |= SND_LARGESOUND;
        }
        let datagram = &mut self.sim.messages.datagram;
        datagram.write_byte(SVC_SOUND);
        datagram.write_byte(field_mask);
        if field_mask & SND_VOLUME != 0 {
            datagram.write_byte(volume);
        }
        if field_mask & SND_ATTENUATION != 0 {
            datagram.write_byte(float_to_int(attenuation * ATTENUATION_SCALE));
        }
        if field_mask & SND_LARGEENTITY != 0 {
            datagram.write_short(number);
            datagram.write_byte(channel);
        } else {
            datagram.write_short((number << SOUND_CHANNEL_SHIFT) | channel);
        }
        if field_mask & SND_LARGESOUND != 0 {
            datagram.write_short(sound_num);
        } else {
            datagram.write_byte(sound_num);
        }
        for c in centre.get() {
            datagram.write_coord(c);
        }
    }

    /// `ambientsound`'s bytes to the signon buffer (BUILTIN-12.4).
    pub(crate) fn mirror_ambientsound(&mut self) {
        let pos = self.context.parm_vector(PARM0);
        let sample = self.string_text(self.context.parm_raw(PARM1));
        let vol = self.context.parm_float(PARM2);
        let atten = self.context.parm_float(PARM3);
        let name = String::from_utf8_lossy(&sample).into_owned();
        let Some(sound_num) = self
            .sim
            .mock
            .engine()
            .precache_index(Precache::Sound, &name)
            .and_then(|i| i32::try_from(i).ok())
        else {
            return;
        };
        // NET-6.5: a sound past 255 is `svc_spawnstaticsound2`'s, which 15 does not send.
        let large = sound_num > i32::from(u8::MAX);
        if large && self.sim.messages.protocol.is_netquake() {
            return;
        }
        let signon = &mut self.sim.messages.signon;
        signon.write_byte(if large {
            SVC_SPAWNSTATICSOUND2
        } else {
            SVC_SPAWNSTATICSOUND
        });
        for c in pos {
            signon.write_coord(c);
        }
        if large {
            signon.write_short(sound_num);
        } else {
            signon.write_byte(sound_num);
        }
        signon.write_byte(float_to_int(vol * VOLUME_SCALE));
        signon.write_byte(float_to_int(atten * ATTENUATION_SCALE));
    }

    /// `particle`'s bytes to the unreliable datagram (BUILTIN-12.5).
    pub(crate) fn mirror_particle(&mut self) {
        let org = self.context.parm_vector(PARM0);
        let dir = self.context.parm_vector(PARM1);
        let color = float_to_int(self.context.parm_float(PARM2));
        let count = float_to_int(self.context.parm_float(PARM3));
        let datagram = &mut self.sim.messages.datagram;
        datagram.write_byte(SVC_PARTICLE);
        for c in org {
            datagram.write_coord(c);
        }
        for d in dir {
            datagram.write_byte(
                float_to_int(d * PARTICLE_DIR_SCALE).clamp(i32::from(i8::MIN), i32::from(i8::MAX)),
            );
        }
        datagram.write_byte(count);
        datagram.write_byte(color);
    }

    /// `lightstyle`'s bytes to every active or spawned client while the server is active
    /// (BUILTIN-12.7).
    pub(crate) fn mirror_lightstyle(&mut self) {
        if !self.sim.mock.engine().server_active {
            return;
        }
        let style = float_to_int(self.context.parm_float(PARM0));
        let value = self.string_text(self.context.parm_raw(PARM1));
        for client in self.sim.messages.clients.iter_mut() {
            if client.is_active() || client.is_spawned() {
                client.message.write_byte(SVC_LIGHTSTYLE);
                client.message.write_byte(style);
                client.message.write_string(&value);
            }
        }
    }

    /// `makestatic`'s bytes to the signon buffer (BUILTIN-12.8), read from the edict before
    /// the mock frees it; none for a static QuakeSpasm does not send (NET-6.5).
    pub(crate) fn static_bytes(&mut self) -> Result<Vec<u8>, RunError> {
        let ent = self.edict_of(self.context.parm_raw(PARM0));
        let model = self.string_text(self.entity_raw(ent, "model"));
        let modelindex = self.model_index(&model)?;
        let frame = float_to_int(self.float(ent, "frame"));
        let messages = &self.sim.messages;
        let protocol = messages.protocol;
        let alpha = messages.alpha(ent);
        let mut bits = 0;
        // "don't send invisible static entities": id's 15 has no alpha.
        if !protocol.is_netquake() && alpha.is_zero() {
            return Ok(Vec::new());
        }
        let mut scale = EntScale::DEFAULT;
        if protocol.is_netquake() {
            // "can't display the correct model & frame, so don't show it at all"
            if modelindex & HIGH_BYTE != 0 || frame & HIGH_BYTE != 0 {
                return Ok(Vec::new());
            }
        } else {
            if modelindex & HIGH_BYTE != 0 {
                bits |= B_LARGEMODEL;
            }
            if frame & HIGH_BYTE != 0 {
                bits |= B_LARGEFRAME;
            }
            if alpha != EntAlpha::DEFAULT {
                bits |= B_ALPHA;
            }
            match protocol.version() {
                ProtocolVersion::Rmq => {
                    scale = self.scale_of(ent);
                    if scale != EntScale::DEFAULT {
                        bits |= B_SCALE;
                    }
                }
                ProtocolVersion::NetQuake
                | ProtocolVersion::FitzQuake
                | ProtocolVersion::Hexen2 => {}
            }
        }
        let mut out = messages.message(messages.sizes().signon, Overflow::Fatal);
        if bits == 0 {
            out.write_byte(SVC_SPAWNSTATIC);
        } else {
            out.write_byte(SVC_SPAWNSTATIC2);
            out.write_byte(bits);
        }
        out.write_sized((bits, B_LARGEMODEL), modelindex);
        out.write_sized((bits, B_LARGEFRAME), frame);
        out.write_byte(float_to_int(self.float(ent, "colormap")));
        out.write_byte(float_to_int(self.float(ent, "skin")));
        let origin = self.vector(ent, "origin").get();
        let angles = self.angles(ent, "angles");
        for (o, a) in origin.into_iter().zip(angles) {
            out.write_coord(o);
            out.write_angle(a);
        }
        if bits & B_ALPHA != 0 {
            out.write_byte(i32::from(alpha.byte()));
        }
        if bits & B_SCALE != 0 {
            out.write_byte(i32::from(scale.byte()));
        }
        Ok(out.take())
    }

    /// `ent->scale` from the progs' `scale` field, `ENTSCALE_DEFAULT` when the progs has none
    /// (NET-6.8).
    fn scale_of(&self, ent: usize) -> EntScale {
        self.progs_field(ent, "scale")
            .map_or(EntScale::DEFAULT, |value| EntScale::encode(value.as_f32()))
    }

    /// `ent->alpha` as `SV_WriteEntitiesToClient` makes it when the progs has an `alpha`
    /// field, `pr_alpha_supported`; else the byte the edict holds (NET-6.8).
    fn alpha_of(&mut self, ent: usize) -> EntAlpha {
        if let Some(value) = self.progs_field(ent, "alpha") {
            self.sim
                .messages
                .set_alpha(ent, EntAlpha::encode(value.as_f32()));
        }
        self.sim.messages.alpha(ent)
    }

    /// The buffer a `Write*` builtin's PARM0 names (BUILTIN-13.1), `None` for an edict that is
    /// no client slot.
    fn write_dest(&mut self) -> Option<&mut Message> {
        let to = float_to_int(self.context.parm_float(PARM0));
        let msg_entity = self.edict_of(self.global("msg_entity").as_i32());
        let messages = &mut self.sim.messages;
        match to {
            0 => Some(&mut messages.datagram),
            1 => messages
                .clients
                .of_edict_mut(msg_entity)
                .map(|client| &mut client.message),
            2 => Some(&mut messages.reliable_datagram),
            3 => Some(&mut messages.signon),
            _ => None,
        }
    }

    /// A `Write*` builtin's bytes (BUILTIN-13.2), `number` its builtin number.
    pub(crate) fn mirror_write(&mut self, number: u32) {
        let value = self.context.parm_float(PARM1);
        let raw = self.context.parm_raw(PARM1);
        let text = (number == WRITE_STRING).then(|| self.written_text(raw));
        let entity =
            (number == WRITE_ENTITY).then(|| i32::try_from(self.edict_of(raw)).unwrap_or(0));
        let Some(message) = self.write_dest() else {
            return;
        };
        match number {
            WRITE_BYTE | WRITE_CHAR => message.write_byte(float_to_int(value)),
            WRITE_SHORT => message.write_short(float_to_int(value)),
            WRITE_LONG => message.write_long(float_to_int(value)),
            WRITE_COORD => message.write_coord(value),
            WRITE_ANGLE => message.write_angle(value),
            WRITE_STRING => message.write_string(&text.unwrap_or_default()),
            WRITE_ENTITY => message.write_short(entity.unwrap_or(0)),
            _ => {}
        }
    }

    // ---- connecting (NET-2) ----

    /// `SV_CreateBaseline` (NET-2.1): every edict in use that is a client slot or has a
    /// model, into the signon buffer.
    pub(crate) fn create_baselines(&mut self) -> Result<(), RunError> {
        let count = self.context.machine_view().edicts().num_edicts();
        let mut baselines = vec![Baseline::default(); count];
        for n in 0..count {
            if self
                .context
                .machine_view()
                .edicts()
                .is_free(EdictNumber::new(n))
                != Some(false)
            {
                continue;
            }
            // NET-2.1, QW-7.3: the slots kept for clients, `svs.maxclients` or `MAX_CLIENTS`.
            let client = self
                .context
                .machine_view()
                .edicts()
                .is_client(EdictNumber::new(n));
            if !client && n != 0 && self.float(n, "modelindex") == 0.0 {
                continue;
            }
            match self.game() {
                Game::Hexen2 => {
                    let baseline = self.hexen2_baseline(n)?;
                    if let Some(slot) = baselines.get_mut(n) {
                        *slot = baseline;
                    }
                    continue;
                }
                Game::Quake | Game::QuakeWorld => {}
            }
            let (colormap, modelindex) = if client {
                (
                    i32::try_from(n).unwrap_or(0),
                    self.model_index(b"progs/player.mdl")?,
                )
            } else {
                let model = self.string_text(self.entity_raw(n, "model"));
                (0, self.model_index(&model)?)
            };
            let protocol = self.sim.messages.protocol;
            // NET-6.4: a client's alpha and scale are the defaults, another's its own.
            let (alpha, scale) = if client {
                (EntAlpha::DEFAULT, EntScale::DEFAULT)
            } else {
                let scale = match protocol.version() {
                    ProtocolVersion::Rmq => self.scale_of(n),
                    ProtocolVersion::NetQuake
                    | ProtocolVersion::FitzQuake
                    | ProtocolVersion::Hexen2 => EntScale::DEFAULT,
                };
                (self.sim.messages.alpha(n), scale)
            };
            let mut baseline = Baseline {
                origin: self.vector(n, "origin").get(),
                angles: self.angles(n, "angles"),
                modelindex,
                frame: float_to_int(self.float(n, "frame")),
                colormap,
                skin: float_to_int(self.float(n, "skin")),
                effects: 0,
                alpha,
                scale,
                hexen2: hexen2::Hexen2Look::default(),
            };
            // QW-3.10: QuakeWorld's baseline has no protocol to fit and no high bytes to drop.
            match self.game() {
                Game::QuakeWorld => {
                    self.quake_world_baseline_signon(n, &baseline)?;
                    if let Some(slot) = baselines.get_mut(n) {
                        *slot = baseline;
                    }
                    continue;
                }
                Game::Quake | Game::Hexen2 => {}
            }
            let mut bits = 0;
            if protocol.is_netquake() {
                // "still want to send baseline in PROTOCOL_NETQUAKE, so reset these values"
                if baseline.modelindex & HIGH_BYTE != 0 {
                    baseline.modelindex = 0;
                }
                if baseline.frame & HIGH_BYTE != 0 {
                    baseline.frame = 0;
                }
                baseline.alpha = EntAlpha::DEFAULT;
                baseline.scale = EntScale::DEFAULT;
            } else {
                if baseline.modelindex & HIGH_BYTE != 0 {
                    bits |= B_LARGEMODEL;
                }
                if baseline.frame & HIGH_BYTE != 0 {
                    bits |= B_LARGEFRAME;
                }
                if baseline.alpha != EntAlpha::DEFAULT {
                    bits |= B_ALPHA;
                }
                if baseline.scale != EntScale::DEFAULT {
                    bits |= B_SCALE;
                }
            }
            if let Some(slot) = baselines.get_mut(n) {
                *slot = baseline;
            }
            let signon = &mut self.sim.messages.signon;
            if bits == 0 {
                signon.write_byte(SVC_SPAWNBASELINE);
                signon.write_short(i32::try_from(n).unwrap_or(0));
            } else {
                signon.write_byte(SVC_SPAWNBASELINE2);
                signon.write_short(i32::try_from(n).unwrap_or(0));
                signon.write_byte(bits);
            }
            signon.write_sized((bits, B_LARGEMODEL), baseline.modelindex);
            signon.write_sized((bits, B_LARGEFRAME), baseline.frame);
            signon.write_byte(baseline.colormap);
            signon.write_byte(baseline.skin);
            for (o, a) in baseline.origin.into_iter().zip(baseline.angles) {
                signon.write_coord(o);
                signon.write_angle(a);
            }
            if bits & B_ALPHA != 0 {
                signon.write_byte(i32::from(baseline.alpha.byte()));
            }
            if bits & B_SCALE != 0 {
                signon.write_byte(i32::from(baseline.scale.byte()));
            }
        }
        self.sim.messages.baselines = baselines;
        Ok(())
    }

    /// `len` bytes the server writes to QuakeWorld's buffer `dest` (QW-3.10), failing as
    /// `SZ_GetSpace` does when they do not fit.
    pub(crate) fn append_quake_world(
        &mut self,
        dest: MessageDest,
        len: usize,
    ) -> Result<(), RunError> {
        let appended = self
            .sim
            .mock
            .engine_mut()
            .append_quake_world_message(dest, len);
        appended.map_err(|overflow| self.fatal(&overflow.fatal(len)))
    }

    /// `Cvar_Set (name, value)` through [`MockEngine::cvar_set`] (QW-9.4): whether the setting
    /// existed, failing as `SZ_GetSpace` does when a serverinfo change does not fit.
    ///
    /// [`MockEngine::cvar_set`]: qc_builtins::mock::MockEngine::cvar_set
    pub(crate) fn cvar_set(&mut self, name: &str, value: &str) -> Result<bool, RunError> {
        let before = self.sim.mock.engine().buffers.reliable;
        let set = self.sim.mock.engine_mut().cvar_set(name, value);
        let existed = set.map_err(|fatal| self.fatal(&fatal))?;
        self.serverinfo_change_quakeworld(name.as_bytes(), value.as_bytes(), before);
        Ok(existed)
    }

    /// `SV_SendServerInfoChange (key, value)` through
    /// [`MockEngine::send_server_info_change`] (QW-15.5), failing as `SZ_GetSpace` does when the
    /// change does not fit.
    ///
    /// [`MockEngine::send_server_info_change`]:
    /// qc_builtins::mock::MockEngine::send_server_info_change
    pub(crate) fn send_server_info_change(
        &mut self,
        key: &[u8],
        value: &[u8],
    ) -> Result<(), RunError> {
        let before = self.sim.mock.engine().buffers.reliable;
        let sent = self
            .sim
            .mock
            .engine_mut()
            .send_server_info_change(key, value);
        sent.map_err(|fatal| self.fatal(&fatal))?;
        self.serverinfo_change_quakeworld(key, value, before);
        Ok(())
    }

    /// The run error of the engine's fatal error `fatal`.
    fn fatal(&self, fatal: &FatalError) -> RunError {
        self.context.run_error(ErrorKind::Fatal {
            message: fatal.to_string(),
        })
    }

    /// `SV_SendServerinfo` (NET-2.2), to client `client`.
    pub(crate) fn send_serverinfo(&mut self, client: ClientId) {
        let engine = self.sim.mock.engine();
        let cvar = |name: &str| {
            engine
                .cvars
                .text(name)
                .map_or(0.0, |t| c_atof(t.as_bytes()))
        };
        let hexen2 = match self.game() {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        // H2-13.5: Hexen II tests `coop.integer` and `deathmatch.integer`, the values truncated.
        let deathmatch = if hexen2 {
            float_to_int(cvar("coop")) == 0 && float_to_int(cvar("deathmatch")) != 0
        } else {
            cvar("coop") == 0.0 && cvar("deathmatch") != 0.0
        };
        let game = if deathmatch {
            NET_GAME_DEATHMATCH
        } else {
            NET_GAME_COOP
        };
        let maxclients = i32::try_from(self.maxclients()).unwrap_or(0);
        let protocol = self.sim.messages.protocol;
        // NET-6.1: "only send the first 256 model and sound precaches if protocol is 15".
        let sent = if protocol.is_netquake() {
            usize::from(u8::MAX)
        } else {
            usize::MAX
        };
        let models: Vec<Vec<u8>> = engine
            .model_precache
            .iter()
            .skip(1)
            .take_while(|m| !m.is_empty())
            .take(sent)
            .map(|m| m.as_bytes().to_vec())
            .collect();
        let sounds: Vec<Vec<u8>> = engine
            .sound_precache
            .iter()
            .skip(1)
            .take_while(|s| !s.is_empty())
            .take(sent)
            .map(|s| s.as_bytes().to_vec())
            .collect();
        let crc = self.sim.messages.crc.file;
        // H2-13.5: Hexen II's level name, CD track and MIDI name.
        let (version, message_text, track, midi) = if hexen2 {
            let music = &self.sim.messages.hexen2.music;
            (
                hexen2::H2_ENGINE_VERSION,
                self.hexen2_level_name(),
                i32::from(music.cd_track()),
                Some(music.midi_name().to_vec()),
            )
        } else {
            (
                NET_VERSION,
                self.string_text(self.entity_raw(0, "message")),
                float_to_int(self.float(0, "sounds")),
                None,
            )
        };
        let Some(slot) = self.sim.messages.clients.get_mut(client) else {
            return;
        };
        let message = &mut slot.message;
        message.write_byte(SVC_PRINT);
        message.write_string(format!("\x02\nVERSION {version} SERVER ({crc} CRC)").as_bytes());
        message.write_byte(SVC_SERVERINFO);
        message.write_long(protocol.version().number());
        match protocol.version() {
            ProtocolVersion::Rmq => {
                message.write_long(i32::from_le_bytes(protocol.flags().bits().to_le_bytes()));
            }
            ProtocolVersion::NetQuake | ProtocolVersion::FitzQuake | ProtocolVersion::Hexen2 => {}
        }
        message.write_byte(maxclients);
        message.write_byte(game);
        // H2-13.5: `if (sv_protocol > PROTOCOL_RAVEN_111)`, so always at 19.
        if hexen2 && game == NET_GAME_DEATHMATCH {
            message.write_short(hexen2::H2_KING_OF_HILL);
        }
        message.write_string(&message_text);
        for model in &models {
            message.write_string(model);
        }
        message.write_byte(0);
        for sound in &sounds {
            message.write_string(sound);
        }
        message.write_byte(0);
        message.write_byte(SVC_CDTRACK);
        message.write_byte(track);
        message.write_byte(track);
        if let Some(midi) = midi {
            message.write_byte(SVC_MIDI_NAME);
            message.write_string(&midi);
        }
        message.write_byte(SVC_SETVIEW);
        message.write_short(i32::try_from(client.edict()).unwrap_or(0));
        message.write_byte(SVC_SIGNONNUM);
        message.write_byte(1);
        slot.sendsignon = true;
        if let Some(flags) = slot.quake_mut() {
            flags.spawned = false;
        }
    }

    /// `Host_PreSpawn_f` (NET-2.3).
    pub(crate) fn prespawn(&mut self, client: ClientId) {
        let signon = self.sim.messages.signon.bytes().to_vec();
        let Some(slot) = self.sim.messages.clients.get_mut(client) else {
            return;
        };
        slot.message.write_bytes(&signon);
        slot.message.write_byte(SVC_SIGNONNUM);
        slot.message.write_byte(2);
        slot.sendsignon = true;
    }

    /// A signon stage's message sent, as `SV_SendClientMessages` sends it at the end of the
    /// stage's frame when `sendsignon` is set (NET-1.6).
    pub(crate) fn flush_signon(&mut self, client: ClientId) {
        let Some(slot) = self.sim.messages.clients.get_mut(client) else {
            return;
        };
        if slot.sendsignon && !slot.message.is_empty() {
            slot.send_message();
        }
        slot.sendsignon = false;
    }

    /// `SZ_Clear (&host_client->message)`, where Hexen II's `Host_Spawn_f` makes it, before the
    /// entrance script (H2-29.4).
    pub(crate) fn clear_client_message(&mut self, client: ClientId) {
        if let Some(slot) = self.sim.messages.clients.get_mut(client) {
            slot.message.clear();
        }
    }

    /// `Host_Spawn_f`'s message, after the client has entered (NET-2.4).
    pub(crate) fn spawn_message(&mut self, client: ClientId) -> Result<(), RunError> {
        let time = double_to_float(self.clock());
        let styles: Vec<Vec<u8>> = (0..MAX_LIGHTSTYLES)
            .map(|i| {
                self.sim
                    .mock
                    .engine()
                    .lightstyles
                    .get(i)
                    .and_then(|s| s.as_ref())
                    .map_or_default(|s| s.as_bytes().to_vec())
            })
            .collect();
        let stats = [
            (STAT_TOTALSECRETS, "total_secrets"),
            (STAT_TOTALMONSTERS, "total_monsters"),
            (STAT_SECRETS, "found_secrets"),
            (STAT_MONSTERS, "killed_monsters"),
        ]
        .map(|(stat, name)| (stat, float_to_int(self.global(name).as_f32())));
        let angles = self.angles(client.edict(), "angles");
        let hexen2 = match self.game() {
            Game::Hexen2 => true,
            Game::Quake | Game::QuakeWorld => false,
        };
        // H2-13.17: Hexen II's `SV_UpdateEffects`, after the stats.
        let effects = if hexen2 {
            self.hexen2_update_effects()?
        } else {
            Vec::new()
        };
        // NET-7.5: every slot's name, frags and colours, the slot's own among them.
        // H2-13.6: and Hexen II's class, after the name.
        let scores: Vec<(Vec<u8>, Option<f32>, i32, i32)> = self
            .sim
            .messages
            .clients
            .iter()
            .map(|(_, slot)| {
                let class = match slot.lifecycle() {
                    Lifecycle::Hexen2(client) => Some(&**client),
                    Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => None,
                }
                .map(|client| client.playerclass);
                (slot.name.clone(), class, slot.old_frags, slot.colors)
            })
            .collect();
        {
            let Some(slot) = self.sim.messages.clients.get_mut(client) else {
                return Ok(());
            };
            let message = &mut slot.message;
            // "send all current names, colors, and frag counts": `SZ_Clear` first, so what
            // `ClientConnect` and `PutClientInServer` wrote to the client is dropped; Hexen II
            // cleared it before them (H2-29.4).
            if !hexen2 {
                message.clear();
            }
            message.write_byte(SVC_TIME);
            message.write_float(time);
            for (i, (name, class, old_frags, colors)) in scores.iter().enumerate() {
                let i = i32::try_from(i).unwrap_or(0);
                message.write_byte(SVC_UPDATENAME);
                message.write_byte(i);
                message.write_string(name);
                if let Some(class) = class {
                    message.write_byte(SVC_UPDATECLASS);
                    message.write_byte(i);
                    message.write_byte(float_to_int(*class));
                }
                message.write_byte(SVC_UPDATEFRAGS);
                message.write_byte(i);
                message.write_short(*old_frags);
                message.write_byte(SVC_UPDATECOLORS);
                message.write_byte(i);
                message.write_byte(*colors);
            }
            for (i, style) in styles.iter().enumerate() {
                message.write_byte(SVC_LIGHTSTYLE);
                message.write_byte(i32::try_from(i).unwrap_or(0));
                message.write_string(style);
            }
            for (stat, value) in stats {
                message.write_byte(SVC_UPDATESTAT);
                message.write_byte(stat);
                message.write_long(value);
            }
            message.write_bytes(&effects);
            message.write_byte(SVC_SETANGLE);
            message.write_angle(angles[0]);
            message.write_angle(angles[1]);
            message.write_angle(0.0);
        }
        let msglen = self.sim.messages.sizes().msglen;
        let mut data = self.sim.messages.message(msglen, Overflow::Allowed);
        self.write_clientdata(client.edict(), &mut data, Inventory::InMessage)?;
        let Some(slot) = self.sim.messages.clients.get_mut(client) else {
            return Ok(());
        };
        slot.message.write_bytes(data.bytes());
        slot.message.write_byte(SVC_SIGNONNUM);
        slot.message.write_byte(SIGNON_BEGIN);
        slot.sendsignon = true;
        Ok(())
    }

    /// `Host_Begin_f` (NET-2.5), and the signon messages sent as one reliable packet: the
    /// local client answered each stage at once, so the datagrams start with the next
    /// frame.
    pub(crate) fn begin(&mut self, client: ClientId) {
        let Some(slot) = self.sim.messages.clients.get_mut(client) else {
            return;
        };
        if let Some(flags) = slot.quake_mut() {
            flags.spawned = true;
        }
        slot.sendsignon = false;
        if !slot.message.is_empty() {
            slot.send_message();
        }
    }

    // ---- each frame (NET-1, NET-3, NET-4) ----

    /// `SV_SendClientMessages` (NET-1.6): the reliable updates, then for each active client
    /// its datagram when it is spawned, and its message when it holds anything, then the
    /// muzzle flashes cleared.
    pub(crate) fn send_client_messages(&mut self) -> Result<(), RunError> {
        self.update_to_reliable_messages();
        for id in self.sim.messages.clients.max().ids() {
            let Some(slot) = self.sim.messages.clients.get(id) else {
                continue;
            };
            if !slot.is_active() {
                continue;
            }
            let is_listening = self.sim.messages.listeners == Listeners::Here;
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
                if let Some(slot) = self.sim.messages.clients.get_mut(id) {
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
            let Some(slot) = self.sim.messages.clients.get_mut(id) else {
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
        // SV_CleanupEnts.
        let count = self.context.machine_view().edicts().num_edicts();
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
        for id in self.sim.messages.clients.max().ids() {
            let value = self.float(id.edict(), "frags");
            let frags = float_to_int(value);
            let clients = &mut self.sim.messages.clients;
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
        let reliable = self.sim.messages.reliable_datagram.take();
        for client in self.sim.messages.clients.iter_mut() {
            if client.is_active() {
                client.message.write_bytes(&reliable);
            }
        }
    }

    /// `SV_SendClientDatagram` (NET-1.5): the datagram for the client `id`, whose entities
    /// Hexen II's server prepares as its own (H2-13.10).
    fn client_datagram(&mut self, id: ClientId) -> Result<Vec<u8>, RunError> {
        let client = id.edict();
        let datagram = self.sim.messages.sizes().datagram;
        let mut msg = self.sim.messages.message(datagram, Overflow::Fatal);
        msg.write_byte(SVC_TIME);
        msg.write_float(double_to_float(self.clock()));
        self.write_clientdata(client, &mut msg, Inventory::ClientMessage)?;
        match self.game() {
            Game::Hexen2 => {
                self.hexen2_entities(id, &mut msg)?;
            }
            Game::Quake | Game::QuakeWorld => {
                self.write_entities(client, &mut msg);
            }
        }
        // VIEW-7.11: QuakeSpasm's `stats:` label, where the entities end.
        let size = PacketSize {
            size: i32::try_from(msg.len()).unwrap_or(i32::MAX),
            max: i32::try_from(msg.max()).unwrap_or(i32::MAX),
        };
        self.sim.messages.counts.packets.push(size);
        let datagram = &self.sim.messages.datagram;
        if msg.len().saturating_add(datagram.len()) < msg.max() {
            msg.write_bytes(datagram.bytes());
        }
        // H2-13.17: then Hexen II's own datagram, if there is room, which is emptied.
        if let Some(hexen2) =
            self.sim
                .messages
                .clients
                .get_mut(id)
                .and_then(|slot| match slot.lifecycle_mut() {
                    Lifecycle::Hexen2(client) => Some(&mut **client),
                    Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => None,
                })
        {
            let own = hexen2.datagram.bytes();
            if msg.len().saturating_add(own.len()) < msg.max() {
                msg.write_bytes(own);
            }
            hexen2.datagram.clear();
        }
        Ok(msg.take())
    }

    /// `SV_WriteEntitiesToClient` (NET-3.2, NET-3.3), and FitzQuake's bits under 666 and 999
    /// (NET-6.3).
    #[expect(
        clippy::too_many_lines,
        reason = "SV_WriteEntitiesToClient's one loop, the bits then the bytes, reads best whole"
    )]
    fn write_entities(&mut self, client: usize, msg: &mut Message) {
        let eye = self.vector(client, "origin") + self.vector(client, "view_ofs");
        let pvs = self.sim.messages.vis.fat_pvs(eye);
        let count = self.context.machine_view().edicts().num_edicts();
        let protocol = msg.protocol();
        let slack = if protocol.is_netquake() {
            NET_PACKET_SLACK
        } else {
            FITZ_PACKET_SLACK
        };
        for e in 1..count {
            if e != client {
                if !self.has_model(e) {
                    continue;
                }
                // NET-6.3: "don't send model>255 entities if protocol is 15".
                if protocol.is_netquake()
                    && float_to_int(self.float(e, "modelindex")) & HIGH_BYTE != 0
                {
                    continue;
                }
                let visible = self.sim.collision.leafs_of(e).iter().any(|&leaf| {
                    usize::try_from(leaf).ok().is_some_and(|leaf| {
                        pvs.get(leaf >> BYTE_SHIFT)
                            .is_some_and(|byte| byte & (1 << (leaf & BIT_MASK)) != 0)
                    })
                });
                if !visible {
                    continue;
                }
            }
            if msg.max().saturating_sub(msg.len()) < slack {
                return;
            }
            let baseline = self
                .sim
                .messages
                .baselines
                .get(e)
                .copied()
                .unwrap_or_default();
            let origin = self.vector(e, "origin").get();
            let angles = self.angles(e, "angles");
            let mut bits = 0;
            for (i, (o, b)) in origin.into_iter().zip(baseline.origin).enumerate() {
                let miss = o - b;
                if f64::from(miss) < -ORIGIN_TOLERANCE || f64::from(miss) > ORIGIN_TOLERANCE {
                    bits |= U_ORIGIN1 << i;
                }
            }
            #[expect(
                clippy::float_cmp,
                reason = "spec NET-3.3: an angle and a field are sent when they differ from the baseline exactly"
            )]
            {
                if angles[0] != baseline.angles[0] {
                    bits |= U_ANGLE1;
                }
                if angles[1] != baseline.angles[1] {
                    bits |= U_ANGLE2;
                }
                if angles[2] != baseline.angles[2] {
                    bits |= U_ANGLE3;
                }
                if self.movetype(e) == MoveType::Step {
                    bits |= U_NOLERP;
                }
                if int_to_float(baseline.colormap) != self.float(e, "colormap") {
                    bits |= U_COLORMAP;
                }
                if int_to_float(baseline.skin) != self.float(e, "skin") {
                    bits |= U_SKIN;
                }
                if int_to_float(baseline.frame) != self.float(e, "frame") {
                    bits |= U_FRAME;
                }
                if int_to_float(baseline.effects) != self.float(e, "effects") {
                    bits |= U_EFFECTS;
                }
                if int_to_float(baseline.modelindex) != self.float(e, "modelindex") {
                    bits |= U_MODEL;
                }
            }
            let mut alpha = EntAlpha::DEFAULT;
            let mut scale = EntScale::DEFAULT;
            if !protocol.is_netquake() {
                alpha = self.alpha_of(e);
                // "don't send invisible entities unless they have effects"
                if alpha.is_zero() && float_to_int(self.float(e, "effects")) == 0 {
                    continue;
                }
                scale = self.scale_of(e);
                let frame = float_to_int(self.float(e, "frame"));
                let modelindex = float_to_int(self.float(e, "modelindex"));
                if baseline.alpha != alpha {
                    bits |= U_ALPHA;
                }
                if baseline.scale != scale {
                    bits |= U_SCALE;
                }
                if bits & U_FRAME != 0 && frame & HIGH_BYTE != 0 {
                    bits |= U_FRAME2;
                }
                if bits & U_MODEL != 0 && modelindex & HIGH_BYTE != 0 {
                    bits |= U_MODEL2;
                }
                if self.sim.messages.send_interval(e) == ThinkInterval::Sent {
                    bits |= U_LERPFINISH;
                }
                if bits >= THIRD_BYTE {
                    bits |= U_EXTEND1;
                }
                if bits >= FOURTH_BYTE {
                    bits |= U_EXTEND2;
                }
            }
            if e >= LONG_ENTITY {
                bits |= U_LONGENTITY;
            }
            if bits >= MORE_BITS {
                bits |= U_MOREBITS;
            }
            msg.write_byte(bits | U_SIGNAL);
            if bits & U_MOREBITS != 0 {
                msg.write_byte(bits >> SECOND_BYTE_SHIFT);
            }
            if bits & U_EXTEND1 != 0 {
                msg.write_byte(bits >> THIRD_SHIFT);
            }
            if bits & U_EXTEND2 != 0 {
                msg.write_byte(bits >> FOURTH_SHIFT);
            }
            let number = i32::try_from(e).unwrap_or(0);
            if bits & U_LONGENTITY != 0 {
                msg.write_short(number);
            } else {
                msg.write_byte(number);
            }
            for (bit, field) in [
                (U_MODEL, "modelindex"),
                (U_FRAME, "frame"),
                (U_COLORMAP, "colormap"),
                (U_SKIN, "skin"),
                (U_EFFECTS, "effects"),
            ] {
                if bits & bit != 0 {
                    msg.write_byte(float_to_int(self.float(e, field)));
                }
            }
            let axes = origin
                .into_iter()
                .zip(angles)
                .zip([U_ANGLE1, U_ANGLE2, U_ANGLE3]);
            for (i, ((o, a), angle_bit)) in axes.enumerate() {
                if bits & (U_ORIGIN1 << i) != 0 {
                    msg.write_coord(o);
                }
                if bits & angle_bit != 0 {
                    msg.write_angle(a);
                }
            }
            if bits & U_ALPHA != 0 {
                msg.write_byte(i32::from(alpha.byte()));
            }
            if bits & U_SCALE != 0 {
                msg.write_byte(i32::from(scale.byte()));
            }
            if bits & U_FRAME2 != 0 {
                msg.write_byte(float_to_int(self.float(e, "frame")) >> HIGH_SHIFT);
            }
            if bits & U_MODEL2 != 0 {
                msg.write_byte(float_to_int(self.float(e, "modelindex")) >> HIGH_SHIFT);
            }
            if bits & U_LERPFINISH != 0 {
                // "`(byte)(Q_rint((ent->v.nextthink-sv.time)*255))`", sv.time this frame's end.
                // The float less the double `sv.time`, times 255, in double.
                let ahead = f64::from(self.float(e, "nextthink")) - self.clock();
                msg.write_byte(q_rint_f64(ahead * f64::from(LERP_FINISH_STEPS)));
            }
        }
    }

    /// `SV_WriteClientdataToMessage` (NET-4), and FitzQuake's bits under 666 and 999
    /// (NET-6.6).
    #[expect(
        clippy::too_many_lines,
        reason = "SV_WriteClientdataToMessage's bits then their bytes, in id's order, read best whole"
    )]
    pub(crate) fn write_clientdata(
        &mut self,
        ent: usize,
        msg: &mut Message,
        inventory: Inventory,
    ) -> Result<(), RunError> {
        // NET-4.1: the damage message.
        let dmg_take = self.float(ent, "dmg_take");
        let dmg_save = self.float(ent, "dmg_save");
        if dmg_take != 0.0 || dmg_save != 0.0 {
            let other = self.edict_of(self.entity_raw(ent, "dmg_inflictor"));
            let centre = self.centre(other);
            msg.write_byte(SVC_DAMAGE);
            msg.write_byte(float_to_int(dmg_save));
            msg.write_byte(float_to_int(dmg_take));
            for c in centre.get() {
                msg.write_coord(c);
            }
            self.set_float(ent, "dmg_take", 0.0);
            self.set_float(ent, "dmg_save", 0.0);
        }
        // NET-4.2.
        self.set_ideal_pitch(ent)?;
        // NET-4.3: a fixangle, once.
        if self.float(ent, "fixangle") != 0.0 {
            msg.write_byte(SVC_SETANGLE);
            let angles = self.angles(ent, "angles");
            for angle in angles {
                msg.write_angle(angle);
            }
            let protocol = msg.protocol();
            if let Some(client) = self.sim.messages.clients.of_edict_mut(ent) {
                client.set_angle = Some(angles.map(|a| protocol.wire_angle(a)));
            }
            self.set_float(ent, "fixangle", 0.0);
        }
        // H2-13.14: Hexen II's bits and its inventory.
        match self.game() {
            Game::Hexen2 => {
                return match ClientId::of_edict(ent) {
                    Some(id) => self.hexen2_clientdata(id, msg, inventory),
                    None => Ok(()),
                };
            }
            Game::Quake | Game::QuakeWorld => {}
        }
        // NET-4.4: the bits.
        let view_ofs = self.vector(ent, "view_ofs").get();
        let idealpitch = self.float(ent, "idealpitch");
        let punchangle = self.angles(ent, "punchangle");
        let velocity = self.vector(ent, "velocity").get();
        let weaponframe = self.float(ent, "weaponframe");
        let armorvalue = self.float(ent, "armorvalue");
        let mut bits = 0;
        let [_, _, viewheight] = view_ofs;
        #[expect(
            clippy::float_cmp_const,
            reason = "spec NET-4.4: SU_VIEWHEIGHT is set when view_ofs.z is not exactly 22"
        )]
        if viewheight != DEFAULT_VIEWHEIGHT {
            bits |= SU_VIEWHEIGHT;
        }
        if idealpitch != 0.0 {
            bits |= SU_IDEALPITCH;
        }
        // NET-4.5: the items.
        let items = float_to_int(self.float(ent, "items"));
        let items = match self.progs_field(ent, "items2") {
            Some(items2) => items | (float_to_int(items2.as_f32()) << ITEMS2_SHIFT),
            None => {
                items | (float_to_int(self.global("serverflags").as_f32()) << SERVERFLAGS_SHIFT)
            }
        };
        bits |= SU_ITEMS;
        if self.flags(ent) & FL_ONGROUND != 0 {
            bits |= SU_ONGROUND;
        }
        if self.float(ent, "waterlevel") >= 2.0 {
            bits |= SU_INWATER;
        }
        for (i, (p, v)) in punchangle.into_iter().zip(velocity).enumerate() {
            if p != 0.0 {
                bits |= SU_PUNCH1 << i;
            }
            if v != 0.0 {
                bits |= SU_VELOCITY1 << i;
            }
        }
        if weaponframe != 0.0 {
            bits |= SU_WEAPONFRAME;
        }
        if armorvalue != 0.0 {
            bits |= SU_ARMOR;
        }
        bits |= SU_WEAPON;
        let model = self.string_text(self.entity_raw(ent, "weaponmodel"));
        let weaponmodel = self.model_index(&model)?;
        let seconds = [
            (SU_ARMOR2, "armorvalue"),
            (SU_AMMO2, "currentammo"),
            (SU_SHELLS2, "ammo_shells"),
            (SU_NAILS2, "ammo_nails"),
            (SU_ROCKETS2, "ammo_rockets"),
            (SU_CELLS2, "ammo_cells"),
        ]
        .map(|(bit, field)| (bit, float_to_int(self.float(ent, field))));
        let alpha = self.sim.messages.alpha(ent);
        // NET-6.6: FitzQuake's high bytes and the weapon's alpha.
        if !msg.protocol().is_netquake() {
            if bits & SU_WEAPON != 0 && weaponmodel & HIGH_BYTE != 0 {
                bits |= SU_WEAPON2;
            }
            for (bit, value) in seconds {
                if value & HIGH_BYTE != 0 {
                    bits |= bit;
                }
            }
            if bits & SU_WEAPONFRAME != 0 && float_to_int(weaponframe) & HIGH_BYTE != 0 {
                bits |= SU_WEAPONFRAME2;
            }
            if bits & SU_WEAPON != 0 && alpha != EntAlpha::DEFAULT {
                bits |= SU_WEAPONALPHA;
            }
            if bits >= THIRD_BYTE {
                bits |= SU_EXTEND1;
            }
            if bits >= FOURTH_BYTE {
                bits |= SU_EXTEND2;
            }
        }
        msg.write_byte(SVC_CLIENTDATA);
        msg.write_short(bits);
        if bits & SU_EXTEND1 != 0 {
            msg.write_byte(bits >> THIRD_SHIFT);
        }
        if bits & SU_EXTEND2 != 0 {
            msg.write_byte(bits >> FOURTH_SHIFT);
        }
        if bits & SU_VIEWHEIGHT != 0 {
            msg.write_byte(float_to_int(viewheight));
        }
        if bits & SU_IDEALPITCH != 0 {
            msg.write_byte(float_to_int(idealpitch));
        }
        for (i, (p, v)) in punchangle.into_iter().zip(velocity).enumerate() {
            if bits & (SU_PUNCH1 << i) != 0 {
                msg.write_byte(float_to_int(p));
            }
            if bits & (SU_VELOCITY1 << i) != 0 {
                msg.write_byte(float_to_int(v / VELOCITY_SCALE));
            }
        }
        msg.write_long(items);
        if bits & SU_WEAPONFRAME != 0 {
            msg.write_byte(float_to_int(weaponframe));
        }
        if bits & SU_ARMOR != 0 {
            msg.write_byte(float_to_int(armorvalue));
        }
        if bits & SU_WEAPON != 0 {
            msg.write_byte(weaponmodel);
        }
        msg.write_short(float_to_int(self.float(ent, "health")));
        for field in [
            "currentammo",
            "ammo_shells",
            "ammo_nails",
            "ammo_rockets",
            "ammo_cells",
        ] {
            msg.write_byte(float_to_int(self.float(ent, field)));
        }
        let weapon = float_to_int(self.float(ent, "weapon"));
        if self.sim.messages.game == GameKind::Standard {
            msg.write_byte(weapon);
        } else if let Some(bit) = (0..ITEM_BITS).find(|&i| weapon & (1 << i) != 0) {
            msg.write_byte(bit);
        }
        if bits & SU_WEAPON2 != 0 {
            msg.write_byte(weaponmodel >> HIGH_SHIFT);
        }
        for (bit, value) in seconds {
            if bits & bit != 0 {
                msg.write_byte(value >> HIGH_SHIFT);
            }
        }
        if bits & SU_WEAPONFRAME2 != 0 {
            msg.write_byte(float_to_int(weaponframe) >> HIGH_SHIFT);
        }
        if bits & SU_WEAPONALPHA != 0 {
            msg.write_byte(i32::from(alpha.byte()));
        }
        Ok(())
    }

    /// `SV_SetIdealPitch` (NET-4.2); Hexen II's leaves a flying player alone, and traces
    /// with the player's `hull` 0, put back after (H2-13.14).
    fn set_ideal_pitch(&mut self, ent: usize) -> Result<(), RunError> {
        if self.flags(ent) & FL_ONGROUND == 0 {
            return Ok(());
        }
        match self.game() {
            Game::Quake | Game::QuakeWorld => {
                return self.ideal_pitch_probes(ent);
            }
            Game::Hexen2 => {}
        }
        if self.movetype(ent) == MoveType::Fly {
            return Ok(());
        }
        self.hull_cleared(ent, |call| call.ideal_pitch_probes(ent))
    }

    /// `SV_SetIdealPitch`'s probes ahead of edict `ent`, and its ideal pitch from them
    /// (NET-4.2).
    fn ideal_pitch_probes(&mut self, ent: usize) -> Result<(), RunError> {
        let [ox, oy, oz] = self.vector(ent, "origin").get();
        let [_, _, view_z] = self.vector(ent, "view_ofs").get();
        let [_, yaw, _] = self.angles(ent, "angles");
        let angleval = double_to_float(
            f64::from(yaw) * core::f64::consts::PI * 2.0 / f64::from(FULL_TURN_DEGREES),
        );
        let sinval = double_to_float(f64::from(angleval).sin());
        let cosval = double_to_float(f64::from(angleval).cos());
        let mut z = [0.0_f32; NET_MAX_FORWARD];
        for (i, zi) in z.iter_mut().enumerate() {
            // `cosval*(i+3)*12`: the float times the int, then times 12, left to right.
            let steps = int_to_float(i32::try_from(i).unwrap_or(0).saturating_add(PROBE_FIRST));
            let top_z = oz + view_z;
            let top = Vec3::new(
                ox + cosval * steps * PROBE_SPACING,
                oy + sinval * steps * PROBE_SPACING,
                top_z,
            );
            let bottom_z = top_z - PROBE_DEPTH;
            let bottom = Vec3::new(
                ox + cosval * steps * PROBE_SPACING,
                oy + sinval * steps * PROBE_SPACING,
                bottom_z,
            );
            let trace = self.trace((top, POINT, POINT, bottom), MoveKind::NoMonsters, ent)?;
            if trace.allsolid {
                return Ok(());
            }
            #[expect(
                clippy::float_cmp,
                reason = "spec NET-4.2: a trace whose fraction is exactly 1 is a dropoff"
            )]
            if trace.fraction == 1.0 {
                return Ok(());
            }
            *zi = top_z + trace.fraction * (bottom_z - top_z);
        }
        let mut dir = 0_i32;
        let mut steps = 0_i32;
        for pair in z.windows(2) {
            let (Some(&previous), Some(&next)) = (pair.first(), pair.get(1)) else {
                break;
            };
            let step = float_to_int(next - previous);
            if step == 0 {
                continue;
            }
            if dir != 0 && step != dir {
                return Ok(());
            }
            steps = steps.saturating_add(1);
            dir = step;
        }
        if dir == 0 {
            self.set_float(ent, "idealpitch", 0.0);
            return Ok(());
        }
        if steps < 2 {
            return Ok(());
        }
        let scale = self.setting(Setting::IdealPitchScale);
        self.set_float(ent, "idealpitch", -int_to_float(dir) * scale);
        Ok(())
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BufferSizes {
    datagram: usize,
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
                msglen: NET_MAX_MSGLEN,
                signon: NET_SIGNON_SIZE,
            },
            ProtocolVersion::Hexen2 => Self {
                datagram: hexen2::H2_NET_MAXMESSAGE,
                msglen: hexen2::H2_MAX_MSGLEN,
                signon: hexen2::H2_NET_MAXMESSAGE,
            },
            ProtocolVersion::FitzQuake | ProtocolVersion::Rmq => Self {
                datagram: FITZ_MAX_DATAGRAM,
                msglen: FITZ_MAX_MSGLEN,
                signon: FITZ_SIGNON_SIZE,
            },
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

pub(crate) mod hexen2;
pub(crate) use hexen2::Inventory;
mod pvs;
mod quakeworld;
pub(crate) use self::quakeworld::{EntityState, PRINT_HIGH, PrecacheList, Redirect, RedirectTo};

#[cfg(test)]
mod tests;
