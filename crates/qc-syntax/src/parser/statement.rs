// SPDX-License-Identifier: GPL-3.0-or-later

//! Blocks and statements.

use qc_lexer::{Code, Span};
use qc_preproc::{Enabled, Keyword};

use super::Parser;
use super::file::Site;
use super::recover::Scope;
use super::types::TypeShape;
use crate::kind::SyntaxKind as K;

/// Which block a `{ ... }` is: a function's body, which may be empty, or a statement's
/// (QC-14.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BlockKind {
    FunctionBody,
    Nested,
}

impl Parser<'_> {
    /// `{ statements }`. A function's body may be empty; a nested block may not (QC-14.2).
    pub(super) fn block(&mut self, kind: BlockKind) {
        let function = kind == BlockKind::FunctionBody;
        if function {
            self.bodies = self.bodies.saturating_add(1);
        }
        self.block_depth = self.block_depth.saturating_add(1);
        self.block_inner(kind);
        self.block_depth = self.block_depth.saturating_sub(1);
        let depth = self.block_depth;
        self.types.retain(|t| t.depth <= depth);
        if function {
            self.bodies = self.bodies.saturating_sub(1);
        }
    }

    fn block_inner(&mut self, block: BlockKind) {
        // QC-27.16: a function body's statements are the outermost, whatever declares it.
        let outer_items = self.open_items;
        if block == BlockKind::FunctionBody {
            self.open_items = 0;
        }
        self.block_statements(block);
        self.open_items = outer_items;
    }

    /// [`Parser::block_inner`]'s block.
    fn block_statements(&mut self, block: BlockKind) {
        self.start_node(K::Block);
        self.expect(K::LBrace, "{");
        let mut count = 0_usize;
        loop {
            self.skip_too_deep_block();
            let Some(kind) = self.current().map(|t| t.kind) else {
                // `PR_ParseStatement` reads the end of the file as an expression.
                self.not_a_name();
                break;
            };
            if kind == K::RBrace {
                // FTE-21.4: FTEQCC's `QCC_PR_ParseStatement` reads statements until the
                // `}`, so its blocks may be empty.
                if block == BlockKind::Nested && count == 0 && !self.fteqcc() {
                    self.not_a_name();
                }
                self.bump();
                break;
            }
            if self.ends_at_declaration_line() {
                self.expected("}");
                break;
            }
            self.start_item();
            let before = self.pos;
            self.statement();
            self.end_item();
            if self.pos == before {
                self.bump_error();
            }
            count = count.saturating_add(1);
        }
        self.finish_node();
    }

    /// `PR_ParseStatement` (QC-14.1).
    pub(super) fn statement(&mut self) {
        self.nested(Self::statement_inner);
    }

    fn statement_inner(&mut self) {
        let Some(tok) = self.current() else {
            self.not_a_name();
            return;
        };
        match tok.kind {
            K::LBrace => self.block(BlockKind::Nested),
            // FTE-21.5: an FTEQCC `;` alone is an empty statement, with FTEQCC's warning
            // "Hanging ';'".
            K::Semicolon if self.fteqcc() => {
                let span = tok.span;
                self.warning_at(Code::W0204, "Hanging ';'", span);
                self.start_node(K::EmptyStmt);
                self.bump();
                self.finish_node();
            }
            K::Dot => self.local_decl(false),
            // Only the FTEQCC lexer makes the `..` and `:` tokens.
            K::DotDot => self.local_decl(false),
            // FTEF-18.44: `...T name;`.
            K::Ellipsis if self.at_field_ellipsis(0) => self.local_decl(false),
            // FTEF-18.23: `:name`, the FrikQCC label.
            K::Colon => self.label_stmt(),
            // FTEF-16.16: `case` and `default` are statements of `QCC_PR_ParseStatement`'s,
            // labels of the enclosing `switch` wherever a statement stands.
            K::Name if self.fteqcc() && self.at_case_label() => self.case_label(),
            K::Name if self.fteqcc() => self.fte_statement(),
            K::Name => match tok.text.as_str() {
                "return" => self.return_stmt(),
                "while" => self.while_stmt(),
                "do" => self.do_stmt(),
                "local" => self.local_decl(true),
                "if" => self.if_stmt(),
                // FTEQCC statement keywords (FTE-2 to FTE-4). Each is recognised only in the
                // position the construct takes, so a name that happens to spell the keyword
                // elsewhere (the `break` builtin name, QC-3.2) still parses as before: `for`
                // and `switch` need a `(`, and `break` and `continue` a `;`.
                "for" if self.nth(1).is_some_and(|t| t.kind == K::LParen) => self.for_stmt(),
                "switch" if self.nth(1).is_some_and(|t| t.kind == K::LParen) => self.switch_stmt(),
                "break" if self.nth(1).is_some_and(|t| t.kind == K::Semicolon) => {
                    self.break_continue_stmt(K::BreakStmt, K::BreakKw, "break");
                }
                "continue" if self.nth(1).is_some_and(|t| t.kind == K::Semicolon) => {
                    self.break_continue_stmt(K::ContinueStmt, K::ContinueKw, "continue");
                }
                _ if self.looks_like_declaration(0) => self.local_decl(false),
                _ => self.expr_stmt(),
            },
            _ => self.expr_stmt(),
        }
    }

    /// A statement of an FTEQCC dialect that starts with a name, as `QCC_PR_ParseStatement`
    /// tests its keywords, in its order, each with the keywords in force (FTEF-20.5, FTEF-20.14).
    fn fte_statement(&mut self) {
        let break_call =
            self.kw(0, Keyword::Break) && self.nth(1).is_some_and(|t| t.kind == K::LParen);
        if self.checks(0, Enabled::Always, "return") {
            self.return_stmt();
        } else if self.reacc_word(0, "exit") {
            // FTEF-35.8: `keyword_exit` is `flag_acc`, reacc's; `__exit` whether or not it is on
            // (FTEF-19.63): only `__exit` is the keyword.
            self.exit_stmt();
        } else if self.kw(0, Keyword::Loop) {
            self.loop_stmt();
        } else if self.at_until() || self.checks(0, Enabled::Always, "while") {
            self.while_stmt();
        } else if self.kw(0, Keyword::For) {
            self.for_stmt();
        } else if self.checks(0, Enabled::Always, "do") {
            self.do_stmt();
        } else if self.kw(0, Keyword::Local) && self.at_extern_block_at(1) {
            // FTEF-21.17: `local` and then an `extern` block.
            self.extern_block(Site::Body);
        } else if self.kw(0, Keyword::Local) && self.at_typedef_at(1) {
            self.typedef_decl(Site::Body);
        } else if self.kw(0, Keyword::Local) {
            self.local_decl(true);
        } else if self.strcmp_kw(0, Keyword::Typedef)
            || (self.fte_looks_like_local() && self.at_typedef())
        {
            // FTEF-19.9: `typedef` in a function body names a type there; FTEF-21.14: after the
            // qualifiers a statement of definitions starts with.
            self.typedef_decl(Site::Body);
        } else if self.strcmp_kw(0, Keyword::Extern) && self.at_extern_block() {
            // FTEF-21.17: `QCC_PR_ParseStatement` tests `extern` exactly, then
            // `QCC_PR_ParseDefs` reads the block, whose definitions are locals.
            self.extern_block(Site::Body);
        } else if self.fte_looks_like_local() {
            // FTEF-16.1, FTEF-20.14: a statement of the full dialect that declares locals.
            self.local_decl(false);
        } else if self.kw(0, Keyword::State) {
            self.state_stmt();
        } else if self.checks(0, Enabled::Always, "if") {
            self.if_stmt();
        } else if self.kw(0, Keyword::Switch) {
            self.switch_stmt();
        } else if self.kw(0, Keyword::Using) {
            self.using_stmt();
        } else if self.kw(0, Keyword::Asm) {
            self.asm_stmt();
        } else if self.kw(0, Keyword::Goto) {
            self.goto_stmt();
        } else if self.kw(0, Keyword::Break) && !break_call {
            // `if (!STRCMP ("(", pr_token))`: a `break` before `(` is a call of the function
            // `break`, read again as a name.
            self.break_continue_stmt(K::BreakStmt, K::BreakKw, "break");
        } else if self.kw(0, Keyword::Continue) {
            self.break_continue_stmt(K::ContinueStmt, K::ContinueKw, "continue");
        } else if self.kw(0, Keyword::Thinktime) {
            self.thinktime_stmt();
        } else if self.at_c_label() {
            // FTEF-18.23: `name:`, the C label, its `:` right after the name.
            self.label_stmt();
        } else if self.looks_like_declaration(0) {
            self.local_decl(false);
        } else {
            self.expr_stmt();
        }
    }

    /// `local type name [= init] {, ...} ;` (QC-11.10, QC-11.9). Without `local`, the
    /// declaration is an error; it is parsed the same way so the tree keeps its shape. In an
    /// FTEQCC dialect a local needs no `local` (FTE-21.1), may have a user type (FTE-14.2) or
    /// the `const`/`var`/`nosave` qualifiers (FTE-10 to FTE-12), and may be a field or a
    /// function variable (FTE-21.2).
    pub(super) fn local_decl(&mut self, keyword: bool) {
        self.start_node(K::LocalDecl);
        if keyword {
            self.bump_as(K::LocalKw);
        }
        // FTEF-35.4: a body's definition starts as a file-level one does under `acc`, with
        // `CodeSys`, `var`, `function` and `objdata`; only the block's lines are file-level.
        if self.fteqcc() && self.reacc_defs() {
            self.finish_node();
            return;
        }
        if self.fteqcc() {
            // FTE-21.1: FTEQCC needs no `local`, for a field local `.float f;` too, and
            // `QCC_PR_ParseDefs` reads the qualifiers (FTE-10 to FTE-12, FTEF-15.1) with or
            // without it. FTEF-19.77: after a qualifier the type may be left out, an `int`.
            if self.fte_qualifiers() && self.fte_type_omitted() {
                self.declarators(TypeShape::default(), Site::Body);
                self.finish_node();
                return;
            }
        } else if !keyword {
            if self.at(K::Dot) {
                self.not_a_name();
            } else if let Some((text, span)) = self.nth(1).map(|t| (t.text.clone(), t.span)) {
                self.error_at(Code::E0204, format!("expected ;, found {text}"), span);
            }
        }
        let start = self.current_span().start;
        match self.type_or_user_type() {
            Some(ty) => {
                // FTE-21.2: FTEQCC has no "Fields and functions must be global" check (it is
                // commented out of `QCC_PR_ParseDefs`), so a local may be a field or a
                // function variable.
                if (ty.field || ty.function) && !self.fteqcc() {
                    let span = Span::new(start, self.last_end);
                    self.error_at(Code::E0208, "Fields and functions must be global", span);
                }
                self.declarators(ty, Site::Body);
            }
            None => self.recover(Scope::Block),
        }
        self.finish_node();
    }

    /// `return;`, `return e;`, and under FTEQCC `return = e;` (FTEF-18.7).
    fn return_stmt(&mut self) {
        self.start_node(K::ReturnStmt);
        self.bump_as(K::ReturnKw);
        if self.at(K::Semicolon) {
            self.bump();
        } else {
            if self.fteqcc() && self.at(K::Eq) {
                self.bump();
            }
            self.sequence();
            self.end_statement();
        }
        self.finish_node();
    }

    fn if_stmt(&mut self) {
        self.start_node(K::IfStmt);
        self.bump_as(K::IfKw);
        if self.fteqcc()
            && self.checks(0, Enabled::Always, "not")
            && self.nth(1).is_some_and(|t| t.kind == K::LParen)
        {
            // FTEF-16.5: `if not (e)` negates the condition.
            self.bump();
        } else if self.fteqcc()
            && self.at(K::Not)
            && self.nth(1).is_some_and(|t| t.kind == K::LParen)
        {
            // FTEF-18.8: `if !(e)` negates it too.
            self.bump();
        }
        self.condition();
        self.statement();
        if self.checks(0, Enabled::Always, "else") {
            self.bump_as(K::ElseKw);
            self.statement();
        }
        self.finish_node();
    }

    /// `( expression )`; the parentheses are required (QC-14.7). Under FTEQCC the expression
    /// may be a sequence (FTEF-18.5).
    pub(super) fn condition(&mut self) {
        self.expect(K::LParen, "(");
        self.sequence();
        self.expect(K::RParen, ")");
    }

    /// `e;`, and under FTEQCC `e, e, ...;` (FTEF-18.5).
    fn expr_stmt(&mut self) {
        self.start_node(K::ExprStmt);
        self.discarded(Self::sequence);
        self.end_statement();
        self.finish_node();
    }

    pub(super) fn end_statement(&mut self) {
        if !self.expect(K::Semicolon, ";") {
            self.recover(Scope::Block);
        }
    }
}
