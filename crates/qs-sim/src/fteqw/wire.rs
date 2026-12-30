// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, MSG_WriteUInt64, MSG_WriteInt64, MSG_WriteDouble, MSG_WriteEntity, MSG_WriteULEB128, MSG_WriteDir

//! What FTEQW writes in a message that id's engine has no function for (FTEBI-24.10).

use qs_mdl::mdl::MDL_VERTEX_NORMALS;
use qs_units::Vec3;

use crate::messages::Message;

/// An entity from this number up takes three bytes.
const LARGE_ENTITY: u32 = 0x8000;
/// How far the last byte of a large entity's number is below the others.
const ENTITY_SHIFT: u32 = 8;
/// The bits of a number that each byte after the first adds.
const LENGTH_STEP: u32 = 7;
const LOW_BITS: usize = 0x7f;
const MORE_FOLLOW: i32 = 0x80;
/// The most bytes after the first.
const MOST_MORE: usize = 8;

impl Message {
    /// `MSG_WriteEntity`.
    pub(super) fn write_entity(&mut self, n: usize) {
        let n = u32::try_from(n).unwrap_or(0);
        if n < LARGE_ENTITY {
            self.write_short(n.cast_signed());
        } else {
            self.write_short(((n >> ENTITY_SHIFT) | LARGE_ENTITY).cast_signed());
            self.write_byte(n.cast_signed());
        }
    }

    /// `MSG_WriteUInt64`: as many bytes as the number needs, whose count is how many bits the
    /// first starts with that are set.
    pub(super) fn write_uint64(&mut self, value: u64) {
        let mut more = 0_usize;
        let mut limit = 1_u64 << LENGTH_STEP;
        while value >= limit && more < MOST_MORE {
            more = more.saturating_add(1);
            limit = limit.wrapping_shl(LENGTH_STEP);
        }
        let bytes = value.to_be_bytes();
        let (unsent, sent) = bytes.split_at(MOST_MORE.saturating_sub(more));
        let marks = !u8::MAX
            .checked_shr(u32::try_from(more).unwrap_or(0))
            .unwrap_or(0);
        let top = unsent.last().copied().unwrap_or(0);
        self.write_byte(i32::from(marks | top));
        self.write_bytes(sent);
    }

    /// `MSG_WriteInt64`: with the sign in the lowest bit.
    pub(super) fn write_int64(&mut self, value: i64) {
        let sign = u64::from(value < 0);
        let size = if value < 0 { !value } else { value };
        self.write_uint64((size.cast_unsigned() << 1) | sign);
    }

    /// `MSG_WriteDouble`.
    pub(super) fn write_double(&mut self, value: f64) {
        self.write_bytes(&value.to_le_bytes());
    }

    /// `MSG_WriteULEB128`: seven bits to a byte, the lowest first, each byte but the last with its
    /// top bit set.
    pub(super) fn write_uleb128(&mut self, mut value: usize) {
        loop {
            let low = i32::try_from(value & LOW_BITS).unwrap_or(0);
            value >>= LENGTH_STEP;
            if value == 0 {
                self.write_byte(low);
                return;
            }
            self.write_byte(low | MORE_FOLLOW);
        }
    }

    /// `MSG_WriteDir`: the number of the normal that is nearest to a direction.
    pub(super) fn write_dir(&mut self, direction: Vec3) {
        let mut nearest = 0;
        let mut most = 0.0;
        for (n, normal) in (0..).zip(MDL_VERTEX_NORMALS) {
            let along = direction.dot(Vec3::from_array(normal));
            if along > most {
                most = along;
                nearest = n;
            }
        }
        self.write_byte(nearest);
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
    use crate::messages::{Message, NET_MAX_MSGLEN, Overflow};

    fn written(write: impl Fn(&mut Message)) -> Vec<u8> {
        let mut message = Message::new(NET_MAX_MSGLEN, Overflow::Fatal);
        write(&mut message);
        message.take()
    }

    // spec FTEBI-24.10: an entity takes two bytes, or three from number 0x8000 up
    #[test]
    fn an_entity_is_a_short_or_three_bytes() {
        for (n, bytes) in [
            (1, vec![1, 0]),
            (0x7fff, vec![0xff, 0x7f]),
            (0x8000, vec![0x80, 0x80, 0]),
            (0x1_2345, vec![0x23, 0x81, 0x45]),
        ] {
            assert_eq!(written(|message| message.write_entity(n)), bytes, "{n:#x}");
        }
    }

    // spec FTEBI-24.10: a number of 64 bits takes from one byte to nine, and one with a sign has it
    // in the lowest bit
    #[test]
    fn a_wide_number_takes_the_bytes_it_needs() {
        for (value, bytes) in [
            (0, vec![0]),
            (127, vec![127]),
            (128, vec![0x80, 128]),
            (0x3fff, vec![0xbf, 0xff]),
            (0x4000, vec![0xc0, 0x40, 0]),
            (
                u64::MAX,
                vec![0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
            ),
        ] {
            assert_eq!(
                written(|message| message.write_uint64(value)),
                bytes,
                "{value:#x}"
            );
        }
        for (value, bytes) in [
            (0, vec![0]),
            (1, vec![2]),
            (-1, vec![1]),
            (-65, vec![0x80, 129]),
        ] {
            assert_eq!(
                written(|message| message.write_int64(value)),
                bytes,
                "{value}"
            );
        }
    }

    // spec FTEBI-24.10: a double is its eight bytes, the lowest first
    #[test]
    fn a_double_is_eight_bytes() {
        assert_eq!(
            written(|message| message.write_double(1.0)),
            [0, 0, 0, 0, 0, 0, 0xf0, 0x3f]
        );
    }
}
