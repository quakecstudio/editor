// SPDX-License-Identifier: GPL-3.0-or-later

//! A function's state, `[frame, next]`, and a cycle of frames.

use qc_lexer::{Code, Span};

use crate::kind::SyntaxKind as K;
use crate::parser::Parser;

impl Parser<'_> {
    /// The state header (FTEF-18.3, FTEF-18.43): `[frame, next]` with an expression for each,
    /// the `,` a warning when missing; or a frame cycle `[++ first .. last]` or
    /// `[-- first .. last]`, `(W)` after the `++` or `--` cycling `weaponframe`.
    pub(in crate::parser) fn fte_state(&mut self) {
        self.start_node(K::State);
        self.bump();
        if self.at(K::PlusPlus) || self.at(K::MinusMinus) {
            self.frame_cycle();
        } else {
            self.expression();
            if self.at(K::Comma) {
                self.bump();
            } else {
                // `QCC_PR_ParseWarning(WARN_UNEXPECTEDPUNCT, "missing comma in state
                // definition");`
                let span = self.current_span();
                self.warning_at(Code::W0205, "missing comma in state definition", span);
            }
            // A name alone is the next think function, which resolution declares when it is
            // new (QC-13.6), a function definition named as `QCC_PR_DummyDef` reads it
            // (FTEF-20.4); any other expression is a value of the body.
            if self.at(K::Name) && self.nth(1).is_some_and(|t| t.kind == K::RBracket) {
                let name = self.found();
                self.name();
                self.define(&name, true);
            } else {
                self.expression();
            }
        }
        self.close_state();
        self.finish_node();
    }

    /// `++ first .. last` or `-- first .. last`, after the `[` (FTEF-18.43). Two constant
    /// frames against the direction are "Forwards State Cycle with backwards range", an
    /// error as FTEQCC raises it (`ERR_STATETYPEMISMATCH`).
    fn frame_cycle(&mut self) {
        let forwards = self.at(K::PlusPlus);
        self.bump();
        if self.at(K::LParen) {
            // `(W)`: `if (!QCC_PR_CheckToken("w")) QCC_PR_Expect("W");`, whose check matches
            // only punctuation, so a `w` is no match (FTEF-18.43).
            self.bump();
            if !self.at_word("W") {
                self.expected("W");
            }
            if self.at(K::Name) {
                self.bump();
            }
            self.expect(K::RParen, ")");
        }
        let start = self.current_span().start;
        let first = self.constant_frame();
        self.expect(K::DotDot, "..");
        let last = self.constant_frame();
        if let (Some(first), Some(last)) = (first, last) {
            let backwards = if forwards { first > last } else { first < last };
            if backwards {
                let span = Span::new(start, self.last_end);
                self.error_at(
                    Code::E0212,
                    "Forwards State Cycle with backwards range",
                    span,
                );
            }
        }
    }

    /// One frame of a cycle: an expression, and its value when it is a single number.
    fn constant_frame(&mut self) -> Option<f32> {
        let value = self
            .current()
            .filter(|t| t.kind == K::FloatLit)
            .and_then(|t| t.value);
        let before = self.pos;
        self.expression();
        value.filter(|_| self.pos == before.saturating_add(1))
    }
}
