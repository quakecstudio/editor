// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_exec.c, PR_ExecuteCode16, PR_ExecuteCode32

//! Entity fields: `OP_LOAD_*`, `OP_STOREF_*` and `OP_ADDRESS` (FTEVM-10).

use qc_edict::{EdictNumber, Protection};
use qc_types::Slot;

use super::FteRun;
use super::arrays::Element;
use super::operand::COMPONENTS;
use super::program::FteStatement;
use crate::error::RunError;
use crate::exec::ServerState;
use crate::machine::Machine;

/// `~0`, the pointer `OP_ADDRESS` gives to a field that may not be written (FTEVM-10.5).
const NO_POINTER: i32 = -1;

impl Machine {
    /// `wedict_t.readonly`: whether no statement and no builtin may write to entity `number`. That is
    /// what the program last said of it (FTEBI-15.8), and without that it is so for the world once
    /// the map's entities have spawned (FTEVM-10.4).
    #[must_use]
    pub fn is_protected(&self, number: EdictNumber, server: ServerState) -> bool {
        match self.edicts.protection(number) {
            Some(Protection::ReadOnly) => true,
            Some(Protection::Open) => false,
            None => number == EdictNumber::WORLD && server == ServerState::Active,
        }
    }
}

impl FteRun<'_, '_> {
    /// The entity whose number is `value`, when it is less than `num_edicts` (FTEVM-10.1).
    fn entity(&self, value: i32) -> Option<EdictNumber> {
        EdictNumber::from_i32(value)
            .filter(|number| number.index() < self.machine.edicts.num_edicts())
    }

    /// The field slot `value` when an element there starts inside an entity's fields and, for a
    /// load, ends there: `slots` is how many must be inside.
    fn field_slot(&self, value: i32, slots: usize) -> Option<usize> {
        let field = usize::try_from(value).ok()?;
        let end = field.checked_add(slots)?;
        (end <= self.machine.edicts.layout().entityfields()).then_some(field)
    }

    /// The address of field slot `field` of entity `number`; the C computes it with no check.
    fn field_address(&self, number: EdictNumber, field: i32) -> i32 {
        let fields = self.memory.fields(number).unwrap_or_default();
        Self::slots_past(fields.cast_signed(), field)
    }

    /// Whether `number` may not be written to (FTEVM-10.4). The program is warned.
    fn is_read_only(&mut self, st: &FteStatement, number: EdictNumber) -> Result<bool, RunError> {
        if !self.machine.is_protected(number, self.server) {
            return Ok(false);
        }
        let field: i32 = self.read(st.b)?;
        let named = |s_name: Option<i32>| s_name.map_or_else(|| "??".to_owned(), |s| self.name(s));
        let entity = u32::try_from(st.a.number())
            .ok()
            .and_then(|ofs| self.progs.ed_global_at_ofs(ofs))
            .map(|def| def.s_name);
        let field = u32::try_from(field)
            .ok()
            .and_then(|ofs| self.progs.ed_field_at_ofs(ofs))
            .map(|def| def.s_name);
        let warning = format!(
            "assignment to read-only entity {number} in {} ({}.{})\n",
            self.function_name(),
            named(entity),
            named(field)
        );
        self.warn(&warning);
        Ok(true)
    }

    /// `OP_STOREF_*` (FTEVM-10.3): c in field b of entity a, with no pointer between.
    pub(super) fn store_field(
        &mut self,
        st: &FteStatement,
        element: Element,
    ) -> Result<(), RunError> {
        let Some(number) = self.entity(self.read(st.a)?) else {
            let warning = format!(
                "OP_STOREF_? references invalid entity in {}\n",
                self.function_name()
            );
            self.warn(&warning);
            return Ok(());
        };
        if self.is_read_only(st, number)? {
            return Ok(());
        }
        let field: i32 = self.read(st.b)?;
        // Only the first slot is checked, "lazy size check": the rest go where the memory does.
        if self.field_slot(field, 1).is_none() {
            self.warn_field("OP_STOREF_?", field);
            return Ok(());
        }
        let address = self.field_address(number, field).cast_unsigned();
        match element {
            Element::Slot => {
                let value = self.slot(st.c)?;
                self.set_word(address, value);
            }
            Element::Long => {
                let value: u64 = self.read(st.c)?;
                self.set_bytes(address, &value.to_le_bytes());
            }
            Element::Vector => {
                for (i, at) in COMPONENTS
                    .into_iter()
                    .zip((address..).step_by(size_of::<Slot>()))
                {
                    let value = self.slot(st.c.past(i))?;
                    self.set_word(at, value);
                }
            }
        }
        Ok(())
    }

    /// `OP_ADDRESS` (FTEVM-10.5): the address of field b of entity a.
    pub(super) fn field_pointer(&mut self, st: &FteStatement) -> Result<(), RunError> {
        let Some(number) = self.entity(self.read(st.a)?) else {
            let warning = format!(
                "OP_ADDRESS references invalid entity in {}\n",
                self.function_name()
            );
            self.warn(&warning);
            return Ok(());
        };
        if self.is_read_only(st, number)? {
            return self.write(st.c, NO_POINTER);
        }
        let address = self.field_address(number, self.read(st.b)?);
        self.write(st.c, address)
    }

    /// `OP_LOAD_*` (FTEVM-10.2): field b of entity a.
    pub(super) fn load_field(
        &mut self,
        st: &FteStatement,
        element: Element,
    ) -> Result<(), RunError> {
        let entity: i32 = self.read(st.a)?;
        let Some(number) = self.entity(entity) else {
            // A 64-bit number's opcode names itself, and clears, as a vector's does.
            let (name, cleared) = match element {
                Element::Slot => ("OP_LOAD", &COMPONENTS[..1]),
                Element::Long | Element::Vector => ("OP_LOAD_V", &COMPONENTS[..]),
            };
            let warning = format!(
                "{name} references invalid entity {entity} in {}\n",
                self.function_name()
            );
            self.warn(&warning);
            for i in cleared {
                self.set_slot(st.c.past(*i), Slot::ZERO)?;
            }
            return Ok(());
        };
        let field: i32 = self.read(st.b)?;
        let Some(slot) = self.field_slot(field, element.slots()) else {
            self.warn_field("OP_LOAD", field);
            return self.set_slot(st.c, Slot::ZERO);
        };
        let at = |run: &Self, i: usize| {
            run.machine
                .edicts
                .field(number, slot.saturating_add(i))
                .unwrap_or(Slot::ZERO)
        };
        match element {
            Element::Slot => self.set_slot(st.c, at(self, 0)),
            Element::Long | Element::Vector => {
                for (i, offset) in (0..element.slots()).zip(0..) {
                    let value = at(self, i);
                    self.set_slot(st.c.past(offset), value)?;
                }
                Ok(())
            }
        }
    }

    /// The warning for a field that no entity has.
    fn warn_field(&mut self, opcode: &str, field: i32) {
        let warning = format!(
            "{opcode} references invalid field {field} in {}\n",
            self.function_name()
        );
        self.warn(&warning);
    }
}
