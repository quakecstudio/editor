// SPDX-License-Identifier: GPL-3.0-or-later

//! The calls that a function makes, and what it passes to each.

use qc_codegen::ir::{BodyStatement, Name};
use qc_progs::Op;

/// A call a body makes, with what each parameter slot holds when it is made (QC-18.3).
pub(super) struct Call {
    /// The function called.
    pub(super) callee: Option<Name>,
    /// What each slot holds, by its number; none for a slot nothing was put in since the
    /// call before.
    pub(super) arguments: Vec<Option<Name>>,
}

impl Call {
    /// Every call of `code`, in order. A slot is filled in one of three ways: a store into
    /// it, a statement that makes its value straight in it, which is then
    /// [`Name::Made`] of that statement, as FTEQCC's `LOAD_S self, target, parm2` is, or the
    /// call's own operands, the first two arguments of `CALL1H` to `CALL8H` (FTEF-32.19).
    pub(super) fn all(code: &[BodyStatement]) -> Vec<Self> {
        let mut slots: Vec<Option<Name>> = Vec::new();
        let put = |slots: &mut Vec<Option<Name>>, slot: usize, name: Option<Name>| {
            if slots.len() <= slot {
                slots.resize(slot.saturating_add(1), None);
            }
            if let Some(held) = slots.get_mut(slot) {
                *held = name;
            }
        };
        let mut calls = Vec::new();
        for (at, statement) in code.iter().enumerate() {
            if is_call(statement.op) {
                for (slot, name) in statement.operand_arguments() {
                    put(&mut slots, slot, name);
                }
                calls.push(Self {
                    callee: statement.a,
                    arguments: std::mem::take(&mut slots),
                });
            } else if let Some(Name::Parameter(slot)) = statement.b
                && statement.op.is_vanilla_store()
            {
                put(&mut slots, usize::from(slot), statement.a);
            } else if let Some(Name::Parameter(slot)) = statement.c {
                let made = u32::try_from(at).ok().map(Name::Made);
                put(&mut slots, usize::from(slot), made);
            }
        }
        calls
    }

    /// What argument `number` is, the first 0.
    pub(super) fn argument(&self, number: usize) -> Option<Name> {
        self.arguments.get(number).copied().flatten()
    }
}

/// Whether `op` calls a function.
pub(super) fn is_call(op: Op) -> bool {
    op.call().is_some()
}
