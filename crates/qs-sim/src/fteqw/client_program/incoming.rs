// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, PF_ReadByte, PF_ReadChar, PF_ReadShort, PF_ReadEntityNum, PF_ReadLong, PF_ReadCoord, PF_ReadFloat, PF_ReadDouble, PF_ReadInt, PF_ReadInt64, PF_ReadUInt64, PF_ReadString, PF_ReadAngle, PF_ReadPicture, PF_cs_sendevent
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, MSG_ReadUInt64, MSG_ReadInt64, MSG_ReadDouble, MSG_ReadBigEntity, MSG_ReadSkip

//! The messages between the server's program and the client's: what the client's reads, and the
//! events that it sends (CSM-9).

use qc_builtins::fte::FteError;
use qc_builtins::fte::Function;
use qc_types::Slot;
use qc_vm::RunError;
use qc_vm::convert::{float_to_int, int_to_float};

use super::frame::Connection;
use crate::builtins::PARM7;
use crate::fteqw::map::MapCall;
use crate::messages::{Message, NET_MAX_MSGLEN, Overflow};
use crate::protocol::Protocol;
use crate::reading::{Reader, StringEnd};

/// `clcfte_qcrequest`.
const QC_REQUEST: i32 = 81;
/// What the number of a player on the same screen, from the second on, is added to.
const SEAT_MARK: i32 = 200;
/// The bits of a byte.
const BYTE: u32 = 8;
/// What an entity's first two bytes have when a third follows, and the bits that they have.
const LARGE_ENTITY: u32 = 0x8000;
const ENTITY_BITS: u32 = 0x7fff;
/// The bytes of a double.
const DOUBLE_BYTES: usize = 8;

/// `net_message`: a message from the server that the program may read.
#[derive(Clone, Debug, Default)]
pub(in crate::fteqw) struct Incoming {
    bytes: Vec<u8>,
    protocol: Protocol,
    pub(super) at: usize,
    /// `msg_badread`.
    pub(super) state: Reading,
    /// `csqc_mayread`.
    pub(super) allowed: Allowed,
}

/// Whether the message had all that was read of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::fteqw) enum Reading {
    #[default]
    Good,
    PastTheEnd,
}

/// Whether the program may read the message now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::fteqw) enum Allowed {
    #[default]
    No,
    Yes,
}

impl Incoming {
    /// The message that `reader` reads, from where it is.
    pub(super) fn of(reader: &Reader<'_>) -> Self {
        Self {
            bytes: reader.message().to_vec(),
            protocol: reader.protocol(),
            at: reader.at(),
            ..Self::default()
        }
    }

    /// Has `reader` go on from where the program stopped.
    pub(super) fn give_back(self, reader: &mut Reader<'_>) {
        *reader = reader.clone().from(self.at);
        match self.state {
            Reading::Good => {}
            Reading::PastTheEnd => reader.go_bad(),
        }
    }

    pub(super) fn read<T>(&mut self, read: impl FnOnce(&mut Reader<'_>) -> T) -> T {
        let mut reader = Reader::new(&self.bytes)
            .with_protocol(self.protocol)
            .with_string_end(StringEnd::NulFarAway)
            .from(self.at);
        let value = read(&mut reader);
        self.at = reader.at();
        if reader.bad() {
            self.state = Reading::PastTheEnd;
        }
        value
    }

    /// `MSG_ReadSkip`: goes to byte `at`, or as near it as the message reaches.
    pub(super) fn go_to(&mut self, at: usize) {
        if at > self.bytes.len() {
            self.state = Reading::PastTheEnd;
        }
        self.at = at.min(self.bytes.len());
    }

    /// The byte that would be read next.
    pub(super) fn next(&self) -> u8 {
        self.bytes.get(self.at).copied().unwrap_or(0)
    }
}

impl Reader<'_> {
    /// `MSG_ReadBigEntity`.
    pub fn entity(&mut self) -> u32 {
        let first = self.short().cast_unsigned();
        if first & LARGE_ENTITY == 0 {
            return first;
        }
        ((first & ENTITY_BITS) << BYTE) | self.byte().cast_unsigned()
    }

    /// `MSG_ReadUInt64`: the bits that the first byte starts with say how many more follow.
    pub(in crate::fteqw) fn uint64(&mut self) -> u64 {
        let first = self.byte_u8();
        let more = first.leading_ones();
        let top = u8::MAX.checked_shr(more).unwrap_or(0) & first;
        (0..more).fold(u64::from(top), |value, _| {
            // A byte past the end is -1, all of whose bits C keeps.
            value.wrapping_shl(BYTE) | i64::from(self.byte()).cast_unsigned()
        })
    }

