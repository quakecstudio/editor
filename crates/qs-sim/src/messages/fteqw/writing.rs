// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, QWWriteDest, NQWriteDest, Write_GetClient, PF_Write_BoundForNetwork, PF_WriteByte, PF_WriteChar, PF_WriteShort, PF_WriteLong, PF_WriteInt, PF_WriteUInt64_Val, PF_WriteUInt64, PF_WriteInt64, PF_WriteAngle, PF_WriteCoord, PF_WriteFloat, PF_WriteDouble, PF_WriteString_Internal, PF_WriteString, PF_WritePicture, PF_WriteEntity, PF_WriteString2, PF_qtSingle_WriteByte, PF_qtSingle_WriteChar, PF_qtSingle_WriteShort, PF_qtSingle_WriteLong, PF_qtSingle_WriteAngle, PF_qtSingle_WriteCoord, PF_qtSingle_WriteString, PF_qtSingle_WriteEntity, PF_qtBroadcast_WriteByte, PF_qtBroadcast_WriteChar, PF_qtBroadcast_WriteShort, PF_qtBroadcast_WriteLong, PF_qtBroadcast_WriteAngle, PF_qtBroadcast_WriteCoord, PF_qtBroadcast_WriteString, PF_qtBroadcast_WriteEntity
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, MSG_WriteUInt64, MSG_WriteInt64, MSG_WriteDouble, MSG_WriteEntity, MSG_WriteULEB128

//! FTEQW's builtins that write a message a part at a time (FTEBI-24.8 to FTEBI-24.12).

use core::ops::RangeInclusive;

use qc_builtins::engine_state::MessageDest;
use qc_builtins::fte::{FteError, Function, general};
use qc_vm::convert::float_to_int;
use qc_vm::{ErrorKind, RunError};
use qs_units::Vec3;

use super::Delivery;
use crate::builtins::{PARM0, PARM1};
use crate::clients::{ClientId, SlotKind};
use crate::messages::Message;
use crate::protocol::quakeworld::{SVC_SETVIEW, SVC_TEMP_ENTITY, SVC_UPDATEFRAGS};
use crate::protocol::{COORD16_SCALE, WireCoord};
use crate::server::ServerCall;

/// What one of the builtins writes.
#[derive(Clone, Copy, Debug)]
enum Part {
    Byte,
    Char,
    Short,
    Long,
    /// An `int` parameter.
    Int,
    UInt64,
    Int64,
    Angle,
    Coord,
    Float,
    Double,
    Text,
    /// A text with no end.
    Letters,
    Entity,
    /// The name of a picture, and that none of it follows.
    Picture,
}

/// Where a builtin writes.
#[derive(Clone, Copy, Debug)]
enum Place {
    /// Where its first parameter says; the value is the second.
    Told,
    /// To the client that its first parameter is; the value is the second.
    Client,
    /// To everyone, and may be lost; the value is the first parameter.
    Everyone,
}

/// A destination that a program names, `MSG_*`.
#[derive(Clone, Copy, Debug)]
enum Dest {
    /// A buffer that more than one client is sent.
    Shared(MessageDest),
    /// `MSG_INIT`, which a program writes to only as the level loads.
    Init,
    /// `MSG_ONE`: the client that `msg_entity` is.
    One,
    /// `MSG_CSQC`: what the program's `SendEntity` tells a client program of an entity.
    ClientProgram,
}

impl Dest {
    const fn of(number: i32) -> Option<Self> {
        Some(match number {
            0 => Self::Shared(MessageDest::Broadcast),
            1 => Self::One,
            2 => Self::Shared(MessageDest::All),
            3 => Self::Init,
            4 => Self::Shared(MessageDest::Multicast),
            5 => Self::ClientProgram,
            _ => return None,
        })
    }
}

/// What a message holds of a number in one byte or two.
const BYTES: RangeInclusive<i32> = 0..=255;
const CHARS: RangeInclusive<i32> = -128..=127;
const SHORTS: RangeInclusive<i32> = -32768..=32767;
/// The bits of a number's byte that say how long it is ([`Message::write_uint64`]), and the bits of
/// each byte after it.
const LENGTH_BITS: u32 = 7;
const BYTE_BITS: u32 = 8;
/// From here up an entity takes three bytes.
const LONG_ENTITY: usize = 0x8000;
const LONG_ENTITY_MARK: u8 = 0x80;

