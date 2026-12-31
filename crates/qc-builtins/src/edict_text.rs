// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, ED_Print, ED_PrintEdicts, PR_ValueString

//! An edict as the engine prints it on the console (PHYS-13.7).
//!
//! The commands `edict` and `edicts` print it, and so do the builtins `eprint`, `coredump`, `error`
//! and `objerror` (BUILTIN-16).

use std::borrow::Cow;

use qc_edict::EdictNumber;
use qc_progs::Progs;
use qc_types::{DefType, EntityRef, Etype, Number, Slot, ValueType};
use qc_vm::Machine;

use crate::engine_state::EngineStrings;

/// `ED_Print`'s column for a field's value (PHYS-13.7).
const NAME_COLUMN: usize = 15;

/// What the values of a program's edicts are read from.
#[derive(Clone, Copy, Debug)]
pub struct EdictPrinter<'a> {
    /// The machine that has the edicts.
    pub machine: &'a Machine,
    /// Its program.
    pub progs: &'a Progs<'a>,
    /// The strings that the engine made.
    pub strings: &'a EngineStrings,
}

impl EdictPrinter<'_> {
    /// `ED_PrintEdicts`: how many edicts there are, then each one.
    #[must_use]
    pub fn edicts(&self) -> Vec<u8> {
        let count = self.machine.edicts().num_edicts();
        let mut text = format!("{count} entities\n").into_bytes();
        for n in 0..count {
            text.extend(self.edict(EdictNumber::new(n)));
        }
        text
    }

    /// `ED_Print`: `FREE`, or the edict's number and each field whose slots are not all zero, its
    /// name padded to 15 and its `PR_ValueString`.
    #[must_use]
    pub fn edict(&self, number: EdictNumber) -> Vec<u8> {
        let edicts = self.machine.edicts();
        if number.index() >= edicts.num_edicts() || edicts.is_free(number) != Some(false) {
            return b"FREE\n".to_vec();
        }
        let mut text = format!("\nEDICT {}:\n", number.index()).into_bytes();
        for def in self.progs.field_defs().iter().skip(1) {
            let Some(name) = self.progs.string(def.s_name) else {
                continue;
            };
            // "skip _x, _y, _z vars": any name whose second last byte is `_`.
            if name.iter().rev().nth(1) == Some(&b'_') {
                continue;
            }
            let kind = self.value_type(def.def_type());
            let first = usize::try_from(def.ofs).unwrap_or(usize::MAX);
            let slots: Vec<Slot> = (0..kind.slot_count())
                .map(|slot| edicts.field(number, first.saturating_add(slot)))
                .map(|slot| slot.unwrap_or(Slot::ZERO))
                .collect();
            if slots.iter().all(|slot| *slot == Slot::ZERO) {
                continue;
            }
            text.extend_from_slice(name);
            let gap = NAME_COLUMN.saturating_sub(name.len());
            text.extend(core::iter::repeat_n(b' ', gap));
            text.extend(self.value(kind, &slots));
            text.push(b'\n');
        }
        text
    }

    /// What the program's engine takes a value of type `def` for: id's knows no type past its eight,
    /// and FTE's knows its number types (FTEVM-19.1).
    #[must_use]
    pub fn value_type(&self, def: DefType) -> ValueType {
        let is_fte = self.machine.edicts().layout().profile().runs_fte_vm();
        match def {
            DefType::Unknown(number) if !is_fte => ValueType::Other(number),
            DefType::Known(_) | DefType::Unknown(_) => def.into(),
        }
    }

    /// The text of the string value `value`: a string-table offset, or an engine string.
    #[must_use]
    pub fn string(&self, value: Slot) -> Option<Vec<u8>> {
        let value = value.as_i32();
        if value >= 0 {
            return self.machine.string(self.progs, value).map(Cow::into_owned);
        }
        self.strings.text(value).map(<[u8]>::to_vec)
    }

    /// `PR_ValueString`: the value that `slots` hold as a `kind`.
    fn value(&self, kind: ValueType, slots: &[Slot]) -> Vec<u8> {
        let first = slots.first().copied().unwrap_or(Slot::ZERO);
        let name_of = |offset: i32| self.progs.string(offset).unwrap_or_default();
        match kind {
            ValueType::Id(Etype::String) => self.string(first).unwrap_or_default(),
            ValueType::Id(Etype::Entity) => {
                let edicts = self.machine.edicts();
                let number = edicts
                    .num_for_edict(EntityRef::from(first))
                    .map_or(0, EdictNumber::index);
                format!("entity {number}").into_bytes()
            }
            ValueType::Id(Etype::Function) => {
                let name = usize::try_from(first.as_i32())
                    .ok()
                    .and_then(|index| self.progs.functions().get(index))
                    .map_or_default(|function| name_of(function.s_name));
                [name, b"()"].concat()
            }
            ValueType::Id(Etype::Field) => {
                let name = u32::try_from(first.as_i32())
                    .ok()
                    .and_then(|ofs| self.progs.ed_field_at_ofs(ofs))
                    .map_or_default(|def| name_of(def.s_name));
                [b".", name].concat()
            }
            ValueType::Id(Etype::Void) => b"void".to_vec(),
            ValueType::Id(Etype::Float) => float_text(first.as_f32()).into_bytes(),
            ValueType::Id(Etype::Vector) => {
                let parts: Vec<String> = slots.iter().map(|s| float_text(s.as_f32())).collect();
                format!("'{}'", parts.join(" ")).into_bytes()
            }
            ValueType::Id(Etype::Pointer) => b"pointer".to_vec(),
            ValueType::Number(kind) => Number::from_slots(kind, slots).to_string().into_bytes(),
            ValueType::Other(raw) => format!("bad type {raw}").into_bytes(),
        }
    }
}

/// C's `%5.1f`, as `PR_ValueString` prints a float.
fn float_text(value: f32) -> String {
    if value.is_nan() {
        return "  nan".to_owned();
    }
    format!("{value:5.1}")
}
