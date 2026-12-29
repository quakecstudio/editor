// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_CollapseStore

//! A value in a global: what holds it, and the store that writes it there in one statement.

use qc_diag::Span;
use qc_types::Etype;

use super::Compiler;
use super::abort::{At, Lowered};
use crate::program::{ValueType, operand};

/// A value an expression leaves: the global it is in and what that global is.
#[derive(Clone, Debug)]
pub(super) struct Value {
    pub(super) ofs: u32,
    pub(super) kind: ValueKind,
}

/// What holds a value, which decides its type.
#[derive(Clone, Debug)]
pub(super) enum ValueKind {
    /// A definition of the list, at its place: its type is the definition's.
    Def(usize),
    /// An operator's temporary, of the type the operator gives (QC-21.5).
    Temp(ValueType),
}

impl Compiler<'_> {
    /// The type of `value` as an operator reads it.
    pub(super) fn type_of(&self, value: &Value) -> ValueType {
        match &value.kind {
            ValueKind::Def(place) => self
                .program
                .def(*place)
                .map_or_else(|| ValueType::simple(Etype::Void), |d| d.ty.clone()),
            ValueKind::Temp(ty) => ty.clone(),
        }
    }

    pub(super) fn def_value(&self, place: usize, span: Span) -> Lowered<Value> {
        let ofs = self.program.def(place).at(span)?.ofs;
        Ok(Value {
            ofs,
            kind: ValueKind::Def(place),
        })
    }

    /// Whether `value` is a definition or a word of one (a local vector's component, a
    /// struct's member), rather than a temporary: FTEQCC's `sym->temp` is false for it.
    fn is_definition_word(&self, value: &Value) -> bool {
        match value.kind {
            ValueKind::Def(_) => true,
            ValueKind::Temp(_) => self.program.defs().iter().any(|def| {
                let words = def
                    .ty
                    .type_words(self.index)
                    .saturating_mul(def.count.unwrap_or(1));
                def.name != "IMMEDIATE"
                    && value.ofs >= def.ofs
                    && value.ofs < def.ofs.saturating_add(words)
            }),
        }
    }

    /// FTE-18.12: `opt_assignments` for a store to the global `to`: a temporary that the
    /// statement before writes is written to `to` by that statement instead; true when it was.
    pub(super) fn fold_into(&mut self, value: &Value, to: u32) -> bool {
        if !self.options.dialect.has_fteqcc_extensions()
            || !matches!(value.kind, ValueKind::Temp(_))
            || self.is_definition_word(value)
        {
            return false;
        }
        let Some(last) = self.program.statements.last_mut() else {
            return false;
        };
        let (Ok(made), Ok(to)) = (operand(value.ofs), operand(to)) else {
            return false;
        };
        if last.c != made {
            return false;
        }
        last.c = to;
        true
    }
}
