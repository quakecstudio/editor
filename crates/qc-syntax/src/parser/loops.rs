// SPDX-License-Identifier: GPL-3.0-or-later

//! Loops and `switch`.

use qc_preproc::{Enabled, Keyword};

use super::Parser;
use super::declaration::DeclaratorPlace;
use super::expression::Expr;
use super::file::Site;
use super::recover::Skip;
use crate::kind::SyntaxKind as K;

/// A clause of a `for` header (FTE-2.1), which FTEQCC discards or keeps (FTEF-18.25).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clause {
    /// The first: run once, its value discarded.
    Init,
    /// The second: the condition, whose value is kept.
    Condition,
    /// The third: run after each pass, its value discarded.
    Step,
}

impl Parser<'_> {
    /// Whether a `case` or `default` label starts here, with its keyword (FTEF-20.5).
    pub(super) fn at_case_label(&self) -> bool {
        self.kw(0, Keyword::Case) || self.kw(0, Keyword::Default)
    }

    /// `for (init; cond; step) body` (FTE-2). `init` is an expression or a local declaration,
    /// `cond` and `step` are expressions, and each clause may be empty.
    pub(super) fn for_stmt(&mut self) {
        let span = self.current_span();
        if !self.fteqcc() {
            self.extension("for", span);
        }
        self.start_node(K::ForStmt);
        self.bump_as(K::ForKw);
        self.expect(K::LParen, "(");
        self.for_clause(Clause::Init);
        self.expect(K::Semicolon, ";");
        self.for_clause(Clause::Condition);
        self.expect(K::Semicolon, ";");
        self.for_clause(Clause::Step);
        self.expect(K::RParen, ")");
        self.statement();
        self.finish_node();
    }

    /// One clause of a `for` header (FTE-2.1, FTE-2.2): empty, a declaration (init only), or
    /// an expression. Stops at `;` or `)`. FTEQCC discards the first and last clauses
    /// (FTEF-18.25): it reads each expression of the first, separated by `,`, with
    /// `QCC_PR_DiscardExpression(TOP_PRIORITY, EXPR_DISALLOW_COMMA)` in a `do ... while
    /// (QCC_PR_CheckToken(","))` loop, and the last with `QCC_PR_DiscardExpression(TOP_PRIORITY,
    /// 0)`, one sequence; the condition is a sequence whose value is kept.
    fn for_clause(&mut self, clause: Clause) {
        if self.at(K::Semicolon) || self.at(K::RParen) {
            return;
        }
        let init = clause == Clause::Init;
        self.start_node(K::ForClause);
        // FTEF-16.14: `QCC_PR_ParseType` reads no `local`, so under FTEQCC it starts no
        // declaration here.
        let local = !self.fteqcc() && self.kw(0, Keyword::Local);
        let declares =
            local || self.looks_like_declaration(0) || (self.fteqcc() && self.for_init_declares());
        if init && declares {
            let keyword = local;
            self.for_local_decl(keyword);
        } else {
            let outer = std::mem::replace(&mut self.useful, false);
            if clause == Clause::Condition {
                self.useful = outer;
            }
            let mut last = self.for_expression(clause);
            // FTEF-16.9: FTEQCC's `for` clauses may hold several expressions, `i = 3, j = 0`,
            // and the first a declaration after them, `v = 0, int i = 1`.
            while self.fteqcc() && self.at(K::Comma) {
                if let Some(expr) = last.as_ref().filter(|_| !init) {
                    self.discard_before_comma(expr);
                }
                self.bump();
                if init && self.for_init_declares() {
                    self.for_local_decl(false);
                    break;
                }
                last = self.for_expression(clause);
            }
            if clause == Clause::Step
                && let Some(expr) = last
            {
                self.discard_at_end(&expr);
            }
            if clause != Clause::Condition {
                self.useful = outer;
            }
        }
        self.finish_node();
    }

    /// Whether a `for` initialiser's item defines a local: a statement of definitions
    /// (FTEF-16.1), or what `QCC_PR_ParseType` reads as a type there, a C type word in whatever
    /// case its keyword is found in (FTEF-20.14); `QCC_PR_ParseStatement_For` calls it, not the
    /// statement's own `STRCMP` tests.
    fn for_init_declares(&self) -> bool {
        // `QCC_PR_ParseStatement_For` reads the first clause with `QCC_PR_ParseType(false,
        // true, false)`, so any type starts a declaration there (FTEF-16.9).
        self.fte_looks_like_local() || self.c_type_word(0) || self.type_form(0)
    }

    /// One expression of a `for` clause: in the first clause each is discarded on its own
    /// (FTEF-18.25), and the value returned is only for the other clauses.
    fn for_expression(&mut self, clause: Clause) -> Option<Expr> {
        if clause == Clause::Init {
            self.discarded(Self::expression);
            None
        } else {
            self.expression()
        }
    }

    /// A `for` init declaration `type name = value` (FTE-2.2), without the trailing `;`.
    fn for_local_decl(&mut self, keyword: bool) {
        self.start_node(K::LocalDecl);
        if keyword {
            self.bump_as(K::LocalKw);
        }
        if let Some(ty) = self.type_or_user_type() {
            let mut order = DeclaratorPlace::First;
            loop {
                self.declarator(ty, Site::Body, order);
                order = DeclaratorPlace::Later;
                if !self.at(K::Comma) {
                    break;
                }
                self.bump();
            }
        }
        self.finish_node();
    }

    /// `switch (e) { labels and statements }` (FTE-3).
    pub(super) fn switch_stmt(&mut self) {
        let span = self.current_span();
        if !self.fteqcc() {
            self.extension("switch", span);
        }
        self.start_node(K::SwitchStmt);
        self.bump_as(K::SwitchKw);
        self.condition();
        if self.at(K::LBrace) || !self.fteqcc() {
            self.switch_body();
        } else {
            // FTEF-18.33: `QCC_PR_ParseStatement ();` reads any statement as the switch's body.
            self.statement();
        }
        self.finish_node();
    }

    /// The `{ ... }` of a `switch`: `case e:` and `default:` labels and the statements
    /// between them (FTE-3.1 to FTE-3.3).
    fn switch_body(&mut self) {
        self.start_node(K::Block);
        if !self.expect(K::LBrace, "{") {
            self.finish_node();
            return;
        }
        loop {
            self.skip_too_deep_block();
            let Some(kind) = self.current().map(|t| t.kind) else {
                self.not_a_name();
                break;
            };
            if kind == K::RBrace {
                self.bump();
                break;
            }
            if self.ends_at_declaration_line() {
                self.expected("}");
                break;
            }
            if self.at_case_label() {
                self.case_label();
                continue;
            }
            self.start_item();
            let before = self.pos;
            self.statement();
            self.end_item();
            if self.pos == before {
                self.bump_error();
            }
        }
        self.finish_node();
    }

    /// `case e:` or `default:` (FTE-3.1).
    pub(super) fn case_label(&mut self) {
        self.start_item();
        self.case_label_inner();
        self.end_item();
    }

    /// [`Parser::case_label`]'s label.
    fn case_label_inner(&mut self) {
        self.start_node(K::CaseLabel);
        if self.kw(0, Keyword::Default) {
            self.bump_as(K::DefaultKw);
        } else {
            self.bump_as(K::CaseKw);
            self.expression();
            if self.fteqcc() && self.at(K::DotDot) {
                // FTEF-18.10: `case a .. b:`, a range.
                self.bump();
                self.expression();
            }
        }
        if !self.expect(K::Colon, ":") {
            // QCD-1.6: the rest of a label that went wrong, up to its `:`, so the statement
            // after it does not start inside it and report it again.
            self.skip_into_error(|parser| match parser.current().map(|t| t.kind) {
                Some(K::LBrace | K::RBrace) | None => Skip::Stop,
                _ if parser.at_case_label() => Skip::Stop,
                Some(K::Colon | K::Semicolon) => Skip::TakeAndStop,
                Some(_) => Skip::Take,
            });
        }
        self.finish_node();
    }

    /// `break;` or `continue;` (FTE-4).
    pub(super) fn break_continue_stmt(&mut self, node: K, keyword: K, name: &str) {
        let span = self.current_span();
        if !self.fteqcc() {
            self.extension(name, span);
        }
        self.start_node(node);
        self.bump_as(keyword);
        self.end_statement();
        self.finish_node();
    }

    /// `while (e) s`, or under FTEQCC `__until (e) s` (FTEF-18.31).
    pub(super) fn while_stmt(&mut self) {
        self.start_node(K::WhileStmt);
        if self.checks(0, Enabled::Always, "while") {
            self.bump_as(K::WhileKw);
        } else {
            self.bump_as(K::UntilKw);
        }
        self.condition();
        self.statement();
        self.finish_node();
    }

    pub(super) fn do_stmt(&mut self) {
        self.start_node(K::DoStmt);
        self.bump_as(K::DoKw);
        self.statement();
        // FTEF-18.31, FTEF-20.5: `do s until (e);`, `until` with its keyword first, then
        // `QCC_PR_Expect ("while")`, which compares the token exactly.
        if self.fteqcc() && self.at_until() {
            self.bump_as(K::UntilKw);
        } else if self.at_word("while") {
            self.bump_as(K::WhileKw);
        } else {
            self.expected("while");
        }
        self.condition();
        self.end_statement();
        self.finish_node();
    }
}
