// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseDefs, QCC_PR_ParseImmediateStatements

//! The definitions FTEQCC's reacc syntax makes (FTEF-35.4, FTEF-35.5, FTEF-35.7): each made
//! where it is written, a `var` block's value stored in its words, and `function NAME(...)`'s
//! record. Ported from FTEQCC's behaviour under ADR-0017's clean-port policy.

use qc_diag::Span;
use qc_progs::Function;
use qc_sema::order::{ReaccDef, ReaccFunction};
use qs_bytes::latin1_encode;

use super::Compiler;
use super::abort::{At, Lowered};

impl Compiler<'_> {
    /// Makes the definition reacc item `def` makes, `QCC_PR_GetDef`'s allocation, and the
    /// place it has.
    pub(super) fn reacc_def(&mut self, def: &ReaccDef) -> Lowered<usize> {
        let id = self.declared(&def.name)?;
        self.program.get_def(self.index, id).at(def.name.span)
    }

    /// FTEF-35.7: under `-Fautoproto`, the first pass makes `function NAME(...)`'s definition
    /// and nothing more (`if (autoprototype || dostrip) { ... return; }`).
    pub(super) fn reacc_function_def(&mut self, function: &ReaccFunction) -> Lowered<()> {
        let span = function.span;
        let name = function.name.as_ref().at(span)?;
        let id = self.declared(name)?;
        self.program.get_def(self.index, id).at(name.span).map(drop)
    }

    /// FTEF-35.4: a `var` block's `real` or `vector` with `=`, whose words are its numbers,
    /// `def->symboldata[0]._float = pr_immediate._float` with the definition left uninitialised.
    pub(super) fn reacc_item(&mut self, def: &ReaccDef, span: Span) -> Lowered<()> {
        let place = self.reacc_def(def)?;
        if !def.words.is_empty() {
            let ofs = self.program.def(place).at(span)?.ofs;
            self.program.set_words(ofs, &def.words).at(span)?;
        }
        Ok(())
    }

    /// FTEF-35.7: `TYPE function NAME(...)`'s definition, which holds the number
    /// `numfunctions` has once its record is written, and the record: `#N` a builtin,
    /// `first_statement` `-N`, and `external N` `first_statement` `N`, with no parameters or
    /// locals.
    pub(super) fn reacc_function(&mut self, function: &ReaccFunction) -> Lowered<()> {
        let span = function.span;
        let name = function.name.as_ref().at(span)?;
        let id = self.declared(name)?;
        let place = self.program.get_def(self.index, id).at(name.span)?;
        let number = function.first_statement.at(span)?;
        let first_statement = number.value.at(number.span)?;
        let s_name = self
            .program
            .copy_string(&latin1_encode(&name.text))
            .at(span)?;
        self.program.functions.push(Function {
            first_statement,
            parm_start: 0,
            locals: 0,
            profile: 0,
            s_name,
            s_file: self.s_file,
            numparms: 0,
            parm_size: Default::default(),
        });
        // `def->symboldata[0].function = numfunctions;`, after the record.
        let number = u32::try_from(self.program.functions.len()).ok().at(span)?;
        self.program.initialise_words(place, &[number]).at(span)?;
        Ok(())
    }
}