impl ServerCall<'_, '_, '_> {
    /// Answers `function` when it is one that writes a message.
    pub(super) fn write_builtin(&mut self, function: Function) -> Option<Result<(), RunError>> {
        use Place::{Client, Everyone, Told};
        let (part, place) = match function {
            Function::Multicast => return Some(self.multicast_fte()),
            Function::WriteByte => (Part::Byte, Told),
            Function::WriteChar => (Part::Char, Told),
            Function::WriteShort => (Part::Short, Told),
            Function::WriteLong => (Part::Long, Told),
            Function::WriteInt => (Part::Int, Told),
            Function::WriteUInt64 => (Part::UInt64, Told),
            Function::WriteInt64 => (Part::Int64, Told),
            Function::WriteAngle => (Part::Angle, Told),
            Function::WriteCoord => (Part::Coord, Told),
            Function::WriteFloat => (Part::Float, Told),
            Function::WriteDouble => (Part::Double, Told),
            Function::WriteString => (Part::Text, Told),
            Function::WriteString2 => (Part::Letters, Told),
            Function::WriteEntity => (Part::Entity, Told),
            Function::WritePicture => (Part::Picture, Told),
            Function::QtSingleWriteByte => (Part::Byte, Client),
            Function::QtSingleWriteChar => (Part::Char, Client),
            Function::QtSingleWriteShort => (Part::Short, Client),
            Function::QtSingleWriteLong => (Part::Long, Client),
            Function::QtSingleWriteAngle => (Part::Angle, Client),
            Function::QtSingleWriteCoord => (Part::Coord, Client),
            Function::QtSingleWriteString => (Part::Text, Client),
            Function::QtSingleWriteEntity => (Part::Entity, Client),
            Function::QtBroadcastWriteByte => (Part::Byte, Everyone),
            Function::QtBroadcastWriteChar => (Part::Char, Everyone),
            Function::QtBroadcastWriteShort => (Part::Short, Everyone),
            Function::QtBroadcastWriteLong => (Part::Long, Everyone),
            Function::QtBroadcastWriteAngle => (Part::Angle, Everyone),
            Function::QtBroadcastWriteCoord => (Part::Coord, Everyone),
            Function::QtBroadcastWriteString => (Part::Text, Everyone),
            Function::QtBroadcastWriteEntity => (Part::Entity, Everyone),
            _ => return None,
        };
        Some(self.write_part(part, place))
    }

    fn write_part(&mut self, part: Part, place: Place) -> Result<(), RunError> {
        match place {
            Place::Told => {
                let bytes = self.bytes_of(part, PARM1)?;
                self.write_to(float_to_int(self.vm.parm_float(PARM0)), &bytes)
            }
            Place::Client => {
                let bytes = self.bytes_of(part, PARM1)?;
                let id = self.client_of(self.vm.parm_edict(PARM0)?);
                self.write_to_client(id, &bytes)
            }
            Place::Everyone => {
                let bytes = self.bytes_of(part, PARM0)?;
                self.share(MessageDest::Broadcast, &bytes)
            }
        }
    }

    /// The bytes of a part whose value is parameter `n`.
    fn bytes_of(&mut self, part: Part, n: u16) -> Result<Vec<u8>, RunError> {
        let value = self.vm.parm_float(n);
        Ok(match part {
            Part::Byte => {
                let value = self.bounded(value, &BYTES)?;
                self.message_of(|message| message.write_byte(value))
            }
            Part::Char => {
                let value = self.bounded(value, &CHARS)?;
                self.message_of(|message| message.write_byte(value))
            }
            Part::Short => {
                let value = self.bounded(value, &SHORTS)?;
                self.message_of(|message| message.write_short(value))
            }
            Part::Long => float_to_int(value).to_le_bytes().to_vec(),
            Part::Int => self.vm.parm_raw(n).to_le_bytes().to_vec(),
            Part::UInt64 => {
                let value = self.vm.parm_wide(n);
                self.message_of(|message| message.write_uint64(value))
            }
            Part::Int64 => {
                let value = self.vm.parm_wide(n).cast_signed();
                self.message_of(|message| message.write_int64(value))
            }
            Part::Angle => self.message_of(|message| message.write_angle(value)),
            Part::Coord => {
                self.check_coord(value)?;
                self.message_of(|message| message.write_coord(value))
            }
            Part::Float => value.to_le_bytes().to_vec(),
            Part::Double => self.vm.parm_wide(n).to_le_bytes().to_vec(),
            Part::Text => {
                let text = self.parm_texts(n)?;
                self.message_of(|message| message.write_string(&text))
            }
            Part::Letters => self.parm_texts(n)?,
            Part::Entity => {
                let entity = self.vm.parm_edict(n)?;
                self.message_of(|message| message.write_entity(entity))
            }
            Part::Picture => {
                let name = self.parm_text(n);
                self.message_of(|message| {
                    message.write_string(&name);
                    message.write_short(0);
                })
            }
        })
    }

    /// `PF_Write_BoundForNetwork`: a number that must be in `range`, of which a message holds no
    /// more than its lowest bits. A developer is told of one that is not (FTEBI-24.11).
    fn bounded(&mut self, value: f32, range: &RangeInclusive<i32>) -> Result<i32, RunError> {
        let value = float_to_int(value);
        if !range.contains(&value) && self.is_on("developer") {
            let (least, most) = (range.start(), range.end());
            let bits = most.wrapping_sub(*least);
            let low = value & bits;
            let kept = if low > *most { low | !bits } else { low };
            let warning = format!(
                "Write*: value {value} is outside of the required {least} to {most} range, \
                 truncating to {kept}\n"
            );
            self.con_printf(warning.as_bytes())?;
        }
        Ok(value)
    }

    /// Tells a developer of a coordinate that a message of eighths does not hold (FTEBI-24.11).
    fn check_coord(&mut self, place: f32) -> Result<(), RunError> {
        let eighths = match self.message_protocol().coord(place) {
            // FTE drops the rest here, where the message has the nearest one.
            WireCoord::Short(_) => float_to_int(place * COORD16_SCALE),
            WireCoord::Short24(..) | WireCoord::Long(_) | WireCoord::Float(_) => return Ok(()),
        };
        if SHORTS.contains(&eighths) || !self.is_on("developer") {
            return Ok(());
        }
        // FTE leaves the sign out for one that is too low.
        let least = if eighths < 0 { "4096" } else { "-4096" };
        let written = general(f64::from(place));
        let warning = format!(
            "WriteCoord: value {written} is outside of the required {least} to 4095.875 range\n"
        );
        self.con_printf(warning.as_bytes())
    }

    /// `bytes` to client `id`, when a real client may be there (`Write_GetClient`).
    fn write_to_client(&mut self, id: Option<ClientId>, bytes: &[u8]) -> Result<(), RunError> {
        let is_local = |id: &ClientId| {
            let slot = self.server.clients.get(*id);
            slot.is_some_and(|slot| slot.kind == SlotKind::Local)
        };
        match id.filter(is_local) {
            Some(id) => {
                self.note_view(id, bytes);
                self.send(id, Delivery::Reliable, bytes)
            }
            None => Ok(()),
        }
    }

    /// The program writes `bytes` to client `id`, which may be the end of an `svc_setview`: the
    /// server looks through the same eyes (FTENET-2.2).
    fn note_view(&mut self, id: ClientId, bytes: &[u8]) {
        let Some(slot) = self.server.clients.get_mut(id) else {
            return;
        };
        let [before, last] = slot.fte.written;
        slot.fte.written = match bytes {
            [byte] => [last, Some(*byte)],
            _ => [None; 2],
        };
        // The 5 of these two messages is a player or a kind of effect.
        let is_part = matches!(before, Some(SVC_UPDATEFRAGS | SVC_TEMP_ENTITY));
        if last == Some(SVC_SETVIEW)
            && !is_part
            && let [low, high] = *bytes
        {
            let entity = usize::from(u16::from_le_bytes([low, high]));
            slot.fte.camera = Some(entity).filter(|entity| *entity != id.edict());
        }
    }

    /// `bytes` where `number` says (FTEBI-24.8).
    fn write_to(&mut self, number: i32, bytes: &[u8]) -> Result<(), RunError> {
        let dest = Dest::of(number);
        if let Some(Dest::ClientProgram) = dest {
            if let Some(message) = &mut self.server.fte.program_message {
                message.extend_from_slice(bytes);
                return Ok(());
            }
            return Err(self.vm.run_error(ErrorKind::Builtin {
                message: "MSG_CSQC outside of SendEntity method".to_owned(),
            }));
        }
        if self.is_on("pr_nonetaccess") {
            return Ok(());
        }
        match dest {
            Some(Dest::Shared(dest)) => self.share(dest, bytes),
            Some(Dest::Init) if self.server.builtins.engine().server_active => self.refuse(
                FteError::Refused("PF_Write_*: MSG_INIT can only be written in spawn functions"),
            ),
            Some(Dest::Init) => self.share(MessageDest::Init, bytes),
            Some(Dest::One) => self.write_to_client(self.message_client(), bytes),
            Some(Dest::ClientProgram) | None => {
                self.refuse(FteError::Refused("WriteDest: bad destination"))
            }
        }
    }
}

