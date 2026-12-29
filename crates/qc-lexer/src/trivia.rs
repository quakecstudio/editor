// SPDX-License-Identifier: GPL-3.0-or-later

//! What is passed over between tokens: white space and comments.

use qc_diag::{Code, Span};

use super::Lexer;
use super::dialect::{is_fteqcc_whitespace, is_whitespace};

impl Lexer<'_> {
    /// Whether the dialect reads `b` as white space (QC-2.1, FTEF-13.15).
    pub(super) const fn white(&self, b: u8) -> bool {
        self.dialect.is_whitespace(b)
    }

    /// Whether the byte at `at` is on a line that starts, after white space, with `#`: a
    /// directive's line (QC-9.1).
    pub(super) fn on_directive_line(&self, at: usize) -> bool {
        let before = self.text.get(..at).unwrap_or_default();
        let line = before
            .iter()
            .rposition(|&b| b == b'\n')
            .and_then(|nl| before.get(nl.saturating_add(1)..))
            .unwrap_or(before);
        line.iter().find(|&&b| !self.white(b)) == Some(&b'#')
    }

    /// Skips whitespace and comments (QC-2), as FTEQCC does in an FTEQCC dialect (FTEF-13.18).
    pub(super) fn skip_trivia(&mut self) {
        if self.dialect.has_fteqcc_extensions() {
            self.fte_skip_trivia();
            return;
        }
        loop {
            while self.peek(0).is_some_and(is_whitespace) {
                self.bump(1);
            }
            match (self.peek(0), self.peek(1)) {
                (Some(b'/'), Some(b'/')) => {
                    while self.peek(0).is_some_and(|b| b != b'\n') {
                        self.bump(1);
                    }
                }
                (Some(b'/'), Some(b'*')) => self.block_comment(),
                _ => return,
            }
        }
    }

    /// The white space and comments before a token, as FTEQCC's `QCC_PR_Lex` reads them
    /// (FTEF-13.18): first `QCC_PR_LexComment`, which reads white space up to and including the
    /// first line ending, a `//` comment up to its LF, the `//` comments of the lines right
    /// after it, and the first `/* */` comment; then `QCC_PR_LexWhitespace`, which reads the
    /// rest, a `//` comment ending at a LF or at a CR not before a LF (`qcc_islineending`). A
    /// `\` before a line break joins the lines and the reading starts again after it, as
    /// `QCC_PR_LexPunctuation` passes over them and calls `QCC_PR_Lex()` (FTEF-13.2).
    fn fte_skip_trivia(&mut self) {
        loop {
            self.fte_lex_comment();
            self.fte_lex_whitespace();
            match (self.peek(0), self.peek(1), self.peek(2)) {
                (Some(b'\\'), Some(b'\r'), Some(b'\n')) => self.bump(3),
                (Some(b'\\'), Some(b'\n' | b'\r'), _) => self.bump(2),
                _ => return,
            }
        }
    }

    /// FTEQCC's `qcc_islineending` at the current byte: a LF, or a CR not before a LF.
    fn at_line_ending(&self) -> bool {
        match self.peek(0) {
            Some(b'\n') => true,
            Some(b'\r') => self.peek(1) != Some(b'\n'),
            _ => false,
        }
    }

    /// `QCC_PR_LexComment`'s reading, up to where it calls `QCC_PR_LexWhitespace`.
    fn fte_lex_comment(&mut self) {
        let mut nl = false;
        loop {
            while self.peek(0).is_some_and(is_fteqcc_whitespace) {
                if self.at_line_ending() {
                    if nl {
                        self.bump(1);
                        return;
                    }
                    nl = true;
                } else {
                    self.bump(1);
                    nl = false;
                }
            }
            if nl {
                return;
            }
            match (self.peek(0), self.peek(1)) {
                (Some(b'/'), Some(b'/')) => {
                    while self.peek(0).is_some_and(|b| b != b'\n') {
                        self.bump(1);
                    }
                    // `pr_file_p++; QCC_PR_NewLine(false);`, which passes over the next line's
                    // spaces and tabs, so only other white space there, a VT, reads its `//` as
                    // this one's next line.
                    if self.peek(0) == Some(b'\n') {
                        self.bump(1);
                        while matches!(self.peek(0), Some(b' ' | b'\t')) {
                            self.bump(1);
                        }
                    }
                    nl = true;
                }
                // A `/* */` comment, which `QCC_PR_LexComment` reads only before any `//` one
                // and then stops, is left to `QCC_PR_LexWhitespace`, which reads it the same.
                _ => return,
            }
        }
    }

    /// `QCC_PR_LexWhitespace`'s reading.
    pub(super) fn fte_lex_whitespace(&mut self) {
        loop {
            while self.peek(0).is_some_and(is_fteqcc_whitespace) {
                self.bump(1);
            }
            match (self.peek(0), self.peek(1)) {
                (Some(b'/'), Some(b'/')) => {
                    while self.peek(0).is_some() && !self.at_line_ending() {
                        self.bump(1);
                    }
                    self.bump(1);
                }
                (Some(b'/'), Some(b'*')) => self.fte_block_comment(),
                _ => return,
            }
        }
    }

    /// An FTEQCC `/* */` comment at its `/` (FTEF-13.18): its `*/` is looked for from the byte
    /// after the `*` (`pr_file_p+=1; do { pr_file_p++; ... } while (pr_file_p[0] != '*' ||
    /// pr_file_p[1] != '/');`), so `/*/` opens a comment that runs on; a `/*` inside it is the
    /// warning "\"/*\" inside comment" (`WARN_NESTEDCOMMENT`, F325); and with no `*/` it is
    /// "EOF inside comment", at the `/*`.
    fn fte_block_comment(&mut self) {
        let start = self.pos;
        let body = self.pos.saturating_add(2);
        let rest = self.text.get(body..).unwrap_or_default();
        let close = rest.windows(2).position(|w| w == b"*/");
        // A `/*` that starts at a byte the loop checks: from the one after the opening `*`, so
        // its `*` may be the closing `*/`'s.
        let checked = rest
            .get(..close.map_or(rest.len(), |at| at.saturating_add(1)))
            .unwrap_or_default();
        for (at, _) in checked.windows(2).enumerate().filter(|(_, w)| *w == b"/*") {
            let at = body.saturating_add(at);
            self.error(
                Code::W0112,
                "\"/*\" inside comment",
                Span::new(at, at.saturating_add(2)),
            );
        }
        match close {
            Some(at) => self.pos = body.saturating_add(at).saturating_add(2),
            None => {
                self.pos = self.text.len();
                self.error(
                    Code::E0501,
                    "EOF inside comment",
                    Span::new(start, start.saturating_add(2)),
                );
            }
        }
    }

    /// A `/*` comment ends at the first `*/` found from the `*` of the `/*` (QC-2.3), so `/*/`
    /// is a whole comment. One with no end is an error at the `/*` (QC-27.2).
    fn block_comment(&mut self) {
        let start = self.pos;
        let body = self.pos.saturating_add(1);
        let close = self
            .text
            .get(body..)
            .unwrap_or_default()
            .windows(2)
            .position(|w| w == b"*/");
        if let Some(at) = close {
            self.pos = body.saturating_add(at).saturating_add(2);
        } else {
            self.pos = self.text.len();
            self.error(
                Code::E0501,
                "unterminated comment",
                Span::new(start, start.saturating_add(2)),
            );
        }
    }
}
