// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/common.c, MSG_BeginReading, MSG_ReadChar, MSG_ReadByte, MSG_ReadShort, MSG_ReadLong, MSG_ReadFloat, MSG_ReadString, MSG_ReadCoord, MSG_ReadAngle
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/common.c, MSG_ReadCoord16, MSG_ReadCoord24, MSG_ReadCoord, MSG_ReadAngle, MSG_ReadAngle16

//! Reading a server message's bytes as id's `MSG_Read*` read them (CLIENT-1.4): a coordinate
//! is a short over 8, an angle a byte over 256 of a turn, and reading past the end is the
//! error `Bad server message`; under FitzQuake's 666 and RMQ's 999 they are read as the
//! protocol's flags say (CLIENT-9.1).

use crate::view::FULL_TURN;
use qc_vm::convert::double_to_float;
use qs_sim::protocol::{Protocol, ProtocolFlags};
use qs_units::Vec3;

/// The bytes of a long and a float.
const LONG_BYTES: usize = 4;
/// `MSG_ReadString`'s `static char string[2048];`, less its NUL (CLIENT-1.9).
const READ_STRING_LIMIT: usize = 2047;
/// A coordinate's steps per unit, `MSG_ReadShort() * (1.0/8)`.
const COORD_STEPS: f64 = 8.0;
/// An angle byte's steps per turn, `MSG_ReadChar() * (360.0/256)`.
const ANGLE_STEPS: f64 = 256.0;
/// A short angle's steps, `MSG_ReadShort () * (360.0 / 65536)` (CLIENT-9.1).
const SHORT_ANGLE_STEPS: f64 = 65536.0;
/// `PRFL_INT32COORD`'s sixteenths, `MSG_ReadLong () * (1.0 / 16.0)` (CLIENT-9.1).
const COORD32_STEPS: f64 = 16.0;
/// `MSG_ReadCoord24`'s fraction byte, `MSG_ReadByte() * (1.0/255)` (CLIENT-9.1).
const COORD24_FRACTION: f64 = 255.0;

/// What ends a string `MSG_ReadString` reads (CLIENT-1.9, H2-18.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StringEnd {
    /// id's, which reads with `MSG_ReadChar`: a NUL, or a byte 255, read as -1.
    NulOrFf,
    /// Hexen II's, which reads with `MSG_ReadByte`: a NUL only, a byte 255 kept.
    Nul,
}

/// A message being read, `net_message` with `msg_readcount` (CLIENT-1.4).
#[derive(Clone, Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    /// `msg_badread`: a read ran past the end.
    bad: bool,
    /// `cl.protocol` and `cl.protocolflags`, which say how coordinates and angles are read
    /// (CLIENT-9.1).
    protocol: Protocol,
    /// What ends its strings.
    string_end: StringEnd,
}