    /// `MSG_ReadULEB128`: seven bits to a byte, the lowest first.
    pub(in crate::fteqw) fn uleb128(&mut self) -> usize {
        const LOW_BITS: u8 = 0x7f;
        const STEP: u32 = 7;
        let mut value = 0;
        let mut at = 0;
        loop {
            let byte = self.byte_u8();
            value |= usize::from(byte & LOW_BITS).checked_shl(at).unwrap_or(0);
            at = at.saturating_add(STEP);
            if byte & !LOW_BITS == 0 || self.bad() {
                return value;
            }
        }
    }

    /// `MSG_ReadInt64`.
    fn int64(&mut self) -> i64 {
        let value = self.uint64();
        let size = (value >> 1).cast_signed();
        if value & 1 == 0 { size } else { !size }
    }

    /// `MSG_ReadDouble`, which leaves the number to be read again (CSM-9.4).
    fn double(&mut self) -> f64 {
        let read = self.clone().take(DOUBLE_BYTES);
        let bytes = read.and_then(|bytes| <[u8; DOUBLE_BYTES]>::try_from(bytes).ok());
        if bytes.is_none() {
            let _past_the_end = self.take(DOUBLE_BYTES);
        }
        bytes.map_or(-1.0, f64::from_le_bytes)
    }
}

/// A value read from a message, as the program gets it.
enum Read {
    Float(f32),
    Whole(i32),
    Wide([u8; DOUBLE_BYTES]),
    Text(Vec<u8>),
}

/// The type of an event's parameter, as the message names it: an `etype_t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub(crate) enum EventPart {
    Text = 1,
    Float,
    Vector,
    Entity,
    Bytes = 7,
    Int,
    Uint,
    Int64,
    Uint64,
    Double,
}

impl EventPart {
    /// The part that `sendevent` calls `letter`. Only one after the first may be bytes, whose
    /// count is the parameter before.
    const fn named(letter: u8, place: u16) -> Option<Self> {
        Some(match letter {
            b's' => Self::Text,
            b'p' if place > 0 => Self::Bytes,
            b'f' => Self::Float,
            b'F' => Self::Double,
            b'i' => Self::Int,
            b'u' => Self::Uint,
            b'I' => Self::Int64,
            b'U' => Self::Uint64,
            b'v' => Self::Vector,
            b'e' => Self::Entity,
            _ => return None,
        })
    }
}

