// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, QWWriteDest, NQWriteDest, Write_GetClient, PF_Write_BoundForNetwork, PF_WriteByte, PF_WriteChar, PF_WriteShort, PF_WriteLong, PF_WriteInt, PF_WriteUInt64_Val, PF_WriteUInt64, PF_WriteInt64, PF_WriteAngle, PF_WriteCoord, PF_WriteFloat, PF_WriteDouble, PF_WriteString_Internal, PF_WriteString, PF_WritePicture, PF_WriteEntity, PF_WriteString2, PF_qtSingle_WriteByte, PF_qtSingle_WriteChar, PF_qtSingle_WriteShort, PF_qtSingle_WriteLong, PF_qtSingle_WriteAngle, PF_qtSingle_WriteCoord, PF_qtSingle_WriteString, PF_qtSingle_WriteEntity, PF_qtBroadcast_WriteByte, PF_qtBroadcast_WriteChar, PF_qtBroadcast_WriteShort, PF_qtBroadcast_WriteLong, PF_qtBroadcast_WriteAngle, PF_qtBroadcast_WriteCoord, PF_qtBroadcast_WriteString, PF_qtBroadcast_WriteEntity

//! FTEQW's builtins that write a message a part at a time (FTEBI-24.8 to FTEBI-24.12).

use core::ops::RangeInclusive;

use qc_builtins::BuiltinError;
use qc_builtins::fte::{Fault, FteError, Function, general};
use qc_vm::RunError;
use qc_vm::convert::float_to_int;

use super::map::MapCall;
use super::sending::{Delivery, Shared};
use crate::clients::{ClientId, SlotKind};
use crate::messages::Overflow;
use crate::protocol::{SVC_SETVIEW, SVC_TEMP_ENTITY};

/// The most that a program writes in one call.
const LARGEST: usize = 65536;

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
    Buffer(Shared),
    /// `MSG_ONE`: the client that `msg_entity` is.
    One,
    /// `MSG_MULTICAST`: kept for `multicast`.
    Multicast,
    /// `MSG_CSQC`: what the program's `SendEntity` tells a client program of an entity.
    ClientProgram,
}

impl Dest {
    const fn of(number: i32) -> Option<Self> {
        Some(match number {
            0 => Self::Buffer(Shared::Broadcast),
            1 => Self::One,
            2 => Self::Buffer(Shared::All),
            3 => Self::Buffer(Shared::Init),
            4 => Self::Multicast,
            5 => Self::ClientProgram,
            _ => return None,
        })
    }
}

/// What a message holds of a number in one byte or two.
const BYTES: RangeInclusive<i32> = 0..=255;
const CHARS: RangeInclusive<i32> = -128..=127;
const SHORTS: RangeInclusive<i32> = -32768..=32767;

