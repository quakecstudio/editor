// SPDX-License-Identifier: GPL-3.0-or-later

//! Looking at the tokens ahead, and moving them into the tree.

use qc_lexer::Span;

use super::Parser;
use crate::input::{Piece, Tok};
use crate::kind::SyntaxKind as K;
use crate::tree::Checkpoint;

/// How far the declaration-line test looks for the `)` of a parameter list.
pub(super) const LOOKAHEAD: usize = 256;

impl Parser<'_> {
    pub(super) fn nth(&self, n: usize) -> Option<&Tok> {
        self.input.tokens.get(self.pos.checked_add(n)?)
    }

    pub(super) fn current(&self) -> Option<&Tok> {
        self.nth(0)
    }

    pub(super) fn at(&self, kind: K) -> bool {
        self.current().is_some_and(|t| t.kind == kind)
    }

    pub(super) fn at_word(&self, word: &str) -> bool {
        self.current()
            .is_some_and(|t| t.kind == K::Name && t.text == word)
    }

    pub(super) fn current_span(&self) -> Span {
        self.current().map_or_else(
            || Span::new(self.input.source.len(), self.input.source.len()),
            |t| t.span,
        )
    }

    /// The current token as `qcc` prints it in "found X"; nothing at the end of the file.
    pub(super) fn found(&self) -> String {
        self.current().map_or_default(|t| t.text.clone())
    }

    fn emit(&mut self, piece: Piece) {
        match piece {
            Piece::Leaf(kind, span) => {
                let text = self.input.source.get(span.range()).unwrap_or_default();
                self.builder.token(kind, text);
            }
            Piece::OpenDirective => self.builder.start_node(K::Directive),
            Piece::CloseDirective => self.builder.finish_node(),
            Piece::Token(index) => {
                if let Some(tok) = self.input.tokens.get(index) {
                    let text = self.input.source.get(tok.span.range()).unwrap_or_default();
                    self.builder.token(tok.kind, text);
                }
            }
        }
    }

    /// Adds the trivia before the current token to the current node.
    pub(super) fn flush(&mut self) {
        let until = self.current().map_or(self.input.pieces.len(), |t| t.piece);
        while self.emitted < until {
            if let Some(&piece) = self.input.pieces.get(self.emitted) {
                self.emit(piece);
            }
            self.emitted = self.emitted.saturating_add(1);
        }
    }

    pub(super) fn bump_as(&mut self, kind: K) {
        let Some(tok) = self.current() else {
            return;
        };
        let (span, piece) = (tok.span, tok.piece);
        self.flush();
        let text = self.input.source.get(span.range()).unwrap_or_default();
        self.builder.token(kind, text);
        self.emitted = piece.saturating_add(1);
        self.pos = self.pos.saturating_add(1);
        self.last_end = span.end;
        self.sync_keywords();
    }

    pub(super) fn bump(&mut self) {
        if let Some(kind) = self.current().map(|t| t.kind) {
            self.bump_as(kind);
        }
    }

    pub(super) fn start_node(&mut self, kind: K) {
        self.flush();
        self.builder.start_node(kind);
    }

    pub(super) fn checkpoint(&mut self) -> Checkpoint {
        self.flush();
        self.builder.checkpoint()
    }

    pub(super) fn finish_node(&mut self) {
        self.builder.finish_node();
    }

    /// The token that closes the `(` at token `open`, looking at most `cap` tokens on from it
    /// and stopping at any token whose kind `stop` holds; `None` when none closes it there.
    pub(super) fn closing_paren(&self, open: usize, stop: &[K], cap: usize) -> Option<usize> {
        let mut depth = 0_usize;
        for ahead in open..open.saturating_add(cap) {
            let kind = self.nth(ahead)?.kind;
            match kind {
                K::LParen => depth = depth.saturating_add(1),
                K::RParen => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(ahead);
                    }
                }
                _ if stop.contains(&kind) => return None,
                _ => {}
            }
        }
        None
    }

    /// The first token from token `from` on that is no `*`.
    pub(super) fn skip_stars(&self, from: usize) -> usize {
        let mut n = from;
        while self.nth(n).is_some_and(|t| t.kind == K::Star) {
            n = n.saturating_add(1);
        }
        n
    }
}
