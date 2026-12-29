// SPDX-License-Identifier: GPL-3.0-or-later

//! The statements only FTEQCC has.

use qc_lexer::Code;
use qc_preproc::Keyword;

use crate::kind::SyntaxKind as K;
use crate::parser::Parser;
use crate::parser::recover::Scope;

impl Parser<'_> {
    /// `__exit;` (FTEF-20.5): `QCC_PR_Statement (&pr_opcodes[OP_DONE], ...)` and
    /// `QCC_PR_Expect (";")`.
    pub(in crate::parser) fn exit_stmt(&mut self) {
        self.start_node(K::ExitStmt);
        self.bump_as(K::ExitKw);
        self.end_statement();
        self.finish_node();
    }

    /// `loop s` (FTEF-20.5): the statement, run again until a `break`.
    pub(in crate::parser) fn loop_stmt(&mut self) {
        self.start_node(K::LoopStmt);
        self.bump_as(K::LoopKw);
        self.statement();
        self.finish_node();
    }

    /// `thinktime e : t;` (FTEF-20.5): `QCC_PR_Expression (TOP_PRIORITY, 0)`, a `:`, another
    /// and a `;`.
    pub(in crate::parser) fn thinktime_stmt(&mut self) {
        self.start_node(K::ThinktimeStmt);
        self.bump_as(K::ThinktimeKw);
        self.expression();
        if self.expect(K::Colon, ":") {
            self.expression();
            self.end_statement();
        } else {
            self.recover(Scope::Block);
        }
        self.finish_node();
    }

    /// `state [frame, next];` (FTEF-20.5): `QCC_PR_Expect("["); QCC_PR_ParseState();
    /// QCC_PR_Expect(";");`, the state header of a function's (FTEF-18.3).
    pub(in crate::parser) fn state_stmt(&mut self) {
        self.start_node(K::StateStmt);
        self.bump_as(K::StateKw);
        if self.at(K::LBracket) {
            self.fte_state();
            self.end_statement();
        } else {
            self.expected("[");
            self.recover(Scope::Block);
        }
        self.finish_node();
    }

    /// `using (a, b = c) s` or `using a, b = c;` (FTEF-20.5, `QCC_PR_ParseStatement_Using`):
    /// each name with an optional `=` and the alias's name, separated by `,`; in parentheses
    /// a statement follows.
    pub(in crate::parser) fn using_stmt(&mut self) {
        self.start_node(K::UsingStmt);
        self.bump_as(K::UsingKw);
        let block = self.at(K::LParen);
        if block {
            self.bump();
        }
        loop {
            self.start_node(K::UsingAlias);
            let mut alias = self.found();
            let mut named = self.name();
            if named && self.at(K::Eq) {
                self.bump();
                alias = self.found();
                named = self.name();
            }
            // `QCC_PR_DummyDef(def->type, name, ...)` makes the alias.
            if named {
                self.define(&alias, false);
            }
            self.finish_node();
            if !self.at(K::Comma) {
                break;
            }
            self.bump();
        }
        if block {
            if self.expect(K::RParen, ")") {
                self.statement();
            }
        } else {
            self.end_statement();
        }
        self.finish_node();
    }

    /// `asm` and an instruction, or a block of them in `{ }` (FTEF-20.5, `QCC_PR_ParseAsm`).
    pub(in crate::parser) fn asm_stmt(&mut self) {
        self.start_node(K::AsmStmt);
        self.bump_as(K::AsmKw);
        if self.at(K::LBrace) {
            self.bump();
            while !self.at(K::RBrace) && self.current().is_some() {
                let before = self.pos;
                self.asm_instruction();
                if self.pos == before {
                    self.bump_error();
                }
            }
            self.expect(K::RBrace, "}");
        } else {
            self.asm_instruction();
        }
        self.finish_node();
    }

    /// One instruction of an `asm` statement: `local` and a declaration, or an opcode named by
    /// its `opname` exactly and its operands up to the `;`, which are code generation's (L-01);
    /// any other token is "Bad op code name NAME" (`ERR_BADOPCODE`).
    fn asm_instruction(&mut self) {
        if self.kw(0, Keyword::Local) {
            self.local_decl(true);
            return;
        }
        if !self
            .current()
            .is_some_and(|t| qc_preproc::is_opcode_name(&t.text))
        {
            let message = format!("Bad op code name {}", self.found());
            self.error(Code::E0511, message);
            self.recover(Scope::Block);
            return;
        }
        while !self.at(K::Semicolon) && !self.at(K::RBrace) && self.current().is_some() {
            self.bump();
        }
        self.end_statement();
    }

    /// `name:` or `:name` (FTEF-18.23). A label read since the end of the last function is
    /// "Duplicate label NAME", a warning, and is not added again; a duplicate `name:` leaves its
    /// `:` (`QCC_PR_Lex(); return;`), which starts a `:name` label. A `:` before no name is
    /// `invalid label name "TOKEN"`.
    pub(in crate::parser) fn label_stmt(&mut self) {
        self.start_node(K::LabelStmt);
        let frikqcc = self.at(K::Colon);
        if frikqcc {
            self.bump();
        }
        let Some((name, span)) = self
            .current()
            .filter(|t| t.kind == K::Name)
            .map(|t| (t.text.clone(), t.span))
        else {
            let token = self.current().map_or_default(|t| t.text.clone());
            self.error(Code::E0201, format!("invalid label name \"{token}\""));
            self.recover(Scope::Block);
            self.finish_node();
            return;
        };
        self.name();
        if self.labels.contains(&name) {
            self.warning_at(Code::W0312, format!("Duplicate label {name}"), span);
        } else {
            self.labels.push(name);
            if !frikqcc {
                self.bump();
            }
        }
        self.finish_node();
    }

    /// `goto name;` (FTEF-18.23), whose label the check stage looks for at the end of the
    /// function (FTEF-34.12).
    pub(in crate::parser) fn goto_stmt(&mut self) {
        self.start_node(K::GotoStmt);
        self.bump_as(K::GotoKw);
        // GMQ-19.3: GMQCC's computed `goto`, an expression after `goto (`.
        if self.dialect == qc_lexer::Dialect::Gmqcc && self.at(K::LParen) {
            self.expression();
        } else {
            self.name();
        }
        self.end_statement();
        self.finish_node();
    }
}