impl Message {
    /// `MSG_WriteUInt64`: one to nine bytes, of which the first starts with as many set bits as
    /// bytes follow it (FTEBI-24.10).
    pub(super) fn write_uint64(&mut self, value: u64) {
        let bits = u64::BITS.saturating_sub(value.leading_zeros());
        let most = u64::BITS.div_euclid(BYTE_BITS);
        let longer = bits.saturating_sub(1).div_euclid(LENGTH_BITS).min(most);
        let length = usize::try_from(longer).unwrap_or(0);
        let marks = !u8::MAX.checked_shr(longer).unwrap_or(0);
        let [.., low] = value
            .checked_shr(longer.saturating_mul(BYTE_BITS))
            .unwrap_or(0)
            .to_be_bytes();
        self.write_bytes(&[marks | low]);
        let bytes = value.to_be_bytes();
        let first = bytes.len().saturating_sub(length);
        self.write_bytes(bytes.get(first..).unwrap_or_default());
    }

    /// `MSG_WriteInt64`: the sign goes into the lowest bit.
    pub(super) fn write_int64(&mut self, value: i64) {
        let sign = value >> i64::BITS.saturating_sub(1);
        self.write_uint64((value.wrapping_shl(1) ^ sign).cast_unsigned());
    }

    /// `MSG_WriteEntity`: two bytes, or three from number 32768 up.
    pub(super) fn write_entity(&mut self, number: usize) {
        let [.., third, second, first] = number.to_be_bytes();
        if number >= LONG_ENTITY {
            self.write_bytes(&[second, third | LONG_ENTITY_MARK, first]);
        } else {
            self.write_bytes(&[first, second]);
        }
    }

