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

use qc_vm::convert::double_to_float;
use qs_units::Vec3;

use crate::protocol::{Protocol, ProtocolFlags};

/// The degrees of a whole turn.
const FULL_TURN: f32 = 360.0;

/// The bytes of a long and a float.
const LONG_BYTES: usize = 4;
/// `MSG_ReadString`'s `static char string[2048];`, less its NUL (CLIENT-1.9).
const READ_STRING_LIMIT: usize = 2047;
/// FTEQW's `static char string[65536];`, less its NUL (CSM-9.3).
const LONG_STRING_LIMIT: usize = 65535;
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
    /// FTEQW's: a NUL only, and the text may be as long as 65535 bytes. One that the message ends
    /// in the middle of marks the read bad.
    NulFarAway,
}

impl StringEnd {
    /// The most bytes of a text that it lets through.
    const fn limit(self) -> usize {
        match self {
            Self::NulOrFf | Self::Nul => READ_STRING_LIMIT,
            Self::NulFarAway => LONG_STRING_LIMIT,
        }
    }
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

    /// The reader going on from byte `at`.
    #[must_use]
    pub(crate) const fn from(mut self, at: usize) -> Self {
        self.at = at;
        self
    }

    /// `MSG_GetReadCount`: how many bytes have been read.
    pub(crate) const fn at(&self) -> usize {
        self.at
    }

    /// The whole message.
    pub(crate) const fn message(&self) -> &'a [u8] {
        self.bytes
    }

    /// Marks that a read ran past the end.
    pub(crate) const fn go_bad(&mut self) {
        self.bad = true;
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

    /// The next `count` bytes, or `None` once past the end, which marks the read bad.
    pub(crate) fn take(&mut self, count: usize) -> Option<&'a [u8]> {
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

    /// `MSG_ReadShort`, taken as a number from 0 up.
    #[must_use]
    pub fn unsigned_short(&mut self) -> u16 {
        let [low, high, ..] = self.short().to_le_bytes();
        u16::from_le_bytes([low, high])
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
            if text.len() == self.string_end.limit() {
                break;
            }
        }
        self.at = self.at.saturating_add(read);
        match self.string_end {
            StringEnd::NulOrFf | StringEnd::Nul => {}
            StringEnd::NulFarAway => self.bad |= read == text.len(),
        }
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
