// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_comp.h, etype_t
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, type_size
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_cmdlib.c, type_size

//! The eight types of a value, as `progs.dat` numbers them.

use super::PROGS_VECTOR_SLOTS;
use super::number::{EV_DOUBLE, EV_INT64, EV_INTEGER, EV_UINT, EV_UINT64};

/// Number of vanilla QC types, `ev_void` to `ev_pointer`.
///
/// `PROGS_TYPE_COUNT` in PROGS-16, from `etype_t` in `WinQuake/pr_comp.h`.
pub const PROGS_TYPE_COUNT: u16 = 8;

/// One of the eight vanilla QC types, id's `etype_t`.
///
/// Implements PROGS-16.1. The discriminant is the type number a definition stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Etype {
    /// `ev_void`, type 0: a slot that holds nothing.
    Void = 0,
    /// `ev_string`, type 1: a [`StringRef`].
    String = 1,
    /// `ev_float`, type 2: an `f32`.
    Float = 2,
    /// `ev_vector`, type 3: three `f32`, x first.
    Vector = 3,
    /// `ev_entity`, type 4: an [`EntityRef`].
    Entity = 4,
    /// `ev_field`, type 5: a [`FieldRef`].
    Field = 5,
    /// `ev_function`, type 6: a [`FunctionRef`].
    Function = 6,
    /// `ev_pointer`, type 7: a [`PointerRef`].
    Pointer = 7,
}

impl Etype {
    /// Every type, in type-number order.
    pub const ALL: [Self; PROGS_TYPE_COUNT as usize] = [
        Self::Void,
        Self::String,
        Self::Float,
        Self::Vector,
        Self::Entity,
        Self::Field,
        Self::Function,
        Self::Pointer,
    ];

    /// The type with this number, or `None` above 7 (PROGS-16.1, PROGS-16.3).
    #[must_use]
    pub const fn from_number(number: u16) -> Option<Self> {
        match number {
            0 => Some(Self::Void),
            1 => Some(Self::String),
            2 => Some(Self::Float),
            3 => Some(Self::Vector),
            4 => Some(Self::Entity),
            5 => Some(Self::Field),
            6 => Some(Self::Function),
            7 => Some(Self::Pointer),
            _ => None,
        }
    }

    /// The type number a definition stores for this type (PROGS-16.1).
    #[must_use]
    pub const fn number(self) -> u16 {
        match self {
            Self::Void => 0,
            Self::String => 1,
            Self::Float => 2,
            Self::Vector => 3,
            Self::Entity => 4,
            Self::Field => 5,
            Self::Function => 6,
            Self::Pointer => 7,
        }
    }

    /// Slots a value of this type occupies, id's `type_size`.
    ///
    /// Implements PROGS-16.2: 3 for a vector and 1 for every other type, including the
    /// pointer, as on the 32-bit engine id shipped and in qcc's table.
    #[must_use]
    pub const fn slot_count(self) -> usize {
        match self {
            Self::Vector => PROGS_VECTOR_SLOTS,
            Self::Void
            | Self::String
            | Self::Float
            | Self::Entity
            | Self::Field
            | Self::Function
            | Self::Pointer => 1,
        }
    }

    /// id's name for the type, `ev_void` to `ev_pointer` (PROGS-16.1).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Void => "ev_void",
            Self::String => "ev_string",
            Self::Float => "ev_float",
            Self::Vector => "ev_vector",
            Self::Entity => "ev_entity",
            Self::Field => "ev_field",
            Self::Function => "ev_function",
            Self::Pointer => "ev_pointer",
        }
    }

    /// Whether QuakeC source can declare a definition of this type.
    ///
    /// Implements PROGS-16.4: every type but `ev_pointer`, whose values exist only at run
    /// time.
    #[must_use]
    pub const fn is_declarable(self) -> bool {
        match self {
            Self::Pointer => false,
            Self::Void
            | Self::String
            | Self::Float
            | Self::Vector
            | Self::Entity
            | Self::Field
            | Self::Function => true,
        }
    }
}

/// A definition's type number as a file stores it, with `DEF_SAVEGLOBAL` already removed.
///
/// Implements PROGS-16.3: a number above 7 is kept, not rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DefType {
    /// One of the eight vanilla types.
    Known(Etype),
    /// A number id's engine does not know; it prints such a value as `bad type <n>`.
    Unknown(u16),
}

/// The type number of `ev_variant`, from `etype_t` in `engine/qclib/progslib.h`.
const EV_VARIANT: u16 = 13;
/// The type number of `ev_boolean`, from `etype_t` in `engine/qclib/progslib.h`.
const EV_BOOLEAN: u16 = 19;

impl DefType {
    /// Classifies a type number (PROGS-16.1, PROGS-16.3).
    #[must_use]
    pub const fn from_number(number: u16) -> Self {
        match Etype::from_number(number) {
            Some(etype) => Self::Known(etype),
            None => Self::Unknown(number),
        }
    }

    /// The type number, unchanged from the one classified.
    #[must_use]
    pub const fn number(self) -> u16 {
        match self {
            Self::Known(etype) => etype.number(),
            Self::Unknown(number) => number,
        }
    }

    /// Slots a value of this type takes, FTE's `type_size` (FTEVM-24.12). A type whose size the table
    /// does not have, a structure's among them, takes none.
    #[must_use]
    pub const fn slot_count(self) -> usize {
        match self {
            Self::Known(etype) => etype.slot_count(),
            Self::Unknown(number) => match number {
                EV_INTEGER | EV_UINT | EV_BOOLEAN => 1,
                EV_INT64 | EV_UINT64 | EV_DOUBLE => 2,
                EV_VARIANT => PROGS_VECTOR_SLOTS,
                _ => 0,
            },
        }
    }

    /// The vanilla type, if the number names one.
    #[must_use]
    pub const fn etype(self) -> Option<Etype> {
        match self {
            Self::Known(etype) => Some(etype),
            Self::Unknown(_) => None,
        }
    }
}
