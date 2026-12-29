// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_ParseDefs

//! A function's parameters: the globals they take, the slots a call passes them in, and the sizes
//! the function's record gives them.

use qc_diag::Span;
use qc_sema::order;
use qc_sema::order::Declarator;
use qc_types::Etype;

use super::abort::{Abort, At, Lowered};
use super::{Compiler, VECTOR_WORDS};
use crate::Internal;
use crate::program::{OFS_PARM0, ValueType};

impl Compiler<'_> {
    /// The parameters of a body, made at the next globals in order (QC-13.11, QC-13.5): the
    /// names id's qcc gives them from the defining declaration's type, or after the name of
    /// FTEQCC's C-style definition `float f(float x) { ... }` (FTE-17.1).
    pub(super) fn parameters(&mut self, declarator: &Declarator, span: Span) -> Lowered<()> {
        let Some(names) = &declarator.params else {
            // FTEF-7.5: a definition of a typedef'd function type has the typedef's
            // parameters, which the semantic model declared for it.
            let function = self
                .body
                .scope
                .filter(|&scope| {
                    self.index
                        .def(scope)
                        .is_some_and(|def| self.index.function_type(&def.ty).is_some())
                })
                .ok_or(Internal::Unlowered)
                .at(span)?;
            for id in self.index.params(function) {
                self.program.get_def(self.index, id).at(span)?;
            }
            return Ok(());
        };
        for param in names {
            match param {
                order::Param::Named(name) => {
                    self.declare(name)?;
                }
                // FTEF-19.93, GMQ-23.3: an unnamed parameter the model declared takes its words.
                order::Param::Unnamed(span) => {
                    if let Some(id) = self.names.def(self.file, *span, self.body.scope) {
                        self.program.get_def(self.index, id).at(*span)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// The global of parameter slot `u`: `OFS_PARM0 + 3 * u` for the first eight, after them
    /// FTEQCC's `$parmN` global, made the first time it is needed (FTE-18.6).
    pub(super) fn parameter_slot(&mut self, u: usize, span: Span) -> Lowered<u32> {
        if u < RECORD_PARMS {
            return parm_slot(u).at(span);
        }
        if let Some(&slot) = self.extra_parms.get(&u) {
            return Ok(slot);
        }
        let made = self
            .program
            .generated(
                &format!("$parm{u}"),
                ValueType::simple(Etype::Vector),
                VECTOR_WORDS,
            )
            .at(span)?;
        let slot = self.program.def(made).at(span)?.ofs;
        self.extra_parms.insert(u, slot);
        Ok(slot)
    }

    /// FTEF-32.35: the float global `__va_count`, made the first time a body names it
    /// (`QCC_PR_GetSRef(type_float, "__va_count", NULL, true, 0, 0)`).
    pub(super) fn va_count(&mut self, span: Span) -> Lowered<u32> {
        if let Some(slot) = self.va_count {
            return Ok(slot);
        }
        let made = self
            .program
            .generated("__va_count", ValueType::simple(Etype::Float), 1)
            .at(span)?;
        let slot = self.program.def(made).at(span)?.ofs;
        self.va_count = Some(slot);
        Ok(slot)
    }

    /// The sizes a function's record gives its parameters and the slots they take:
    /// `funcs[i].parm_size[p++] = size;`, each parameter's own words (FTEF-19.81), and for one
    /// of more than a vector's a slot for each three, `for (; size > 3 && p < MAX_PARMS; size
    /// -= 3) funcs[i].parm_size[p++] = 3;` (FTEF-32.25).
    pub(super) fn parameter_sizes(
        &self,
        function_type: &qc_sema::FunctionType,
        span: Span,
    ) -> Lowered<([u8; RECORD_PARMS], i32)> {
        let mut parm_size = [0_u8; RECORD_PARMS];
        let mut slots = parm_size.iter_mut();
        let mut taken: i32 = 0;
        for param in &function_type.params {
            let mut words = (ValueType::Of(param.clone())).type_words(self.index);
            while words > VECTOR_WORDS {
                let Some(size) = slots.next() else {
                    break;
                };
                *size = VECTOR_SLOT;
                words = words.saturating_sub(VECTOR_WORDS);
                taken = taken.saturating_add(1);
            }
            if let Some(size) = slots.next() {
                *size = u8::try_from(words).map_err(|_| Abort::new(Internal::TooLarge, span))?;
                taken = taken.saturating_add(1);
            }
        }
        Ok((parm_size, taken))
    }
}

/// The parameters a function's record holds a size for, `MAX_PARMS`.
pub(super) const RECORD_PARMS: usize = 8;

/// The words of one parameter slot, as a function's record holds a parameter's size.
const VECTOR_SLOT: u8 = 3;

/// Parameter slot `i`'s global offset, `OFS_PARM0 + 3 * i` (QC-18.3). A ninth argument's slot
/// is past the eight, as id's `qcc` writes `def_parms[8]`; its call is refused (QC-18.2).
fn parm_slot(i: usize) -> Option<u32> {
    u32::try_from(i)
        .ok()?
        .checked_mul(VECTOR_WORDS)?
        .checked_add(OFS_PARM0)
}