impl MapCall<'_, '_, '_> {
    /// Answers `function` when it is one that writes a message.
    pub(super) fn write(&mut self, function: Function) -> Option<Result<(), RunError>> {
        use Place::{Client, Everyone, Told};
        let (part, place) = match function {
            Function::Multicast => return Some(self.multicast()),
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
        let n = match place {
            Place::Told | Place::Client => 1,
            Place::Everyone => 0,
        };
        let bytes = self.part(part, n)?;
        let one = match place {
            Place::Told => {
                let number = float_to_int(self.number_of(0)?);
                self.write_to(number, &bytes)?;
                match Dest::of(number) {
                    Some(Dest::One) => self.world().message_client(),
                    _ => None,
                }
            }
            Place::Client => {
                let n = self.entity(0)?;
                let id = self.world().client_of(n);
                self.write_to_client(id, &bytes)?;
                id
            }
            Place::Everyone => {
                self.world().share(Shared::Broadcast, &bytes)?;
                None
            }
        };
        if let Some(id) = one {
            self.note_view(id, part, &bytes);
        }
        Ok(())
    }

    /// The part of `NPP_NQFlush` for `svc_setview`: a client that the program shows the eyes of
    /// another entity is told of what that one sees (FTENET-2.2).
    fn note_view(&mut self, id: ClientId, part: Part, bytes: &[u8]) {
        let command = match (part, bytes) {
            (Part::Byte, [command]) => Some(i32::from(*command)),
            _ => None,
        };
        let before = core::mem::replace(&mut self.server.fteqw.outbox.command, command);
        match part {
            Part::Entity if before == Some(SVC_SETVIEW) => {
                let entity = self.entity(1).ok().filter(|n| *n != id.edict());
                self.world().viewing(id).through = entity;
            }
            // The number of a kind of beam, which an entity follows too.
            Part::Byte if before == Some(SVC_TEMP_ENTITY) => {
                self.server.fteqw.outbox.command = None;
            }
            _ => {}
        }
    }

    /// The bytes of a part whose value is parameter `n`.
    fn part(&mut self, part: Part, n: u16) -> Result<Vec<u8>, RunError> {
        let mut message = self.world().new_message(LARGEST, Overflow::Fatal);
        match part {
            Part::Byte => message.write_byte(self.bounded(n, &BYTES)?),
            Part::Char => message.write_byte(self.bounded(n, &CHARS)?),
            Part::Short => message.write_short(self.bounded(n, &SHORTS)?),
            Part::Long => message.write_long(float_to_int(self.number_of(n)?)),
            Part::Int => message.write_long(self.read(|call| call.call().int(n))?),
            Part::UInt64 => message.write_uint64(self.wide(n)?),
            Part::Int64 => message.write_int64(self.wide(n)?.cast_signed()),
            Part::Angle => message.write_angle(self.number_of(n)?),
            Part::Coord => {
                let place = self.number_of(n)?;
                self.check_coord(place)?;
                message.write_coord(place);
            }
            Part::Float => message.write_float(self.number_of(n)?),
            Part::Double => message.write_double(f64::from_bits(self.wide(n)?)),
            Part::Text => message.write_string(&self.text_from(n)?),
            Part::Letters => message.write_bytes(&self.text_from(n)?),
            Part::Entity => message.write_entity(self.entity(n)?),
            Part::Picture => {
                message.write_string(&self.text(n)?);
                message.write_short(0);
            }
        }
        Ok(message.take())
    }

    /// A parameter of two slots.
    pub(super) fn wide(&mut self, n: u16) -> Result<u64, RunError> {
        self.read(|call| call.call().wide(n))
    }

    /// `PF_Write_BoundForNetwork`: a number that must be in `range`, of which a message holds no
    /// more than its lowest bits.
    fn bounded(&mut self, n: u16, range: &RangeInclusive<i32>) -> Result<i32, RunError> {
        let value = float_to_int(self.number_of(n)?);
        if !range.contains(&value) && self.world().is_on("developer") {
            let (least, most) = (range.start(), range.end());
            let bits = most.wrapping_sub(*least);
            let low = value & bits;
            let kept = if low > *most { low | !bits } else { low };
            let warning = format!(
                "Write*: value {value} is outside of the required {least} to {most} range, truncating to {kept}\n"
            );
            self.world().con_printf(warning.as_bytes())?;
        }
        Ok(value)
    }

    /// Tells a developer of a coordinate that a message of eighths does not hold.
    fn check_coord(&mut self, place: f32) -> Result<(), RunError> {
        const EIGHTHS: f32 = 8.0;
        let mut world = self.world();
        let eighths = float_to_int(place * EIGHTHS);
        if !world.server.messages.protocol.is_netquake()
            || SHORTS.contains(&eighths)
            || !world.is_on("developer")
        {
            return Ok(());
        }
        let least = if eighths < 0 { "4096" } else { "-4096" };
        let written = general(f64::from(place));
        let warning = format!(
            "WriteCoord: value {written} is outside of the required {least} to 4095.875 range\n"
        );
        world.con_printf(warning.as_bytes())
    }

    fn write_to_client(&mut self, id: Option<ClientId>, bytes: &[u8]) -> Result<(), RunError> {
        let mut world = self.world();
        let is_real = |id: &ClientId| {
            let slot = world.server.clients.get(*id);
            slot.is_some_and(|slot| slot.kind == SlotKind::Local)
        };
        match id.filter(is_real) {
            Some(id) => world.send(id, Delivery::Reliable, bytes),
            None => Ok(()),
        }
    }

    /// `bytes` where `number` says (FTEBI-24.8).
    pub(super) fn write_to(&mut self, number: i32, bytes: &[u8]) -> Result<(), RunError> {
        let dest = Dest::of(number);
        if let Some(Dest::ClientProgram) = dest {
            if let Some(entity) = &mut self.server.fteqw.outbox.entity {
                entity.extend_from_slice(bytes);
                return Ok(());
            }
            let error = FteError::Refused("MSG_CSQC outside of SendEntity method");
            return self.read(|_| Err(BuiltinError::Fte(Fault::Abort(error))));
        }
        let world = self.world();
        if world.setting_named("pr_nonetaccess", 0.0) != 0.0 {
            return Ok(());
        }
        let is_active = world.server.builtins.engine().server_active;
        match dest {
            Some(Dest::Buffer(Shared::Init)) if is_active => {
                self.refuse("PF_Write_*: MSG_INIT can only be written in spawn functions")
            }
            Some(Dest::Buffer(dest)) => self.world().share(dest, bytes),
            Some(Dest::One) => {
                let id = world.message_client();
                self.write_to_client(id, bytes)
            }
            Some(Dest::Multicast) => self.gather(bytes),
            Some(Dest::ClientProgram) | None => self.refuse("WriteDest: bad destination"),
        }
    }
}
