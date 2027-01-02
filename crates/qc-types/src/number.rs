// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, PR_UglyValueString

//! The five number types that FTE adds to id's eight types, and a value of each.

use crate::{DefType, Etype, Slot};

/// The type number of `ev_integer`, from `etype_t` in `engine/qclib/progslib.h`.
pub(crate) const EV_INTEGER: u16 = 8;
/// The type number of `ev_uint`, from `etype_t` in `engine/qclib/progslib.h`.
pub(crate) const EV_UINT: u16 = 9;
/// The type number of `ev_int64`, from `etype_t` in `engine/qclib/progslib.h`.
pub(crate) const EV_INT64: u16 = 10;
/// The type number of `ev_uint64`, from `etype_t` in `engine/qclib/progslib.h`.
pub(crate) const EV_UINT64: u16 = 11;
/// The type number of `ev_double`, from `etype_t` in `engine/qclib/progslib.h`.
pub(crate) const EV_DOUBLE: u16 = 12;

/// A number type of FTE's (FTEVM-19.1). A definition of one is [`DefType::Unknown`] to id's engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NumberType {
    /// `ev_integer`, type 8.
    Integer,
    /// `ev_uint`, type 9.
    Uint,
    /// `ev_int64`, type 10.
    Int64,
    /// `ev_uint64`, type 11.
    Uint64,
    /// `ev_double`, type 12.
    Double,
}

impl NumberType {
    /// Every number type, in type-number order.
    pub const ALL: [Self; 5] = [
        Self::Integer,
        Self::Uint,
        Self::Int64,
        Self::Uint64,
        Self::Double,
    ];

    /// The type number a definition stores for this type (FTEVM-19.1).
    #[must_use]
    pub const fn number(self) -> u16 {
        match self {
            Self::Integer => EV_INTEGER,
            Self::Uint => EV_UINT,
            Self::Int64 => EV_INT64,
            Self::Uint64 => EV_UINT64,
            Self::Double => EV_DOUBLE,
        }
    }

    /// The name the type goes by outside a program: FTE's own without its `ev_`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Integer => "integer",
            Self::Uint => "uint",
            Self::Int64 => "int64",
            Self::Uint64 => "uint64",
            Self::Double => "double",
        }
    }

    /// Slots a value of this type occupies: 2 for the types of 64 bits (FTEVM-19.1).
    #[must_use]
    pub const fn slot_count(self) -> usize {
        match self {
            Self::Integer | Self::Uint => 1,
            Self::Int64 | Self::Uint64 | Self::Double => 2,
        }
    }
}

/// A value of one of FTE's number types. It is written as `PR_UglyValueString` writes it
/// (FTEVM-19.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Number {
    /// An `ev_integer`.
    Integer(i32),
    /// An `ev_uint`.
    Uint(u32),
    /// An `ev_int64`.
    Int64(i64),
    /// An `ev_uint64`.
    Uint64(u64),
    /// An `ev_double`.
    Double(f64),
}

impl Number {
    /// The number of type `kind` that `slots` hold, the low half of 64 bits first; a missing slot
    /// is 0.
    #[must_use]
    pub fn from_slots(kind: NumberType, slots: &[Slot]) -> Self {
        let bits = |at: usize| slots.get(at).map_or(0, |slot| slot.bits());
        let wide = u64::from(bits(1)) << u32::BITS | u64::from(bits(0));
        match kind {
            NumberType::Integer => Self::Integer(bits(0).cast_signed()),
            NumberType::Uint => Self::Uint(bits(0)),
            NumberType::Int64 => Self::Int64(wide.cast_signed()),
            NumberType::Uint64 => Self::Uint64(wide),
            NumberType::Double => Self::Double(f64::from_bits(wide)),
        }
    }

    /// The slots that hold the number, as many as its type's [`NumberType::slot_count`].
    #[must_use]
    pub fn slots(self) -> Vec<Slot> {
        let wide = |bits: u64| {
            let [a, b, c, d, e, f, g, h] = bits.to_le_bytes();
            vec![
                Slot::from_bits(u32::from_le_bytes([a, b, c, d])),
                Slot::from_bits(u32::from_le_bytes([e, f, g, h])),
            ]
        };
        match self {
            Self::Integer(value) => vec![Slot::from_i32(value)],
            Self::Uint(value) => vec![Slot::from_bits(value)],
            Self::Int64(value) => wide(value.cast_unsigned()),
            Self::Uint64(value) => wide(value),
            Self::Double(value) => wide(value.to_bits()),
        }
    }

    /// The number's type.
    #[must_use]
    pub const fn kind(self) -> NumberType {
        match self {
            Self::Integer(_) => NumberType::Integer,
            Self::Uint(_) => NumberType::Uint,
            Self::Int64(_) => NumberType::Int64,
            Self::Uint64(_) => NumberType::Uint64,
            Self::Double(_) => NumberType::Double,
        }
    }
}

/// 2 to the 63: an `int64_t` holds the whole doubles from minus this up to but not this.
const INT64_BOUND: f64 = f64::from_bits(0x43E0_0000_0000_0000);

impl core::fmt::Display for Number {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Integer(value) => value.fmt(f),
            Self::Uint(value) => value.fmt(f),
            Self::Int64(value) => value.fmt(f),
            Self::Uint64(value) => value.fmt(f),
            // `if (val->_double == (pint64_t)val->_double)` prints it with no decimals.
            Self::Double(value)
                if (-INT64_BOUND..INT64_BOUND).contains(value) && value.fract() == 0.0 =>
            {
                write!(f, "{:.0}", value + 0.0)
            }
            Self::Double(value) => write!(f, "{value:.6}"),
        }
    }
}

/// The type of a definition's value, FTE's number types among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValueType {
    /// One of id's eight types.
    Id(Etype),
    /// One of FTE's number types.
    Number(NumberType),
    /// Any other number, which no engine reads or writes a value of: a structure's, for one.
    Other(u16),
}

impl ValueType {
    /// The type's number in a program's definitions.
    #[must_use]
    pub const fn number(self) -> u16 {
        match self {
            Self::Id(etype) => etype.number(),
            Self::Number(kind) => kind.number(),
            Self::Other(number) => number,
        }
    }

    /// Slots a value of this type occupies, 1 for a type whose size is not known.
    #[must_use]
    pub const fn slot_count(self) -> usize {
        match self {
            Self::Id(etype) => etype.slot_count(),
            Self::Number(kind) => kind.slot_count(),
            Self::Other(_) => 1,
        }
    }
}

impl From<Etype> for ValueType {
    fn from(etype: Etype) -> Self {
        Self::Id(etype)
    }
}

impl From<DefType> for ValueType {
    fn from(def: DefType) -> Self {
        match def {
            DefType::Known(etype) => Self::Id(etype),
            DefType::Unknown(number) => NumberType::ALL
                .into_iter()
                .find(|kind| kind.number() == number)
                .map_or(Self::Other(number), Self::Number),
        }
    }
}

impl core::fmt::Display for ValueType {
    /// The type's name without the `ev_` of id's and FTE's.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Id(etype) => f.write_str(etype.name().trim_start_matches("ev_")),
            Self::Number(kind) => f.write_str(kind.name()),
            Self::Other(number) => write!(f, "type {number}"),
        }
    }
}
