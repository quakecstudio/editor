// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/progs.h, EDICT_TO_PROG, PROG_TO_EDICT

//! What a slot of each reference type holds: a string, an entity, a field, a function or a pointer.

use super::PROGS_VECTOR_SLOTS;
use crate::Slot;

/// A string value: a byte offset from the start of the string table, id's `string_t`.
///
/// Implements PROGS-17.2.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct StringRef(pub(super) i32);

impl StringRef {
    /// Offset 0, the empty string.
    pub const EMPTY: Self = Self(0);
}

/// An entity value: a byte offset from the start of the engine's edict array.
///
/// Implements PROGS-17.4: the offset is the entity number times the engine's edict size,
/// id's `EDICT_TO_PROG` and `PROG_TO_EDICT`; it is not the entity number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct EntityRef(pub(super) i32);

impl EntityRef {
    /// Offset 0, the world.
    pub const WORLD: Self = Self(0);

    /// The value of entity `number` in an engine whose edicts are `edict_size` bytes.
    ///
    /// Returns `None` when the offset does not fit an `i32`.
    #[must_use]
    pub const fn from_number(number: i32, edict_size: i32) -> Option<Self> {
        match number.checked_mul(edict_size) {
            Some(offset) => Some(Self(offset)),
            None => None,
        }
    }

    /// The entity number this value names in an engine whose edicts are `edict_size` bytes.
    ///
    /// Returns `None` when `edict_size` is 0 or the offset is not a whole number of edicts,
    /// since such a value names no entity.
    #[must_use]
    pub const fn number(self, edict_size: i32) -> Option<i32> {
        match self.0.checked_rem(edict_size) {
            Some(0) => self.0.checked_div(edict_size),
            Some(_) | None => None,
        }
    }
}

/// A field value: a slot index into an entity's fields.
///
/// Implements PROGS-17.5.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FieldRef(pub(super) i32);

impl FieldRef {
    /// Component `index` of a vector field: `.origin_y` is `.origin` plus 1 (PROGS-17.5).
    ///
    /// Returns `None` for an index of 3 or more, or when the slot index overflows.
    #[must_use]
    pub fn component(self, index: usize) -> Option<Self> {
        if index >= PROGS_VECTOR_SLOTS {
            return None;
        }
        let offset = i32::try_from(index).ok()?;
        self.0.checked_add(offset).map(Self)
    }
}

/// A function value: an index into the functions table, id's `func_t`.
///
/// Implements PROGS-17.6.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FunctionRef(pub(super) i32);

impl FunctionRef {
    /// Index 0, the null function.
    pub const NULL: Self = Self(0);
}

/// A pointer value: a byte offset from the start of the engine's edict array to one field
/// slot of one entity.
///
/// Implements PROGS-17.7.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PointerRef(pub(super) i32);

/// The bits of a reference type, and its conversions to and from the [`Slot`] that holds it:
/// a reference is stored as its 32-bit value, which the VM may reinterpret as any type.
macro_rules! reference_bits {
    ($($name:ident),*) => {$(
        impl $name {
            /// The reference with this 32-bit value.
            #[must_use]
            pub const fn from_bits(bits: i32) -> Self {
                Self(bits)
            }

            /// Its 32-bit value.
            #[must_use]
            pub const fn bits(self) -> i32 {
                self.0
            }
        }

        impl From<$name> for Slot {
            fn from(value: $name) -> Self {
                Self::from_i32(value.0)
            }
        }

        impl From<Slot> for $name {
            fn from(slot: Slot) -> Self {
                Self(slot.as_i32())
            }
        }
    )*};
}

reference_bits!(StringRef, EntityRef, FieldRef, FunctionRef, PointerRef);