impl<'a> Reader<'a> {
    /// `MSG_BeginReading`.
    #[must_use]
    pub const fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            at: 0,
            bad: false,
            protocol: Protocol::NETQUAKE,
            string_end: StringEnd::NulOrFf,
        }
    }

    /// The reader ending its strings as `end` says (H2-18.1).
    #[must_use]
    pub const fn with_string_end(mut self, end: StringEnd) -> Self {
        self.string_end = end;
        self
    }

    /// The reader reading coordinates and angles in `protocol` (CLIENT-9.1).
    #[must_use]
    pub const fn with_protocol(mut self, protocol: Protocol) -> Self {
        self.protocol = protocol;
        self
    }

    /// Reads the rest of the message in `protocol`, as the serverinfo sets it (CLIENT-9.1).
    pub const fn set_protocol(&mut self, protocol: Protocol) {
        self.protocol = protocol;
    }

    /// The protocol it reads in.
    #[must_use]
    pub const fn protocol(&self) -> Protocol {
        self.protocol
    }

    /// Whether a read ran past the end (`msg_badread`).
    #[must_use]
    pub const fn bad(&self) -> bool {
        self.bad
    }

    /// Whether every byte has been read.
    #[must_use]
    pub const fn done(&self) -> bool {
        self.at >= self.bytes.len()
    }

    /// The bytes read since `rest` were left ([`Reader::rest`]).
    pub(crate) fn read_since(&self, rest: &'a [u8]) -> &'a [u8] {
        let read = rest.len().saturating_sub(self.rest().len());
        rest.get(..read).unwrap_or_default()
    }

    /// The bytes not read yet.
    pub(crate) fn rest(&self) -> &'a [u8] {
        self.bytes.get(self.at..).unwrap_or_default()
    }

    /// The next `count` bytes, or `None` once past the end, which marks the read bad.
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(count)?;
        match self.bytes.get(self.at..end) {
            Some(slice) => {
                self.at = end;
                Some(slice)
            }
            None => {
                self.bad = true;
                None
            }
        }
    }

    /// `count` bytes as they are, `net_message.data + msg_readcount` with `msg_readcount +=
    /// count` (QW-24.4): those the message has, the read marked bad when it has fewer.
    pub fn bytes(&mut self, count: usize) -> &'a [u8] {
        if let Some(slice) = self.take(count) {
            return slice;
        }
        let rest = self.bytes.get(self.at..).unwrap_or_default();
        self.at = self.bytes.len();
        rest
    }

    /// The next `count` bytes as a message of their own.
    pub(crate) fn part(&mut self, count: usize) -> Self {
        Self {
            bytes: self.bytes(count),
            at: 0,
            ..self.clone()
        }
    }

    /// `MSG_ReadChar`: a signed byte, -1 past the end.
    pub fn char(&mut self) -> i32 {
        self.take(1)
            .and_then(|b| b.first())
            .map_or(-1, |&b| i32::from(i8::from_le_bytes([b])))
    }

    /// `MSG_ReadByte`: an unsigned byte, -1 past the end.
    pub fn byte(&mut self) -> i32 {
        self.take(1)
            .and_then(|b| b.first())
            .map_or(-1, |&b| i32::from(b))
    }

    /// `MSG_ReadByte` kept as a byte, 255 past the end.
    pub fn byte_u8(&mut self) -> u8 {
        u8::try_from(self.byte()).unwrap_or(u8::MAX)
    }

    /// `MSG_ReadShort`: a signed little-endian short, -1 past the end.
    pub fn short(&mut self) -> i32 {
        match self.take(2) {
            Some(&[a, b]) => i32::from(i16::from_le_bytes([a, b])),
            _ => -1,
        }
    }

    /// `MSG_ReadLong`: a signed little-endian long, -1 past the end.
    pub fn long(&mut self) -> i32 {
        match self.take(LONG_BYTES) {
            Some(&[a, b, c, d]) => i32::from_le_bytes([a, b, c, d]),
            _ => -1,
        }
    }

    /// `MSG_ReadFloat`: four little-endian bytes as a float, -1 past the end.
    pub fn float(&mut self) -> f32 {
        match self.take(LONG_BYTES) {
            Some(&[a, b, c, d]) => f32::from_le_bytes([a, b, c, d]),
            _ => -1.0,
        }
    }

    /// `MSG_ReadString` (CLIENT-1.9): the bytes up to a NUL, a byte 255, which `MSG_ReadChar`
    /// reads as -1, or the end, at most 2047; the NUL or the 255 is read too, a byte after the
    /// 2047th is not, and the end is not an error. Hexen II's reads a byte 255 as text
    /// (H2-18.1).
    pub fn string(&mut self) -> Vec<u8> {
        let rest = self.bytes.get(self.at..).unwrap_or_default();
        let mut text = Vec::new();
        let mut read = 0_usize;
        for &byte in rest {
            read = read.saturating_add(1);
            if byte == 0 || (byte == u8::MAX && self.string_end == StringEnd::NulOrFf) {
                break;
            }
            text.push(byte);
            // `while (l < sizeof(string)-1);`
            if text.len() == READ_STRING_LIMIT {
                break;
            }
        }
        self.at = self.at.saturating_add(read);
        text
    }

    /// A vector's three coordinates, each read by [`coord`](Self::coord) in index order, as
    /// id's `for (i = 0; i < 3; i++) pos[i] = MSG_ReadCoord ();` (CLIENT-9.1).
    pub fn coords(&mut self) -> Vec3 {
        let x = self.coord();
        let y = self.coord();
        let z = self.coord();
        Vec3::new(x, y, z)
    }

    /// `MSG_ReadCoord (flags)`: a float with `PRFL_FLOATCOORD`, a long over 16 with
    /// `PRFL_INT32COORD`, a short and a byte over 255 with `PRFL_24BITCOORD`, else a short over
    /// 8, id's (CLIENT-9.1).
    pub fn coord(&mut self) -> f32 {
        let flags = self.protocol.flags();
        if flags.has(ProtocolFlags::FLOAT_COORD) {
            self.float()
        } else if flags.has(ProtocolFlags::INT32_COORD) {
            double_to_float(f64::from(self.long()) * (1.0 / COORD32_STEPS))
        } else if flags.has(ProtocolFlags::COORD_24) {
            let whole = f64::from(self.short());
            double_to_float(whole + f64::from(self.byte()) * (1.0 / COORD24_FRACTION))
        } else {
            double_to_float(f64::from(self.short()) * (1.0 / COORD_STEPS))
        }
    }

    /// `MSG_ReadAngle (flags)`: a float with `PRFL_FLOATANGLE`, a short times 360 over 65536
    /// with `PRFL_SHORTANGLE`, else a char times 360 over 256, id's (CLIENT-9.1).
    pub fn angle(&mut self) -> f32 {
        let flags = self.protocol.flags();
        if flags.has(ProtocolFlags::FLOAT_ANGLE) {
            self.float()
        } else if flags.has(ProtocolFlags::SHORT_ANGLE) {
            self.short_angle()
        } else {
            double_to_float(f64::from(self.char()) * (f64::from(FULL_TURN) / ANGLE_STEPS))
        }
    }

    /// `MSG_ReadAngle16 (flags)`: a float with `PRFL_FLOATANGLE`, else a short times 360 over
    /// 65536 (CLIENT-9.1).
    pub fn angle16(&mut self) -> f32 {
        if self.protocol.flags().has(ProtocolFlags::FLOAT_ANGLE) {
            self.float()
        } else {
            self.short_angle()
        }
    }

    /// The names of a precache list of `CL_ParseServerInfo` up to the empty one (CLIENT-1.1,
    /// H2-18.2): `None` when the list reaches `max` with its first entry counted as 1, "Server
    /// sent too many ... precaches".
    pub fn precache_names(&mut self, max: usize) -> Option<Vec<String>> {
        let mut names = Vec::new();
        loop {
            let name = self.string();
            if name.is_empty() {
                return Some(names);
            }
            if names.len().saturating_add(1) >= max {
                return None;
            }
            names.push(String::from_utf8_lossy(&name).into_owned());
        }
    }

    fn short_angle(&mut self) -> f32 {
        double_to_float(f64::from(self.short()) * (f64::from(FULL_TURN) / SHORT_ANGLE_STEPS))
    }
}

