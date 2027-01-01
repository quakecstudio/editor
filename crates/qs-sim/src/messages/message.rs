// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/common.c, MSG_WriteChar, MSG_WriteByte, MSG_WriteShort, MSG_WriteLong, MSG_WriteFloat, MSG_WriteString, MSG_WriteCoord, MSG_WriteAngle, SZ_GetSpace

//! A message as it is written: id's `sizebuf_t` and its `MSG_Write*` functions (NET-1).

use crate::protocol::{Protocol, WireAngle, WireCoord};

/// What a [`Message`] does with a write that does not fit: `allowoverflow` (BUILTIN-13.3,
/// BUILTIN-13.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overflow {
    /// The buffer is emptied and marked overflowed.
    Allowed,
    /// The write is dropped, the fatal error `qc-builtins` reports first.
    #[default]
    Fatal,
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
    /// write does not fit (BUILTIN-13.4), one that may not drops the write, which `qc-builtins`
    /// reports as the fatal error first (BUILTIN-13.3).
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

    /// Whether `length` more bytes can be written: they fit, or the buffer may overflow.
    pub(super) fn takes(&self, length: usize) -> bool {
        match self.overflow {
            Overflow::Allowed => true,
            Overflow::Fatal => self.len().saturating_add(length) <= self.max,
        }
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
    pub(super) fn write_sized(&mut self, (bits, flag): (i32, i32), value: i32) {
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
