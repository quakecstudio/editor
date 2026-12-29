// SPDX-License-Identifier: GPL-3.0-or-later

//! A global slot: 32 bits that the reader gives a meaning.

/// One 4-byte cell of the globals or of an entity's fields, held as its raw bits.
///
/// Implements PROGS-17.1: the same bits read as an `f32` or as an `i32`, like id's `eval_t`
/// union; nothing converts between the two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Slot(pub(super) u32);

impl Slot {
    /// The slot whose bits are all 0: the float 0, the integer 0 and every null reference.
    pub const ZERO: Self = Self(0);

    /// The slot holding exactly these bits.
    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    /// The slot's bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// A slot whose bits are this float's.
    #[must_use]
    pub const fn from_f32(value: f32) -> Self {
        Self(value.to_bits())
    }

    /// A slot whose bits are this integer's two's-complement representation.
    #[must_use]
    pub const fn from_i32(value: i32) -> Self {
        Self(u32::from_ne_bytes(value.to_ne_bytes()))
    }

    /// The slot's bits read as a float, id's `_float`.
    #[must_use]
    pub const fn as_f32(self) -> f32 {
        f32::from_bits(self.0)
    }

    /// The slot's bits read as an integer, id's `_int`.
    #[must_use]
    pub const fn as_i32(self) -> i32 {
        i32::from_ne_bytes(self.0.to_ne_bytes())
    }

    /// The slot as the 4 little-endian bytes a progs.dat stores.
    #[must_use]
    pub const fn to_le_bytes(self) -> [u8; 4] {
        self.0.to_le_bytes()
    }

    /// The slot stored as these 4 little-endian bytes.
    #[must_use]
    pub const fn from_le_bytes(bytes: [u8; 4]) -> Self {
        Self(u32::from_le_bytes(bytes))
    }
}