/// `protocol.h`'s "`#define U_SIGNAL (1<<7)`": a message byte with it set is an entity update,
/// its other bits the update's first bits (`CL_ParseUpdate (cmd&127)`, `cl_parse.c`).
pub(crate) const U_SIGNAL: i32 = 1 << 7;
/// The bits of an update's first byte below [`U_SIGNAL`].
pub(crate) const U_SIGNAL_BITS: i32 = U_SIGNAL - 1;

/// How far a sound's entity is shifted above its channel, `S_StopSound(i>>3, i&7)`.
pub(crate) const SOUND_CHANNEL_SHIFT: i32 = 3;
/// A sound's channel bits, below its entity.
pub(crate) const SOUND_CHANNEL_MASK: i32 = (1 << SOUND_CHANNEL_SHIFT) - 1;

/// A particle effect's direction step, `MSG_ReadChar ()*(1.0/16)` (`R_ParseParticleEffect`).
pub(crate) const PARTICLE_DIRECTION_STEP: f64 = 1.0 / 16.0;
/// The count byte that means an explosion, `if (msgcount == 255) count = 1024;`.
pub(crate) const PARTICLE_EXPLOSION_MARKER: i32 = 255;

/// The bits of a byte, by which an update's second bits byte is shifted (`i<<8`).
pub(crate) const BYTE_BITS: i32 = 8;
/// A short read as unsigned, `(unsigned short) MSG_ReadShort ()` (CLIENT-9.6, CLIENT-9.7).
pub(crate) const SHORT_BITS: i32 = 0xffff;

/// The low byte a FitzQuake high byte joins (CLIENT-9.3).
pub(crate) const LOW_BYTE: i32 = 0xff;
/// `MSG_ReadChar ()*16`: a velocity byte's step.
pub(crate) const VELOCITY_STEP: i32 = 16;

