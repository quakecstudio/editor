// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_ExecuteCode16, PR_ExecuteCode32

//! Arrays of globals, and the memory a function pushes (FTEVM-13).

use qc_edict::FTE_LOCALSTACK_SIZE;
use qc_types::PROGS_VECTOR_SLOTS;

use super::FteRun;
use super::fault::{Access, FteFault};
use super::operand::GlobalSlot;
use super::program::FteStatement;
use crate::convert::float_to_int;
use crate::error::RunError;

/// Bytes in a slot, `sizeof(float)`.
const SLOT_BYTES: i32 = 4;

/// Slots from one vector of an array to the next.
const VECTOR_STRIDE: i32 = 3;

/// What an element of an array is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Element {
    /// One slot.
    Slot,
    /// Two slots, a 64-bit number.
    Long,
    /// Three slots.
    Vector,
}

impl Element {
    /// The slots it takes.
    pub(super) const fn slots(self) -> usize {
        match self {
            Self::Slot => 1,
            Self::Long => 2,
            Self::Vector => PROGS_VECTOR_SLOTS,
        }
    }
}

impl FteRun<'_, '_> {
    /// `pointer + slots*4`, which `OP_ADD_PIW` gives and `OP_GLOBALADDRESS` for a global
    /// (FTEVM-13.1, FTEVM-13.2).
    pub(super) const fn slots_past(pointer: i32, slots: i32) -> i32 {
        pointer.wrapping_add(slots.wrapping_mul(SLOT_BYTES))
    }

    /// `OP_GLOBALADDRESS` (FTEVM-13.1): the address of the global `slots` slots past `slot`.
    pub(super) fn global_address(&self, slot: GlobalSlot, slots: i32) -> i32 {
        let globals = self.memory.globals();
        let address = self.machine.slot_address(globals, slot);
        Self::slots_past(i32::try_from(address).unwrap_or(0), slots)
    }

    /// Whether an element at global `slot` is one of the globals of the program that runs.
    fn holds(&self, slot: GlobalSlot, element: Element) -> bool {
        let (first, numglobals) = self.machine.own_globals();
        // `(globals_bytes>>2)-1u` for two slots and `-2u` for three.
        let end = numglobals.saturating_add(1).saturating_sub(element.slots());
        usize::try_from(slot.past(first.wrapping_neg()).number()).is_ok_and(|slot| slot < end)
    }

    /// Copies the element at global `from` to `to`: 64 bits read whole, a vector one component
    /// at a time.
    fn copy_element(
        &mut self,
        from: GlobalSlot,
        to: GlobalSlot,
        element: Element,
    ) -> Result<(), RunError> {
        match element {
            Element::Slot => {
                let value = self.slot(from)?;
                self.set_slot(to, value)
            }
            Element::Long => {
                let value: u64 = self.read(from)?;
                self.write(to, value)
            }
            Element::Vector => self.copy_vector(from, to),
        }
    }

    /// `OP_LOADA_*` (FTEVM-13.3): the global `b` slots past operand a.
    pub(super) fn load_array(
        &mut self,
        st: &FteStatement,
        element: Element,
    ) -> Result<(), RunError> {
        let index: i32 = self.read(st.b)?;
        let from = st.a.past(index);
        if !self.holds(from, element) {
            return Err(self.fault(FteFault::ArrayRead {
                function: self.function_name(),
                index,
            }));
        }
        self.copy_element(from, st.c, element)
    }

    /// The global that the whole number in operand `operand` names, for `OP_GLOAD_*` and
    /// `OP_GSTOREP_*`.
    fn indexed(
        &self,
        operand: GlobalSlot,
        element: Element,
        access: Access,
    ) -> Result<GlobalSlot, RunError> {
        let named: i32 = self.read(operand)?;
        let slot = self.machine.own_slot(GlobalSlot::new(named));
        if self.holds(slot, element) {
            Ok(slot)
        } else {
            Err(self.fault(FteFault::IndexedGlobal {
                access,
                function: self.function_name(),
                slot: named,
                numglobals: self.machine.own_globals().1,
            }))
        }
    }

    /// `OP_GLOAD_*` (FTEVM-13.4): the global whose number is in a.
    pub(super) fn load_global(
        &mut self,
        st: &FteStatement,
        element: Element,
    ) -> Result<(), RunError> {
        let from = self.indexed(st.a, element, Access::Read)?;
        self.copy_element(from, st.c, element)
    }

    /// `OP_GSTOREP_*` (FTEVM-13.5): a in the global whose number is in b.
    pub(super) fn store_global(
        &mut self,
        st: &FteStatement,
        element: Element,
    ) -> Result<(), RunError> {
        let to = self.indexed(st.b, element, Access::Write)?;
        self.copy_element(st.a, to, element)
    }

    /// `OP_FETCH_GBL_*` (FTEVM-13.6): element `(int)b` of the array at a, whose last index is in
    /// the global before it.
    pub(super) fn fetch_global(
        &mut self,
        st: &FteStatement,
        element: Element,
    ) -> Result<(), RunError> {
        let index = float_to_int(self.read(st.b)?);
        let last: i32 = self.read(st.a.past(-1))?;
        if index.cast_unsigned() > last.cast_unsigned() {
            return Err(self.fault(FteFault::ArrayIndex {
                array: self.global_name(st.a),
                index,
                last: (element != Element::Vector).then_some(last),
            }));
        }
        let stride = if element == Element::Vector {
            VECTOR_STRIDE
        } else {
            1
        };
        let from = st.a.past(index.wrapping_mul(stride));
        self.copy_element(from, st.c, element)
    }

    /// `OP_BOUNDCHECK` (FTEVM-13.8): the program ends unless the whole number in a is from c up
    /// to b, the operands themselves.
    pub(super) fn bound_check(&mut self, st: &FteStatement) -> Result<(), RunError> {
        let value: i32 = self.read(st.a)?;
        let (least, end) = (st.c.number().cast_unsigned(), st.b.number().cast_unsigned());
        if (least..end).contains(&value.cast_unsigned()) {
            Ok(())
        } else {
            Err(self.fault(FteFault::BoundCheck { value, least, end }))
        }
    }

    /// `OP_PUSH` (FTEVM-13.9): the address of the next free words of the local stack, and a
    /// more of them taken until the function returns.
    pub(super) fn push(&mut self, st: &FteStatement) -> Result<(), RunError> {
        let parents = i32::try_from(self.machine.localstack_used).unwrap_or(i32::MAX);
        let pushed = self.machine.fte.as_ref().map_or(0, |fte| fte.spushed);
        let address = Self::slots_past(
            self.memory.localstack().cast_signed(),
            parents.wrapping_add(pushed),
        );
        self.write(st.c, address)?;
        // The C reads a after it has written c.
        let words: i32 = self.read(st.a)?;
        let pushed = pushed.wrapping_add(words);
        let full = pushed.wrapping_add(parents) >= FTE_LOCALSTACK_SIZE.cast_signed();
        if let Some(fte) = &mut self.machine.fte {
            fte.spushed = if full { 0 } else { pushed };
        }
        if full {
            return Err(self.fault(FteFault::Pushed { pushed, parents }));
        }
        Ok(())
    }
}
