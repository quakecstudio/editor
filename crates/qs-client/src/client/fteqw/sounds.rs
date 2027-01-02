// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_parse.c, CLNQ_ParseStartSoundPacket, CL_ParseStaticSound
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, MSG_ReadUInt64, MSG_ReadULEB128, MSG_ReadBigEntity

//! The sounds that FTE's server starts and stops (FTEBI-26.4, FTEBI-26.6, FTEBI-26.8).

use qc_edict::SoundEntity;
use qc_vm::convert::{double_to_float, int_to_float};
use qs_sim::protocol::SND_LARGEENTITY;
use qs_sim::protocol::fteqw::{
    SND_FLAGS_SHIFT, SND_MOREFLAGS, SND_PITCHADJ, SND_TIMEOFS, SND_VELOCITY, SOUND_TOLD,
};
use qs_sound::{Playing, SoundFlags};
use qs_units::Vec3;

use crate::client::{Client, Event, ParseError, SoundRef, SoundStart};
use crate::message::{
    BYTE_BITS, Reader, SHORT_BITS, SND_ATTENUATION, SND_LARGESOUND, SND_PACKET_ATTENUATION,
    SND_PACKET_VOLUME, SND_VOLUME, SOUND_ATTENUATION_STEP, SOUND_CHANNEL_MASK, SOUND_CHANNEL_SHIFT,
    SOUND_VOLUME_FULL,
};

const PITCH_SCALE: f32 = 100.0;
const TIME_SCALE: f32 = 1000.0;
const SPEED_SCALE: f32 = 8.0;
/// The bit of a byte, or of an entity's short, that says that more follows.
const MORE_BYTE: u8 = 0x80;
const MORE_ENTITY: i32 = 0x8000;
/// The bits of a number that each byte of it has.
const LENGTH_BITS: u32 = 7;
/// The one flag of a static sound's message: its number has as many bytes as it needs.
const LONG_NUMBER: i32 = 1;

impl Reader<'_> {
    /// `MSG_ReadUInt64`: the high bits of the first byte say how many bytes come after it.
    fn uint64(&mut self) -> u64 {
        let first = self.byte_u8();
        let after = first.leading_ones();
        let head = u8::MAX.checked_shr(after).unwrap_or(0) & first;
        (0..after).fold(u64::from(head), |value, _| {
            value.wrapping_shl(u8::BITS) | u64::from(self.byte_u8())
        })
    }

    /// `MSG_ReadULEB128`: seven bits a byte, the lowest first.
    fn uleb128(&mut self) -> u64 {
        let mut value = 0;
        let mut shift = 0_u32;
        while !self.bad() {
            let byte = self.byte_u8();
            value |= u64::from(byte & !MORE_BYTE).checked_shl(shift).unwrap_or(0);
            shift = shift.saturating_add(LENGTH_BITS);
            if byte & MORE_BYTE == 0 {
                break;
            }
        }
        value
    }

    /// `MSG_ReadBigEntity`: two bytes, or three for a number from 32768 up.
    pub(super) fn entity(&mut self) -> i32 {
        let number = self.short() & SHORT_BITS;
        if number & MORE_ENTITY == 0 {
            number
        } else {
            (number & !MORE_ENTITY) << BYTE_BITS | self.byte()
        }
    }
}

impl Client {
    /// What the sound that a message starts does. Under FTE the one without a number stops what
    /// its entity plays on the channel (FTEBI-26.6).
    pub(in crate::client) const fn started(&self, start: SoundStart) -> Event {
        match (&self.fteqw, &start.sound) {
            (Some(_), SoundRef::Index(0)) => Event::StopSound {
                entity: start.entity,
                channel: start.channel,
            },
            (Some(_) | None, SoundRef::Index(_) | SoundRef::Name(_)) => Event::Sound(start),
        }
    }

    /// `CLNQ_ParseStartSoundPacket` (FTEBI-26.4): the message of Quake's and FTE's own one of
    /// QuakeWorld's.
    pub(in crate::client) fn read_sound(
        &self,
        r: &mut Reader<'_>,
    ) -> Result<SoundStart, ParseError> {
        let parts = r.byte();
        let more = if parts & SND_MOREFLAGS == 0 {
            0
        } else {
            i32::try_from(r.uint64() & u64::from(u16::MAX)).unwrap_or(0)
        };
        let parts = parts | more << SND_FLAGS_SHIFT;
        let volume = if parts & SND_VOLUME == 0 {
            SND_PACKET_VOLUME
        } else {
            r.byte()
        };
        let attenuation = if parts & SND_ATTENUATION == 0 {
            SND_PACKET_ATTENUATION
        } else {
            double_to_float(f64::from(r.byte()) / SOUND_ATTENUATION_STEP)
        };
        let rate = if parts & SND_PITCHADJ == 0 {
            1.0
        } else {
            int_to_float(r.byte()) / PITCH_SCALE
        };
        let offset = if parts & SND_TIMEOFS == 0 {
            0.0
        } else {
            int_to_float(r.short()) / TIME_SCALE
        };
        let velocity = if parts & SND_VELOCITY == 0 {
            Vec3::ZERO
        } else {
            let mut part = || int_to_float(r.short()) / SPEED_SCALE;
            Vec3::new(part(), part(), part())
        };
        let (entity, channel) = if parts & SND_LARGEENTITY == 0 {
            let packed = r.short() & SHORT_BITS;
            (packed >> SOUND_CHANNEL_SHIFT, packed & SOUND_CHANNEL_MASK)
        } else {
            (r.entity(), r.byte())
        };
        let number = if parts & SND_LARGESOUND == 0 {
            r.byte()
        } else {
            r.short() & SHORT_BITS
        };
        let origin = r.coords();
        if usize::try_from(entity).is_ok_and(|entity| entity > self.limits.edicts) {
            return Err(ParseError::SoundEntity(entity));
        }
        if usize::try_from(number).is_ok_and(|number| number >= self.limits.sounds) {
            return Err(ParseError::SoundNumber(number));
        }
        Ok(SoundStart {
            entity: SoundEntity::new(entity),
            channel,
            sound: SoundRef::Index(usize::try_from(number).unwrap_or(0)),
            origin,
            volume: double_to_float(f64::from(volume) / SOUND_VOLUME_FULL),
            attenuation,
            playing: Playing {
                velocity,
                rate,
                offset,
                flags: SoundFlags::new((more & SOUND_TOLD).cast_unsigned()),
            },
        })
    }

    /// `CL_ParseStaticSound` for the message that has flags (FTEBI-26.8).
    pub(super) fn read_static_sound(r: &mut Reader<'_>) -> Result<Event, ParseError> {
        let flags = r.byte();
        if flags & !LONG_NUMBER != 0 {
            return Err(ParseError::StaticSoundFlags(flags));
        }
        let origin = r.coords();
        let number = if flags & LONG_NUMBER == 0 {
            u64::from(r.byte_u8())
        } else {
            r.uleb128() & u64::from(u16::MAX)
        };
        Ok(Event::StaticSound {
            origin,
            sound: usize::try_from(number).unwrap_or(0),
            volume: r.byte(),
            attenuation: r.byte(),
        })
    }
}

#[cfg(test)]
mod tests;
