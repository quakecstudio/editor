// SPDX-License-Identifier: GPL-3.0-or-later

//! A constant's value as the words of the immediate that holds it: a folded constant's and a
//! parameter's default, which the code generator writes.

/// A constant a statement names: the words of its value and the kind of immediate that holds
/// them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Immediate {
    /// The kind of immediate.
    pub kind: ImmediateKind,
    /// Its words: one, two for a 64-bit integer or a double, the low word first, or three for
    /// a vector.
    pub words: [u32; 3],
}

impl Immediate {
    /// The words of a 64-bit integer or a double.
    const WIDE_WORDS: usize = 2;

    /// The words of its value: one, two for a 64-bit integer or a double, three for a vector.
    #[must_use]
    pub fn value(&self) -> &[u32] {
        let count = match self.kind {
            ImmediateKind::Float | ImmediateKind::Integer | ImmediateKind::Uint => 1,
            ImmediateKind::Int64 | ImmediateKind::Uint64 | ImmediateKind::Double => {
                Self::WIDE_WORDS
            }
            ImmediateKind::Vector => self.words.len(),
        };
        self.words.get(..count).unwrap_or(&self.words)
    }
}

/// The kinds of immediate a statement names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImmediateKind {
    /// A float.
    Float,
    /// A vector.
    Vector,
    /// An integer (FTEF-26.3).
    Integer,
    /// An unsigned integer, `QCC_MakeUIntConst`, which shares an integer's immediate of the
    /// same bits (FTEF-3.6).
    Uint,
    /// A signed integer of 64 bits, `QCC_MakeInt64Const`.
    Int64,
    /// An unsigned integer of 64 bits, `QCC_MakeUInt64Const`.
    Uint64,
    /// A double, `QCC_MakeDoubleConst`.
    Double,
}
