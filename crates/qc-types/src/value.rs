// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/progs.h, eval_t

//! A value of one type, read from slots and written to them.

use super::PROGS_VECTOR_SLOTS;
use super::etype::Etype;
use super::reference::{EntityRef, FieldRef, FunctionRef, PointerRef, StringRef};
use super::slot::Slot;

/// A typed QC value.
///
/// Implements PROGS-17: each variant is laid out in [`Etype::slot_count`] slots as that
/// statement says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    /// `ev_void`: nothing.
    Void,
    /// `ev_string`.
    String(StringRef),
    /// `ev_float`.
    Float(f32),
    /// `ev_vector`: x, y, z.
    Vector([f32; PROGS_VECTOR_SLOTS]),
    /// `ev_entity`.
    Entity(EntityRef),
    /// `ev_field`.
    Field(FieldRef),
    /// `ev_function`.
    Function(FunctionRef),
    /// `ev_pointer`.
    Pointer(PointerRef),
}

/// Too few slots to hold a value of the type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooFewSlots {
    /// The type being read or written.
    pub etype: Etype,
    /// Slots the type needs.
    pub needed: usize,
    /// Slots there were.
    pub found: usize,
}

impl core::fmt::Display for TooFewSlots {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{} needs {} slots, found {}",
            self.etype.name(),
            self.needed,
            self.found
        )
    }
}

impl core::error::Error for TooFewSlots {}

impl Value {
    /// The value's type.
    #[must_use]
    pub const fn etype(&self) -> Etype {
        match self {
            Self::Void => Etype::Void,
            Self::String(_) => Etype::String,
            Self::Float(_) => Etype::Float,
            Self::Vector(_) => Etype::Vector,
            Self::Entity(_) => Etype::Entity,
            Self::Field(_) => Etype::Field,
            Self::Function(_) => Etype::Function,
            Self::Pointer(_) => Etype::Pointer,
        }
    }

    /// Reads a value of type `etype` from the start of `slots`, reinterpreting the bits as
    /// id's `eval_t` does (PROGS-17.1 to PROGS-17.7).
    ///
    /// # Errors
    ///
    /// [`TooFewSlots`] when `slots` is shorter than [`Etype::slot_count`].
    pub fn read(etype: Etype, slots: &[Slot]) -> Result<Self, TooFewSlots> {
        let needed = etype.slot_count();
        let too_few = TooFewSlots {
            etype,
            needed,
            found: slots.len(),
        };
        let cells = slots.get(..needed).ok_or(too_few)?;
        let first = cells.first().copied().ok_or(too_few)?;
        Ok(match etype {
            Etype::Void => Self::Void,
            Etype::String => Self::String(StringRef(first.as_i32())),
            Etype::Float => Self::Float(first.as_f32()),
            Etype::Vector => match cells {
                [x, y, z] => Self::Vector([x.as_f32(), y.as_f32(), z.as_f32()]),
                _ => return Err(too_few),
            },
            Etype::Entity => Self::Entity(EntityRef(first.as_i32())),
            Etype::Field => Self::Field(FieldRef(first.as_i32())),
            Etype::Function => Self::Function(FunctionRef(first.as_i32())),
            Etype::Pointer => Self::Pointer(PointerRef(first.as_i32())),
        })
    }

    /// Writes the value to the start of `slots`, the inverse of [`Value::read`].
    ///
    /// A void value holds nothing (PROGS-16.1), so writing one leaves its slot unchanged.
    ///
    /// # Errors
    ///
    /// [`TooFewSlots`] when `slots` is shorter than [`Etype::slot_count`]; nothing is written.
    pub fn write(&self, slots: &mut [Slot]) -> Result<(), TooFewSlots> {
        let etype = self.etype();
        let needed = etype.slot_count();
        let too_few = TooFewSlots {
            etype,
            needed,
            found: slots.len(),
        };
        let cells = slots.get_mut(..needed).ok_or(too_few)?;
        let bits = match *self {
            Self::Void => return Ok(()),
            Self::Vector([x, y, z]) => {
                return match cells {
                    [cx, cy, cz] => {
                        *cx = Slot::from_f32(x);
                        *cy = Slot::from_f32(y);
                        *cz = Slot::from_f32(z);
                        Ok(())
                    }
                    _ => Err(too_few),
                };
            }
            Self::Float(value) => Slot::from_f32(value),
            Self::String(StringRef(value))
            | Self::Entity(EntityRef(value))
            | Self::Field(FieldRef(value))
            | Self::Function(FunctionRef(value))
            | Self::Pointer(PointerRef(value)) => Slot::from_i32(value),
        };
        let first = cells.first_mut().ok_or(too_few)?;
        *first = bits;
        Ok(())
    }
}