/// `MSG_ReadByte () / 64.0`: a sound's attenuation step.
pub(crate) const SOUND_ATTENUATION_STEP: f64 = 64.0;
/// `volume/255.0`: a sound's volume byte at full.
pub(crate) const SOUND_VOLUME_FULL: f64 = 255.0;
pub(crate) const SVC_NOP: i32 = 1;
pub(crate) const SVC_DISCONNECT: i32 = 2;
pub(crate) const SVC_UPDATESTAT: i32 = 3;
pub(crate) const SVC_VERSION: i32 = 4;
pub(crate) const SVC_SETVIEW: i32 = 5;
pub(crate) const SVC_SOUND: i32 = 6;
pub(crate) const SVC_TIME: i32 = 7;
pub(crate) const SVC_PRINT: i32 = 8;
pub(crate) const SVC_STUFFTEXT: i32 = 9;
pub(crate) const SVC_SETANGLE: i32 = 10;
pub(crate) const SVC_SERVERINFO: i32 = 11;
pub(crate) const SVC_LIGHTSTYLE: i32 = 12;
pub(crate) const SVC_UPDATENAME: i32 = 13;
pub(crate) const SVC_UPDATEFRAGS: i32 = 14;
pub(crate) const SVC_CLIENTDATA: i32 = 15;
pub(crate) const SVC_STOPSOUND: i32 = 16;
pub(crate) const SVC_UPDATECOLORS: i32 = 17;
pub(crate) const SVC_PARTICLE: i32 = 18;
pub(crate) const SVC_DAMAGE: i32 = 19;
pub(crate) const SVC_SPAWNSTATIC: i32 = 20;
pub(crate) const SVC_SPAWNBASELINE: i32 = 22;
pub(crate) const SVC_TEMP_ENTITY: i32 = 23;
pub(crate) const SVC_SETPAUSE: i32 = 24;
pub(crate) const SVC_SIGNONNUM: i32 = 25;
pub(crate) const SVC_CENTERPRINT: i32 = 26;
pub(crate) const SVC_KILLEDMONSTER: i32 = 27;
pub(crate) const SVC_FOUNDSECRET: i32 = 28;
pub(crate) const SVC_SPAWNSTATICSOUND: i32 = 29;
pub(crate) const SVC_INTERMISSION: i32 = 30;
pub(crate) const SVC_FINALE: i32 = 31;
pub(crate) const SVC_CDTRACK: i32 = 32;
pub(crate) const SVC_SELLSCREEN: i32 = 33;
pub(crate) const SVC_CUTSCENE: i32 = 34;
/// `svc_achievement`, the rerelease's (RRE-2.3).
pub(crate) const SVC_ACHIEVEMENT: i32 = 52;

/// `svc_localsound`, the rerelease's (RRE-2.2).
pub(crate) const SVC_LOCALSOUND: i32 = 56;
/// `SND_LARGESOUND`: the sound index is a short (RRE-2.1).
pub(crate) const SND_LARGESOUND: i32 = 1 << 4;
pub(crate) const U_MOREBITS: i32 = 1 << 0;
pub(crate) const U_ORIGIN1: i32 = 1 << 1;
pub(crate) const U_ORIGIN2: i32 = 1 << 2;
pub(crate) const U_ORIGIN3: i32 = 1 << 3;
pub(crate) const U_ANGLE2: i32 = 1 << 4;
pub(crate) const U_STEP: i32 = 1 << 5;
pub(crate) const U_FRAME: i32 = 1 << 6;
pub(crate) const U_ANGLE1: i32 = 1 << 8;
pub(crate) const U_ANGLE3: i32 = 1 << 9;
pub(crate) const U_MODEL: i32 = 1 << 10;
pub(crate) const U_COLORMAP: i32 = 1 << 11;
pub(crate) const U_SKIN: i32 = 1 << 12;
pub(crate) const U_EFFECTS: i32 = 1 << 13;
pub(crate) const U_LONGENTITY: i32 = 1 << 14;
pub(crate) const SU_VIEWHEIGHT: i32 = 1 << 0;
pub(crate) const SU_IDEALPITCH: i32 = 1 << 1;
pub(crate) const SU_PUNCH1: i32 = 1 << 2;
pub(crate) const SU_VELOCITY1: i32 = 1 << 5;
pub(crate) const SU_ONGROUND: i32 = 1 << 10;
pub(crate) const SU_INWATER: i32 = 1 << 11;
pub(crate) const SU_WEAPONFRAME: i32 = 1 << 12;
pub(crate) const SU_ARMOR: i32 = 1 << 13;
pub(crate) const SU_WEAPON: i32 = 1 << 14;
pub(crate) const SND_VOLUME: i32 = 1;
pub(crate) const SND_ATTENUATION: i32 = 2;
pub(crate) const SND_PACKET_VOLUME: i32 = 255;
pub(crate) const SND_PACKET_ATTENUATION: f32 = 1.0;