    /// `MSG_WriteULEB128`: seven bits a byte, the lowest first, and a mark on each but the last.
    pub(super) fn write_uleb128(&mut self, mut value: usize) {
        const MORE: usize = 1 << LENGTH_BITS;
        while value >= MORE {
            let [low, ..] = (value | MORE).to_le_bytes();
            self.write_bytes(&[low]);
            value >>= LENGTH_BITS;
        }
        let [last, ..] = value.to_le_bytes();
        self.write_bytes(&[last]);
    }

    /// The three coordinates of a place.
    pub(super) fn write_place(&mut self, place: Vec3) {
        for part in place.get() {
            self.write_coord(part);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::messages::{Message, Overflow};

    fn written(write: impl FnOnce(&mut Message)) -> Vec<u8> {
        let mut message = Message::new(usize::from(u8::MAX), Overflow::Fatal);
        write(&mut message);
        message.take()
    }

    // spec FTEBI-24.10: a number of up to 64 bits takes one to nine bytes, and the first says how many
    #[test]
    fn a_wide_number_takes_as_many_bytes_as_it_needs() {
        for (value, bytes) in [
            (0, &[0][..]),
            (0x7f, &[0x7f]),
            (0x80, &[0x80, 0x80]),
            (0x3fff, &[0xbf, 0xff]),
            (0x4000, &[0xc0, 0x40, 0]),
            ((1 << 49) - 1, &[0xfd, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]),
            (1 << 49, &[0xfe, 2, 0, 0, 0, 0, 0, 0]),
            (
                (1 << 56) - 1,
                &[0xfe, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
            ),
            (1 << 56, &[0xff, 1, 0, 0, 0, 0, 0, 0, 0]),
            (u64::MAX, &[0xff; 9]),
        ] {
            assert_eq!(written(|m| m.write_uint64(value)), bytes, "{value:#x}");
        }
    }

    // spec FTEBI-24.10: a number with a sign has the sign in its lowest bit
    #[test]
    fn a_wide_number_has_its_sign_last() {
        for (value, same) in [
            (0, 0),
            (1, 2),
            (-1, 1),
            (-2, 3),
            (i64::MAX, u64::MAX - 1),
            (i64::MIN, u64::MAX),
        ] {
            let signed = written(|m| m.write_int64(value));
            assert_eq!(signed, written(|m| m.write_uint64(same)), "{value}");
        }
    }

    // spec FTEBI-24.10: an entity takes two bytes, and three from number 32768 up
    #[test]
    fn a_far_entity_takes_three_bytes() {
        for (number, bytes) in [
            (1, &[1, 0][..]),
            (0x7fff, &[0xff, 0x7f]),
            (0x8000, &[0x80, 0x80, 0]),
            (0x0001_2345, &[0x23, 0x81, 0x45]),
        ] {
            assert_eq!(written(|m| m.write_entity(number)), bytes, "{number:#x}");
        }
    }

    // spec FTEBI-26.8: the number of a sound has seven bits a byte
    #[test]
    fn a_number_of_seven_bits_a_byte() {
        for (number, bytes) in [
            (0x7f, &[0x7f][..]),
            (0x80, &[0x80, 1]),
            (0x1234, &[0xb4, 0x24]),
            (0x4000, &[0x80, 0x80, 1]),
        ] {
            assert_eq!(written(|m| m.write_uleb128(number)), bytes, "{number:#x}");
        }
    }
}
