// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/execloop.h

//! What a statement reads from its operands and writes to them.

use qc_types::Slot;

use super::FteRun;
use crate::error::{Divergence, RunError};

/// Bytes in a slot.
const SLOT_BYTES: i64 = 4;

/// The components of a vector, in the order the C reads and writes them.
pub(super) const COMPONENTS: [i32; 3] = [0, 1, 2];

/// A value of one or two slots, a member of `eval_t` that is a number (FTEVM-3.7).
pub(super) trait Value: Copy {
    /// The slots it takes, 1 or 2.
    const SLOTS: usize;

    /// The value in `slots`, the low half first; the second is not read of a value of one.
    fn from_slots(slots: [Slot; 2]) -> Self;

    /// The slots it is stored as.
    fn into_slots(self) -> [Slot; 2];
}

impl Value for i32 {
    const SLOTS: usize = 1;

    fn from_slots([slot, _]: [Slot; 2]) -> Self {
        slot.as_i32()
    }

    fn into_slots(self) -> [Slot; 2] {
        [Slot::from_i32(self), Slot::ZERO]
    }
}

impl Value for u32 {
    const SLOTS: usize = 1;

    fn from_slots([slot, _]: [Slot; 2]) -> Self {
        slot.bits()
    }

    fn into_slots(self) -> [Slot; 2] {
        [Slot::from_bits(self), Slot::ZERO]
    }
}

impl Value for f32 {
    const SLOTS: usize = 1;

    fn from_slots([slot, _]: [Slot; 2]) -> Self {
        slot.as_f32()
    }

    fn into_slots(self) -> [Slot; 2] {
        [Slot::from_f32(self), Slot::ZERO]
    }
}

impl Value for u64 {
    const SLOTS: usize = 2;

    fn from_slots([low, high]: [Slot; 2]) -> Self {
        let ([a, b, c, d], [e, f, g, h]) = (low.to_le_bytes(), high.to_le_bytes());
        Self::from_le_bytes([a, b, c, d, e, f, g, h])
    }

    fn into_slots(self) -> [Slot; 2] {
        let [a, b, c, d, e, f, g, h] = self.to_le_bytes();
        [
            Slot::from_le_bytes([a, b, c, d]),
            Slot::from_le_bytes([e, f, g, h]),
        ]
    }
}

impl Value for i64 {
    const SLOTS: usize = 2;

    fn from_slots(slots: [Slot; 2]) -> Self {
        u64::from_slots(slots).cast_signed()
    }

    fn into_slots(self) -> [Slot; 2] {
        self.cast_unsigned().into_slots()
    }
}

impl Value for f64 {
    const SLOTS: usize = 2;

    fn from_slots(slots: [Slot; 2]) -> Self {
        Self::from_bits(u64::from_slots(slots))
    }

    fn into_slots(self) -> [Slot; 2] {
        self.to_bits().into_slots()
    }
}

impl FteRun<'_, '_> {
    /// `glob[slot]`.
    pub(super) fn slot(&self, slot: i32) -> Result<Slot, RunError> {
        match usize::try_from(slot)
            .ok()
            .and_then(|index| self.machine.globals.get(index))
        {
            Some(value) => Ok(*value),
            None => Ok(self.word(self.slot_address(slot)?)),
        }
    }

    /// `glob[slot] = value`.
    pub(super) fn set_slot(&mut self, slot: i32, value: Slot) -> Result<(), RunError> {
        match usize::try_from(slot)
            .ok()
            .and_then(|index| self.machine.globals.get_mut(index))
        {
            Some(cell) => *cell = value,
            None => {
                let address = self.slot_address(slot)?;
                self.set_word(address, value);
            }
        }
        Ok(())
    }

    /// The address of `glob[slot]` when `slot` is past the globals or before them: the memory
    /// there is the program's as well (FTEVM-3.8), and an error where there is none.
    #[cold]
    fn slot_address(&self, slot: i32) -> Result<u32, RunError> {
        let address = i64::from(slot)
            .saturating_mul(SLOT_BYTES)
            .saturating_add(i64::from(self.memory.globals()));
        u32::try_from(address)
            .ok()
            .filter(|address| *address < self.used())
            .ok_or_else(|| self.divergence(Divergence::GlobalOutOfRange { slot }))
    }

    /// The value in the slots from `slot`.
    pub(super) fn read<V: Value>(&self, slot: i32) -> Result<V, RunError> {
        let low = self.slot(slot)?;
        let high = if V::SLOTS == 1 {
            Slot::ZERO
        } else {
            self.slot(slot.wrapping_add(1))?
        };
        Ok(V::from_slots([low, high]))
    }

    /// Stores `value` in the slots from `slot`.
    pub(super) fn write<V: Value>(&mut self, slot: i32, value: V) -> Result<(), RunError> {
        let [low, high] = value.into_slots();
        self.set_slot(slot, low)?;
        if V::SLOTS == 1 {
            Ok(())
        } else {
            self.set_slot(slot.wrapping_add(1), high)
        }
    }

    /// Writes the vector `component` gives to the slots from `to`: one component read and
    /// written at a time, as the C does, so an operand that overlaps the result changes on the
    /// way (FTEVM-3.9).
    pub(super) fn vector(
        &mut self,
        to: i32,
        component: impl Fn(&Self, i32) -> Result<f32, RunError>,
    ) -> Result<(), RunError> {
        for i in COMPONENTS {
            let value = component(self, i)?;
            self.write(to.wrapping_add(i), value)?;
        }
        Ok(())
    }

    /// Copies the three slots from `from` to those from `to`, one at a time.
    pub(super) fn copy_vector(&mut self, from: i32, to: i32) -> Result<(), RunError> {
        for i in COMPONENTS {
            let value = self.slot(from.wrapping_add(i))?;
            self.set_slot(to.wrapping_add(i), value)?;
        }
        Ok(())
    }

    /// Component `i` of the vector in the slots from `slot`.
    pub(super) fn component(&self, slot: i32, i: i32) -> Result<f32, RunError> {
        self.read(slot.wrapping_add(i))
    }

    /// The vector in the slots from `slot`.
    pub(super) fn read_vector(&self, slot: i32) -> Result<[f32; 3], RunError> {
        let [x, y, z] = COMPONENTS.map(|i| self.component(slot, i));
        Ok([x?, y?, z?])
    }
}