impl MapCall<'_, '_, '_> {
    /// Answers `function` about the server's messages; `None` when it is another's.
    pub(in crate::fteqw) fn message(&mut self, function: Function) -> Option<Result<(), RunError>> {
        Some(match function {
            Function::ReadByte => {
                self.read_part("PF_ReadByte", |m| Read::Float(int_to_float(m.byte())))
            }
            Function::ReadChar => {
                self.read_part("PF_ReadChar", |m| Read::Float(int_to_float(m.char())))
            }
            Function::ReadShort => {
                self.read_part("PF_ReadShort", |m| Read::Float(int_to_float(m.short())))
            }
            Function::ReadLong => {
                self.read_part("PF_ReadLong", |m| Read::Float(int_to_float(m.long())))
            }
            Function::ReadEntityNum => self.read_part("PF_ReadEntityNum", |m| {
                Read::Float(int_to_float(m.entity().cast_signed()))
            }),
            Function::ReadCoord => self.read_part("PF_ReadCoord", |m| Read::Float(m.coord())),
            Function::ReadAngle => self.read_part("PF_ReadAngle", |m| Read::Float(m.angle())),
            Function::ReadFloat => self.read_part("PF_ReadFloat", |m| Read::Float(m.float())),
            Function::ReadDouble => {
                self.read_part("PF_ReadDouble", |m| Read::Wide(m.double().to_le_bytes()))
            }
            Function::ReadInt => self.read_part("PF_ReadInt", |m| Read::Whole(m.long())),
            Function::ReadInt64 => {
                self.read_part("PF_ReadInt64", |m| Read::Wide(m.int64().to_le_bytes()))
            }
            Function::ReadUInt64 => {
                self.read_part("PF_ReadUInt64", |m| Read::Wide(m.uint64().to_le_bytes()))
            }
            Function::ReadString => self.read_part("PF_ReadString", |m| Read::Text(m.string())),
            Function::ReadPicture => self.read_part("PF_ReadPicture", |m| {
                let name = m.string();
                // The picture itself, for a client that has none of the name.
                let size = usize::from(
                    m.short()
                        .to_le_bytes()
                        .first_chunk()
                        .map_or(0, |b| u16::from_le_bytes(*b)),
                );
                let _picture = m.bytes(size);
                Read::Text(name)
            }),
            Function::CsSendevent => self.sendevent(),
            _ => return None,
        })
    }

    fn read_part(
        &mut self,
        name: &'static str,
        read: impl FnOnce(&mut Reader<'_>) -> Read,
    ) -> Result<(), RunError> {
        let mut world = self.world();
        let incoming = &mut world.side().incoming;
        match incoming.allowed {
            Allowed::Yes => {}
            Allowed::No => {
                let message = format!("{name} is not valid at this time");
                return self.refuse_with(FteError::Program(message));
            }
        }
        match incoming.read(read) {
            Read::Float(value) => self.give(value),
            Read::Whole(value) => self.give_int(value),
            Read::Text(text) => self.give_text(text),
            Read::Wide([a, b, c, d, e, f, g, h]) => {
                let low = Slot::from_bits(u32::from_le_bytes([a, b, c, d]));
                let high = Slot::from_bits(u32::from_le_bytes([e, f, g, h]));
                self.read(|call| call.call().return_slots([low, high, Slot::ZERO]))
            }
        }
    }

    /// `sendevent`: calls a function of the server's program (CSM-9.6).
    fn sendevent(&mut self) -> Result<(), RunError> {
        let event = self.text(0)?;
        let kinds = self.text(1)?;
        let mut world = self.world();
        match world.side().frame.connection {
            Connection::None => return Ok(()),
            Connection::Connecting | Connection::Active => {}
        }
        let mut message = Message::new(NET_MAX_MSGLEN, Overflow::Fatal);
        message.write_byte(QC_REQUEST);
        for (n, letter) in (2..=PARM7).zip(kinds) {
            let Some(part) = EventPart::named(letter, n.saturating_sub(2)) else {
                break;
            };
            if !self.write_event_part(&mut message, part, n)? {
                break;
            }
        }
        let mut world = self.world();
        let side = world.side();
        if let Some(seat) = side.seat.filter(|seat| *seat > 0) {
            let seat = i32::try_from(seat).unwrap_or(0);
            message.write_byte(SEAT_MARK.saturating_add(seat));
        }
        message.write_byte(0);
        message.write_string(&event);
        side.asked.to_server.extend(message.take());
        Ok(())
    }

    /// Writes parameter `n` as `part`; whether there was one to write.
    fn write_event_part(
        &mut self,
        message: &mut Message,
        part: EventPart,
        n: u16,
    ) -> Result<bool, RunError> {
        let mut bytes = Vec::new();
        match part {
            EventPart::Bytes => {
                let size = self.whole(n.saturating_sub(1))?;
                let pointer = self.whole(n)?;
                match self.call().read_pointer(pointer, size) {
                    Some(read) => bytes = read,
                    None => return Ok(false),
                }
            }
            EventPart::Text
            | EventPart::Float
            | EventPart::Vector
            | EventPart::Entity
            | EventPart::Int
            | EventPart::Uint
            | EventPart::Int64
            | EventPart::Uint64
            | EventPart::Double => {}
        }
        message.write_byte(part as i32);
        match part {
            EventPart::Text => message.write_string(&self.text(n)?),
            EventPart::Bytes => message.write_bytes(&bytes),
            EventPart::Float => message.write_float(self.number_of(n)?),
            EventPart::Double => message.write_bytes(&self.wide(n)?.to_le_bytes()),
            EventPart::Int | EventPart::Uint => message.write_long(self.whole(n)?),
            EventPart::Int64 => message.write_int64(self.wide(n)?.cast_signed()),
            EventPart::Uint64 => message.write_uint64(self.wide(n)?),
            EventPart::Vector => {
                for value in self.point(n)?.get() {
                    message.write_float(value);
                }
            }
            EventPart::Entity => {
                let entity = self.entity(n)?;
                let number = self.world().extra(entity, "entnum");
                let number = float_to_int(number);
                message.write_entity(usize::try_from(number).unwrap_or(0));
            }
        }
        Ok(true)
    }
}
