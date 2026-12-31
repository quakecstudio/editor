// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_ExecuteCode16, PR_ExecuteCode32

//! The arithmetic that C's operators leave to the compiler or the processor, each with the one
//! answer this specification fixes (FTEVM-6, FTEVM-7).

/// The bits a bitfield's width takes in its operand, `OPB->_uint&0xff` (FTEVM-6.9).
const WIDTH_BITS: u32 = 0xFF;

/// How far up the operand a bitfield's place is, `OPB->_uint>>8` (FTEVM-6.9).
const PLACE_SHIFT: u32 = 8;

/// The bits of a number.
const NUMBER_BITS: u32 = 32;

/// `EVAL_FLOATISTRUE`'s mask, which leaves the sign out (FTEVM-8.1).
const NOT_SIGN: u32 = 0x7FFF_FFFF;

/// `OP_DIV_I` (FTEVM-6.3): 0 for a division by 0, and the largest number for the one quotient
/// that does not fit.
pub(super) const fn divide(a: i32, b: i32) -> i32 {
    match (a.checked_div(b), b) {
        (Some(quotient), _) => quotient,
        (None, 0) => 0,
        (None, _) => i32::MAX,
    }
}

/// `EVAL_FLOATISTRUE`: whether any bit but the sign is set (FTEVM-8.1).
pub(super) const fn is_true(bits: u32) -> bool {
    bits & NOT_SIGN != 0
}

/// A bitfield of a number, as the second operand of `OP_BITEXTEND_*` and `OP_BITCOPY_I` packs it
/// (FTEVM-6.9).
#[derive(Clone, Copy, Debug)]
pub(super) struct Bitfield {
    width: u32,
    place: u32,
}

impl Bitfield {
    pub(super) const fn unpack(packed: u32) -> Self {
        Self {
            width: packed & WIDTH_BITS,
            place: packed.wrapping_shr(PLACE_SHIFT),
        }
    }

    /// How far down a field at the top of a number is from its value.
    const fn down(self) -> u32 {
        NUMBER_BITS.wrapping_sub(self.width)
    }

    /// `value` with the field at its top: every bit above it is gone.
    const fn at_top(self, value: u32) -> u32 {
        value.wrapping_shl(self.down().wrapping_sub(self.place))
    }

    /// `OP_BITEXTEND_I`: the field of `value`, its top bit its sign.
    pub(super) const fn extend_signed(self, value: i32) -> i32 {
        self.at_top(value.cast_unsigned())
            .cast_signed()
            .wrapping_shr(self.down())
    }

    /// `OP_BITEXTEND_U`: the field of `value`.
    pub(super) const fn extend(self, value: u32) -> u32 {
        self.at_top(value).wrapping_shr(self.down())
    }

    /// `OP_BITCOPY_I`: `into` with the field set to `value`.
    pub(super) const fn insert(self, value: u32, into: u32) -> u32 {
        let mask = 1_u32.wrapping_shl(self.width).wrapping_sub(1);
        (into & !mask.wrapping_shl(self.place)) | (value & mask).wrapping_shl(self.place)
    }
}
