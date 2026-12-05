// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_ParseDefs, QCC_PR_ParseImmediateStatements

//! The definitions FTEQCC's reacc syntax makes (FTEF-35.4, FTEF-35.5, FTEF-35.7): each made
//! where it is written, a `var` block's value stored in its words, and `function NAME(...)`'s
//! record. Ported from FTEQCC's behaviour under ADR-0017's clean-port policy.

use qc_lexer::latin1_encode;
use qc_progs::Function;
use qc_syntax::ast::{self, AstNode as _, ReaccLine as _, ReaccNumber};
use qc_syntax::{SyntaxKind, SyntaxNode, SyntaxToken};

use super::{At, Compiler, Lowered};

impl Compiler<'_> {
    /// The name token of the definition reacc item `node` makes, `None` when it makes none.
    fn reacc_name(node: &SyntaxNode) -> Option<SyntaxToken> {
        match node.kind() {
            SyntaxKind::ReaccEndSysGlobals | SyntaxKind::ReaccEndSysFields => {
                node.child_tokens().find(|t| !t.kind().is_trivia())
            }
            SyntaxKind::ReaccFunctionName => ast::ReaccFunctionName::cast(node.clone())?.name(),
            SyntaxKind::ReaccVar => ast::ReaccVar::cast(node.clone())?.name(),
            SyntaxKind::ReaccField => ast::ReaccField::cast(node.clone())?.name(),
            _ => None,
        }
    }

    /// Makes the definition reacc item `node` makes, `QCC_PR_GetDef`'s allocation, and the
    /// place it has; `None` when it makes none.
    pub(super) fn reacc_def(&mut self, node: &SyntaxNode) -> Lowered<Option<usize>> {
        let Some(name) = Self::reacc_name(node) else {
            return Ok(None);
        };
        let id = self.declared(&name)?;
        let place = self.program.get_def(self.index, id).at(name.span())?;
        Ok(Some(place))
    }

    /// FTEF-35.7: under `-Fautoproto`, the first pass makes `function NAME(...)`'s definition
    /// and nothing more (`if (autoprototype || dostrip) { ... return; }`).
    pub(super) fn reacc_function_def(&mut self, function: &ast::ReaccFunction) -> Lowered<()> {
        let span = function.syntax().span();
        let name = function.name().at(span)?;
        let id = self.declared(&name)?;
        self.program
            .get_def(self.index, id)
            .at(name.span())
            .map(drop)
    }

    /// FTEF-35.4: a `var` block's `real` or `vector` with `=`, whose words are its numbers,
    /// `def->symboldata[0]._float = pr_immediate._float` with the definition left uninitialised.
    pub(super) fn reacc_item(&mut self, node: &SyntaxNode) -> Lowered<()> {
        let Some(place) = self.reacc_def(node)? else {
            return Ok(());
        };
        let Some(line) = ast::ReaccVar::cast(node.clone()) else {
            return Ok(());
        };
        let words: Vec<u32> = line
            .values()
            .iter()
            .filter_map(|token| token.float_value(&self.lex_flags))
            .map(f32::to_bits)
            .collect();
        if !words.is_empty() {
            let span = node.span();
            let ofs = self.program.def(place).at(span)?.ofs;
            self.program.set_words(ofs, &words).at(span)?;
        }
        Ok(())
    }

    /// FTEF-35.7: `TYPE function NAME(...)`'s definition, which holds the number
    /// `numfunctions` has once its record is written, and the record: `#N` a builtin,
    /// `first_statement` `-N`, and `external N` `first_statement` `N`, with no parameters or
    /// locals.
    pub(super) fn reacc_function(&mut self, function: &ast::ReaccFunction) -> Lowered<()> {
        let span = function.syntax().span();
        let name = function.name().at(span)?;
        let id = self.declared(&name)?;
        let place = self.program.get_def(self.index, id).at(name.span())?;
        let (token, how) = function.number().at(span)?;
        let number = how.of(&token.text_lossless()).at(token.span())?;
        let first_statement = match how {
            ReaccNumber::Builtin => number.checked_neg().at(token.span())?,
            ReaccNumber::External => number,
        };
        let s_name = self
            .program
            .copy_string(&latin1_encode(&name.text_lossless()))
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
