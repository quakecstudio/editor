// SPDX-License-Identifier: GPL-3.0-or-later

//! What a declared name is given: a value, a builtin's number, or a function's state and body.

use qc_lexer::{Code, Dialect, Span};

use super::Parser;
use super::recover::Skip;
use super::statement::BlockKind;
use super::types::TypeShape;
use crate::kind::SyntaxKind as K;

impl Parser<'_> {
    pub(super) fn initializer(&mut self, ty: TypeShape) {
        if ty.function {
            // FTE-17.5: FTEQCC opens a builtin initialiser with `#` or `:`.
            if self.at(K::Hash) || (self.fteqcc() && self.at(K::Colon)) {
                self.builtin();
            } else if self.fteqcc() && !self.at(K::LBrace) && !self.at(K::LBracket) {
                // FTEF-15.2: an FTEQCC function may be initialised with another function or
                // `0`, as `QCC_PR_ParseInitializerType` reads a value.
                self.expression();
            } else {
                self.function_body();
            }
            return;
        }
        // FTEQCC aggregate initialiser `{ a, b, ... }` for an array or struct (FTE-13.1,
        // FTE-14.3). Vanilla has no such form, so a `{` after `=` on a non-function stays the
        // "initialiser is not a constant" case below.
        if self.fteqcc() && self.at(K::LBrace) {
            self.aggregate_init();
            return;
        }
        let start = self.current_span().start;
        let state = self.at(K::LBracket) && !self.fteqcc();
        if self.at(K::LBrace) || state {
            self.function_body();
        } else if self.at(K::Hash) {
            self.builtin();
        } else {
            match self.expression() {
                Some(expr) if expr.kind == K::Literal => return,
                // FTEQCC folds any constant expression as an initialiser (FTE-10.2), such as
                // `const float B = A;` or `LightStyles.length - 1`, so a non-literal
                // expression is accepted in an FTEQCC dialect.
                Some(_) if self.fteqcc() => return,
                Some(_) => {}
                None => return,
            }
        }
        let span = Span::new(start, self.last_end.max(start));
        self.error_at(Code::E0506, "initialiser is not a constant", span);
    }

    /// `{ a, b, ... }`: an FTEQCC array or struct initialiser (FTE-13.1, FTE-14.3). Each
    /// element is an expression or a nested aggregate `{ ... }` (an array of structs). A
    /// trailing comma before `}` is allowed. Only the FTEQCC dialect reads it.
    pub(super) fn aggregate_init(&mut self) {
        self.nested(Self::aggregate_init_inner);
    }

    fn aggregate_init_inner(&mut self) {
        self.start_node(K::AggregateInit);
        self.bump_as(K::LBrace);
        while !self.at(K::RBrace) && self.current().is_some() {
            if self.at(K::Dot)
                && self.nth(1).is_some_and(|t| t.kind == K::Name)
                && self.nth(2).is_some_and(|t| t.kind == K::Eq)
            {
                // FTEF-16.11: `.member = value` names the member it initialises.
                self.bump();
                self.bump();
                self.bump();
            }
            if self.at(K::LBrace) {
                self.aggregate_init();
            } else {
                let before = self.pos;
                self.expression();
                if self.pos == before {
                    self.bump_error();
                    break;
                }
            }
            if !self.at(K::Comma) {
                break;
            }
            self.bump();
        }
        self.expect(K::RBrace, "}");
        self.finish_node();
    }

    /// `#number` (QC-13.3, QC-27.9), and in an FTEQCC dialect `#number:name`, `#"name"`,
    /// `:name` and the other forms of FTE-17.4, FTE-17.5 and FTE-23.
    pub(super) fn builtin(&mut self) {
        self.start_node(K::Builtin);
        let colon = self.at(K::Colon);
        let opener = self.current().map(|t| t.span.end);
        self.bump();
        // FTE-23.1: FTEQCC's lexer reads a `#` as a token only right before `"`, `-`, a digit,
        // `)` or `,`; before anything else it is a macro use, an error with no such macro, as
        // the preprocessor has already read a macro's (FTE-23.10). The parser reports only the
        // first error of a declaration, so this one is reported. GMQCC's `#` is a token before
        // anything (GMQ-21.10).
        if self.dialect == Dialect::Fteqcc && !colon && !self.hash_token_follows(opener) {
            self.error(Code::E0209, "Bad builtin immediate");
        }
        // GMQ-15.2: under GMQCC a builtin number is a constant expression; one literal before
        // the declaration's end stays the number token it is everywhere else.
        let ends = self
            .nth(1)
            .is_some_and(|t| matches!(t.kind, K::Semicolon | K::Comma));
        if self.dialect == Dialect::Gmqcc && !(self.at(K::FloatLit) && ends) {
            self.expression();
            self.finish_node();
            return;
        }
        let number = self.current().map(|t| (t.kind, t.value));
        let binum = self
            .current()
            .and_then(|t| crate::builtin_binum(&t.text, self.dialect));
        let mut named = false;
        match number {
            // FTE-17.5: FTEQCC takes the engine name from a string after `#` or `:`, or from a
            // name after `:`; after `#` its lexer reads a name as a macro use. FTE-23.5: its
            // lexer joins adjacent strings into one, and one empty up to its first NUL names
            // nothing.
            Some((K::StringLit, _)) if self.fteqcc() => {
                let mut first = None;
                while self.at(K::StringLit) {
                    first = first.or_else(|| self.current().and_then(|t| t.text.chars().next()));
                    self.bump();
                }
                named = first.is_some_and(|c| c != '\0');
            }
            Some((K::Name, _)) if colon => {
                named = true;
                self.bump();
            }
            // QC-13.3, QC-13.10, FTE-17.6, FTE-23.3: a literal no compiler binds is "Bad
            // builtin immediate".
            Some((K::FloatLit, Some(value))) => {
                if binum.is_none() {
                    self.error(Code::E0209, "Bad builtin immediate");
                } else if value <= 0.0 && !self.fteqcc() {
                    // FTE-17.4: FTEQCC takes any integral number, 0 included.
                    self.error(Code::E0507, "builtin number must be positive");
                }
                self.bump();
            }
            Some((K::FrameRef, _)) => self.bump(),
            _ => self.error(Code::E0209, "Bad builtin immediate"),
        }
        // FTE-17.4: FTEQCC's `#number:name` binds a builtin by its engine name, as the
        // rerelease's `#0:ex_bprint`; FTE-17.5: only when no name was read yet.
        if self.fteqcc() && !named && self.at(K::Colon) {
            self.bump();
            self.name();
        }
        self.finish_node();
    }

    /// Whether FTEQCC's `QCC_PR_Lex` reads a `#` that ends at `opener` as a token (FTE-23.1):
    /// the byte right after it is `"`, `-`, a digit, `)` or `,`. A string with a prefix
    /// (FTEF-13.7) starts with a name's byte, so it is not one.
    fn hash_token_follows(&self, opener: Option<usize>) -> bool {
        opener
            .and_then(|at| self.input.source.get(at))
            .is_some_and(|&b| matches!(b, b'"' | b'-' | b')' | b',') || b.is_ascii_digit())
    }

    /// `[frame, next] { ... }` or `{ ... }` (QC-13.1, QC-13.6).
    ///
    /// Without a `{` or `[`, the statements are still read as the body when they start on a
    /// new line, as they do when only the `{` is missing; anything else on the line is left
    /// for the declaration's recovery.
    pub(super) fn function_body(&mut self) {
        let body = self.at(K::LBrace)
            || self.at(K::LBracket)
            || self.current().is_some_and(|t| t.position.line_start());
        if !body {
            self.expected("{");
            return;
        }
        // FTEF-20.4: `QCC_PR_ParseImmediateStatements` defines the parameters first.
        for (name, function) in std::mem::take(&mut self.params) {
            self.define(&name, function);
        }
        self.start_node(K::FunctionBody);
        if self.at(K::LBracket) {
            self.state();
        }
        self.block(BlockKind::FunctionBody);
        self.labels.clear();
        self.finish_node();
    }

    /// `[frame, next]` (QC-13.6), or under FTEQCC its expressions and frame cycles
    /// (FTEF-18.3, FTEF-18.43).
    fn state(&mut self) {
        if self.fteqcc() {
            self.fte_state();
            return;
        }
        self.start_node(K::State);
        self.bump();
        if self.at(K::FloatLit) || self.at(K::FrameRef) {
            self.start_node(K::Literal);
            self.bump();
            self.finish_node();
        } else {
            self.error(Code::E0210, "state frame must be a number");
            self.expression();
        }
        self.expect(K::Comma, ",");
        self.name();
        self.close_state();
        self.finish_node();
    }

    /// A state header's `]`. A header that went wrong is skipped up to its `]` or the body's
    /// `{`, so the body's statements do not start inside it and report it again (QCD-1.6).
    pub(super) fn close_state(&mut self) {
        if self.expect(K::RBracket, "]") {
            return;
        }
        self.skip_into_error(|parser| {
            if parser.at(K::RBracket) || parser.at(K::LBrace) {
                Skip::Stop
            } else {
                Skip::Take
            }
        });
        if self.at(K::RBracket) {
            self.bump();
        }
    }
}
