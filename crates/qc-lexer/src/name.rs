// SPDX-License-Identifier: GPL-3.0-or-later

//! Names, and the words and texts read as names are.

use qc_diag::{Code, Span};

use super::dialect::{is_fteqcc_whitespace, is_name_char};
use super::directive::Directive;
use super::punct::Punct;
use super::token::TokenKind;
use super::{FTEQCC_MAX_WORD, Lexer, fte_string};

impl Lexer<'_> {
    /// A name (QC-3.1).
    pub(super) fn name(&mut self) {
        let start = self.pos;
        while self.peek(0).is_some_and(is_name_char) {
            self.bump(1);
        }
        self.push_name(start);
    }

    /// Pushes the name from `start` to the current byte, and after the name of an FTEQCC
    /// `#warning`, `#error` or `#message` its raw text (FTEF-14.38).
    fn push_name(&mut self, start: usize) {
        let span = Span::new(start, self.pos);
        self.check_length(span.end.saturating_sub(start), span);
        let name: String = qs_bytes::latin1(self.bytes(span));
        let message = self.dialect.has_fteqcc_extensions()
            && matches!(
                Directive::from_word(&name),
                Some(Directive::Warning | Directive::Error | Directive::Message)
            )
            && self.out.tokens.last().is_some_and(|t| {
                t.kind == TokenKind::Punct(Punct::Hash)
                    && t.line_start
                    && !self.bytes(Span::new(t.span.end, start)).contains(&b'\n')
            });
        self.push(TokenKind::Name(name), start);
        if message {
            self.message_text();
        }
    }

    /// A name in an FTEQCC dialect, as `QCC_PR_LexName` reads it (FTEF-13.16): from a letter,
    /// `_` or a byte of 0x80 or more, each character a UTF-8 sequence `utf8_check` reads, while
    /// the next byte is a letter, a digit, `_` or a byte of 0x80 or more. A byte that starts no
    /// sequence is "Invalid UTF-8 code sequence before WORD. Lead byte was 0xNN", WORD the bytes
    /// up to white space after the next byte that starts one, or "... at end of line" when only
    /// white space stands between that byte and the line's end; no token is made, and reading
    /// goes on at that byte, as FTEQCC leaves `pr_file_p` there.
    pub(super) fn fte_name(&mut self) {
        let start = self.pos;
        loop {
            let rest = self.text.get(self.pos..).unwrap_or_default();
            let Some((_, len)) = fte_string::utf8_check(rest) else {
                self.invalid_utf8(start);
                return;
            };
            self.bump(len);
            let more = self.peek(0).is_some_and(|b| is_name_char(b) || b >= 0x80);
            if !more {
                break;
            }
        }
        self.push_name(start);
    }

    /// The error of a byte that starts no UTF-8 sequence in an FTEQCC name begun at `start`
    /// (FTEF-13.16), the byte current.
    fn invalid_utf8(&mut self, start: usize) {
        let lead = self.peek(0).unwrap_or(0);
        self.bump(1);
        while self.peek(0).is_some()
            && fte_string::utf8_check(self.text.get(self.pos..).unwrap_or_default()).is_none()
        {
            self.bump(1);
        }
        let resume = self.pos;
        let mut at = resume;
        while self
            .text
            .get(at)
            .is_some_and(|&b| is_fteqcc_whitespace(b) && b != b'\n')
        {
            at = at.saturating_add(1);
        }
        let message = if self.text.get(at).is_none_or(|&b| b == b'\n') {
            format!("Invalid UTF-8 code sequence at end of line. Lead byte was {lead:#x}")
        } else {
            let end = self
                .text
                .get(at..)
                .unwrap_or_default()
                .iter()
                .position(|&b| is_fteqcc_whitespace(b))
                .map_or(self.text.len(), |len| at.saturating_add(len));
            let word = self.word_text(Span::new(at, end));
            format!("Invalid UTF-8 code sequence before {word}. Lead byte was {lead:#x}")
        };
        self.error(Code::E0123, message, Span::new(start, resume));
    }

    /// The rest of a `#warning`, `#error` or `#message` line, read raw as FTEQCC reads it
    /// (FTEF-14.38): a string token of its bytes, blanks before it skipped, up to the line
    /// break. Nothing when the line ends at once.
    fn message_text(&mut self) {
        while self.peek(0).is_some_and(|b| b == b' ' || b == b'\t') {
            self.bump(1);
        }
        let start = self.pos;
        while self.peek(0).is_some_and(|b| b != b'\n' && b != b'\r') {
            self.bump(1);
        }
        if self.pos > start {
            let text = self.bytes(Span::new(start, self.pos)).to_vec();
            self.push(TokenKind::String(text), start);
        }
    }

    /// The next word on the line, as `PR_SimpleGetToken` reads it: blanks skipped, then bytes
    /// up to whitespace, `,` or `;`. `None` at the end of the line (QC-8.1).
    pub(super) fn word(&mut self) -> Option<Span> {
        while let Some(b) = self.peek(0) {
            if b == b'\n' {
                return None;
            }
            if !self.white(b) {
                break;
            }
            self.bump(1);
        }
        self.peek(0)?;
        let start = self.pos;
        while self
            .peek(0)
            .is_some_and(|b| !self.white(b) && b != b',' && b != b';')
        {
            self.bump(1);
        }
        Some(Span::new(start, self.pos))
    }

    pub(super) fn word_text(&self, span: Span) -> String {
        qs_bytes::latin1(self.bytes(span))
    }

    /// The next frame macro word on the line, as FTEQCC's `QCC_PR_LexMacroName` reads it
    /// (FTEF-18.13): whitespace skipped, then the bytes above `' '` (as a signed `char`) up to
    /// `,`, `;`, `&`, `|`, `(`, `)`, `]` or `..`. `None`, taking nothing more, at the end of the
    /// line, at a comment, or when no byte is taken.
    pub(super) fn macro_name(&mut self) -> Option<Span> {
        while let Some(b) = self.peek(0) {
            if b == b'\n' {
                return None;
            }
            if !matches!(b, b' ' | b'\r' | b'\t' | 0x0b) {
                break;
            }
            self.bump(1);
        }
        // The comment is left for the main loop, which skips it as trivia (QC-2).
        if self.peek(0) == Some(b'/') && matches!(self.peek(1), Some(b'/' | b'*')) {
            return None;
        }
        let start = self.pos;
        while let Some(b) = self.peek(0) {
            let stop = !(0x21..0x80).contains(&b)
                || matches!(b, b',' | b';' | b'&' | b'|' | b')' | b'(' | b']')
                || (b == b'.' && self.peek(1) == Some(b'.'));
            if stop {
                break;
            }
            self.bump(1);
        }
        // FTEF-14.66: `if (i == sizeof(qcc_token)-1) QCC_Error (ERR_INTERNAL, "token exceeds
        // %i chars", i);`, before a 1024th byte.
        if self.pos.saturating_sub(start) > FTEQCC_MAX_WORD {
            let span = Span::new(start, self.pos);
            self.error(Code::E0502, "token exceeds 1023 chars", span);
        }
        (self.pos > start).then(|| Span::new(start, self.pos))
    }
}
