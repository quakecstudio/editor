// SPDX-License-Identifier: GPL-3.0-or-later

//! Going on after an error, and the limit on nesting.

use qc_lexer::Code;

use super::tokens::LOOKAHEAD;
use super::words::STATEMENT_WORDS;
use super::{Parser, QC_MAX_NESTING};
use crate::kind::SyntaxKind as K;

/// Where recovery skips tokens: at file level, or inside a block, where it stops at the
/// block's `}` and at a statement keyword starting a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scope {
    File,
    Block,
}

/// What [`Parser::skip_into_error`] does with the current token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Skip {
    /// Leaves it.
    Stop,
    /// Takes it and goes on.
    Take,
    /// Takes it and stops.
    TakeAndStop,
}

impl Parser<'_> {
    /// Whether the token `n` ahead starts a declaration: a `.`, or a type word followed by a
    /// name or by a parameter list and a name. None of these can start a statement.
    pub(super) fn looks_like_declaration(&self, n: usize) -> bool {
        let Some(tok) = self.nth(n) else {
            return false;
        };
        // `..T`, a field of a field, is one token under FTEQCC (FTEF-18.18), and `...T` three
        // levels (FTEF-18.44).
        if matches!(tok.kind, K::Dot | K::DotDot) || self.at_field_ellipsis(n) {
            return true;
        }
        if tok.kind != K::Name || self.type_word(n).is_none() {
            return false;
        }
        let next = n.saturating_add(1);
        match self.nth(next).map(|t| t.kind) {
            Some(K::Name) => true,
            Some(K::LParen) => self
                .closing_paren(next, &[], LOOKAHEAD)
                .is_some_and(|close| {
                    self.nth(close.saturating_add(1))
                        .is_some_and(|t| t.kind == K::Name)
                }),
            _ => false,
        }
    }

    /// Whether the current token starts a declaration at column 0, where recovery resumes:
    /// a declaration's shape, or under FTEQCC a keyword that starts a file-level construct
    /// (FTEF-18.27).
    pub(super) fn at_declaration_line(&self) -> bool {
        self.current().is_some_and(|t| t.position.column0())
            && (self.looks_like_declaration(0) || (self.fteqcc() && self.at_fte_construct()))
    }

    /// Whether the current token is a statement keyword first on its line.
    fn at_statement_line(&self) -> bool {
        self.current().is_some_and(|t| {
            t.position.line_start()
                && t.kind == K::Name
                && STATEMENT_WORDS.contains(&t.text.as_str())
        })
    }

    /// Takes tokens into one error node while `step` says to, the node opened at the first
    /// token taken and always closed, as the lossless tree needs.
    pub(super) fn skip_into_error(&mut self, mut step: impl FnMut(&Self) -> Skip) {
        let mut open = false;
        while self.current().is_some() {
            let take = step(self);
            if take == Skip::Stop {
                break;
            }
            if !open {
                self.start_node(K::Error);
                open = true;
            }
            self.bump();
            if take == Skip::TakeAndStop {
                break;
            }
        }
        if open {
            self.finish_node();
        }
    }

    /// Inside a statement that went past the nesting limit, skips a block's statements to the
    /// `}` that closes it, not taken, so each block it had opened closes on its own brace
    /// (QC-27.16).
    pub(super) fn skip_too_deep_block(&mut self) {
        if !self.too_deep || self.open_items == 0 {
            return;
        }
        let mut depth = 0_usize;
        self.skip_into_error(|parser| match parser.current().map(|t| t.kind) {
            Some(K::LBrace) => {
                depth = depth.saturating_add(1);
                Skip::Take
            }
            Some(K::RBrace) if depth == 0 => Skip::Stop,
            Some(K::RBrace) => {
                depth = depth.saturating_sub(1);
                Skip::Take
            }
            Some(_) => Skip::Take,
            None => Skip::Stop,
        });
    }

    /// Where the nesting limit is passed (QC-27.16), skips the rest of what is being read into
    /// an error node, as after any error (QCD-1.4): a `{ ... }` to the `}` that closes it, taken,
    /// and anything else to the `;` that ends its statement or declaration, taken, or to a `}`
    /// that closes a block around it, not taken, so each block it is in closes on its own brace.
    fn skip_too_deep_rest(&mut self) {
        let group = self.at(K::LBrace);
        let mut depth = 0_usize;
        self.skip_into_error(|parser| match parser.current().map(|t| t.kind) {
            Some(K::LBrace) => {
                depth = depth.saturating_add(1);
                Skip::Take
            }
            Some(K::RBrace) if depth == 0 => Skip::Stop,
            Some(K::RBrace) => {
                depth = depth.saturating_sub(1);
                if group && depth == 0 {
                    Skip::TakeAndStop
                } else {
                    Skip::Take
                }
            }
            Some(K::Semicolon) if depth == 0 => Skip::TakeAndStop,
            Some(_) => Skip::Take,
            None => Skip::Stop,
        });
    }

    /// Puts the current token, if any, in an error node.
    pub(super) fn bump_error(&mut self) {
        if self.current().is_some() {
            self.start_node(K::Error);
            self.bump();
            self.finish_node();
        }
    }

    /// Enters one level of nesting; false, with the error reported, past the limit
    /// (QC-27.15), and false from then on until the next statement, declaration or member
    /// starts ([`Parser::start_item`], QC-27.16). Each call is paired with a [`Parser::leave`].
    pub(super) fn enter(&mut self) -> bool {
        self.depth = self.depth.saturating_add(1);
        if self.too_deep {
            return false;
        }
        if self.depth > QC_MAX_NESTING {
            self.error(Code::E0509, "nesting too deep");
            self.too_deep = true;
            false
        } else {
            true
        }
    }

    /// Starts a statement, declaration or member: the errors of the last one no longer mute
    /// this one's (QC-24.2), and its nesting starts afresh (QC-27.16), unless it is inside one
    /// that went past the nesting limit, whose rest is skipped. Each call is paired with a
    /// [`Parser::end_item`].
    pub(super) fn start_item(&mut self) {
        let inside_too_deep = self.too_deep && self.open_items > 0;
        if !inside_too_deep {
            self.recovering = false;
            self.muted = false;
            self.too_deep = false;
            self.rest_skipped = false;
        }
        self.open_items = self.open_items.saturating_add(1);
    }

    /// Ends what [`Parser::start_item`] started.
    pub(super) fn end_item(&mut self) {
        self.open_items = self.open_items.saturating_sub(1);
    }

    /// Reads one statement, declaration or member with `read` as an outermost one, whatever it
    /// is inside (QC-27.16): a function body's statements and the members of a class, an
    /// accessor or an `extern` block each nest afresh, and one that passes the limit mutes
    /// only itself.
    pub(super) fn outermost_item(&mut self, read: impl FnOnce(&mut Self)) {
        let outer_items = core::mem::replace(&mut self.open_items, 0);
        self.start_item();
        read(self);
        self.end_item();
        self.open_items = outer_items;
    }

    pub(super) fn leave(&mut self, levels: usize) {
        self.depth = self.depth.saturating_sub(levels);
    }

    /// `f` one level of nesting deeper (QC-27.15, QC-27.16): past the limit the rest of the
    /// statement or declaration goes into an error node instead, once, and `f` gives nothing.
    pub(super) fn nested<T: Default>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let result = if self.enter() {
            f(self)
        } else {
            if !self.rest_skipped {
                self.skip_too_deep_rest();
                self.rest_skipped = true;
            }
            T::default()
        };
        self.leave(1);
        result
    }

    /// Skips tokens into an error node until the end of a statement or declaration: a `;` at
    /// brace depth 0 (taken), or, without taking it, a `}` closing the block in a block, a
    /// statement keyword starting a line in a block, or a declaration line.
    pub(super) fn recover(&mut self, scope: Scope) {
        self.skip(scope, false);
    }

    /// [`Parser::recover`], taking at least one token first, so reading moves on.
    pub(super) fn recover_past(&mut self, scope: Scope) {
        self.skip(scope, true);
    }

    pub(super) fn skip(&mut self, scope: Scope, force: bool) {
        let in_block = scope == Scope::Block;
        let mut depth = 0_usize;
        let mut taken = false;
        self.skip_into_error(|parser| {
            let Some(kind) = parser.current().map(|t| t.kind) else {
                return Skip::Stop;
            };
            let first = force && !taken;
            let resume = parser.at_declaration_line()
                || (in_block && depth == 0 && parser.at_statement_line());
            if resume && !first {
                return Skip::Stop;
            }
            match kind {
                K::LBrace => depth = depth.saturating_add(1),
                K::RBrace if depth == 0 && (in_block || parser.open_blocks > 0) => {
                    return Skip::Stop;
                }
                K::RBrace => depth = depth.saturating_sub(1),
                _ => {}
            }
            taken = true;
            if kind == K::Semicolon && depth == 0 {
                Skip::TakeAndStop
            } else {
                Skip::Take
            }
        });
    }

    /// Whether the body being read lost its `}` (FTEF-18.27): a declaration's shape at column 0
    /// and no `}` ahead to close the body. Sets [`Self::recovering`] when it did.
    pub(super) fn lost_brace(&mut self) -> bool {
        let lost = self.at_declaration_line() && !self.closes_ahead();
        self.recovering |= lost;
        lost
    }

    /// Whether a block's statements end at a declaration line: under the vanilla profile
    /// always, where a declaration needs `local`; under FTEQCC's only when the block lost its
    /// `}` (FTEF-18.27), since a declaration there is a statement.
    pub(super) fn ends_at_declaration_line(&mut self) -> bool {
        if self.fteqcc() {
            self.lost_brace()
        } else {
            self.at_declaration_line()
        }
    }

    /// Whether a `}` that matches the current open brace stands ahead: the `}` the innermost
    /// `{` before this token pairs with, found once for every token (`brace_close`).
    fn closes_ahead(&self) -> bool {
        self.brace_close
            .get(self.pos)
            .is_some_and(|close| close.is_some())
    }
}
