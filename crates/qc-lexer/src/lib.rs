// SPDX-License-Identifier: GPL-3.0-or-later

//! The QuakeC lexer, for the dialect of id's `qcc` and the FTEQCC dialects.
//!
//! Splits one source file into tokens with byte spans, as id's `qcc` splits it
//! (`docs/spec/language.md`, QC-1 to QC-8). Every name is a [`TokenKind::Name`]: no name is
//! reserved, and the parser decides where a word is a keyword (QC-3.2). `$` commands are
//! lexed here, as `qcc` does, but frame macro references are resolved by the preprocessor,
//! which keeps the frame list of each source file (QC-8.3). Lexical errors are reported as
//! [`Diagnostic`]s with the codes of `docs/spec/language-diagnostics.md`, and lexing always
//! runs to the end of the file.
//!
//! This crate is written from the spec, not ported: the spec's test vectors were recorded
//! against id's `qcc` and the tests here check them.

mod atof;
mod directive;
mod flags;
mod fte_string;
mod ngraph;

#[cfg(test)]
mod tests;

mod convert;
mod dialect;
mod frame;
mod literal;
mod name;
mod number;
mod punct;
mod token;
mod trivia;

pub use convert::int_to_f32;
pub use dialect::{Dialect, is_fteqcc_whitespace, is_name_char, is_name_start, is_whitespace};
pub use punct::Punct;
pub use token::{FrameCommand, FrameName, Lexed, Token, TokenKind};

pub use atof::atof;
pub use directive::{Directive, Pragma};
pub use flags::{LexFlag, LexFlags};
pub use fte_string::fteqcc_string_bytes;
// The diagnostic vocabulary lives in `qc-diag`; re-exported here so code written against
// `qc_lexer::{Code, Diagnostic, Span}` keeps compiling.
pub use qc_diag::{Code, Diagnostic, Severity, Span};

/// Longest token `qcc` holds, including its terminating NUL.
///
/// `QC_MAX_TOKEN` in QC-3, from `pr_token[2048]` in `qcc/pr_lex.c`. A token of more than
/// `QC_MAX_TOKEN - 1` bytes is an error (QC-27.4).
pub(crate) const QC_MAX_TOKEN: usize = 2048;

/// Longest token FTEQCC holds, including its terminating NUL.
///
/// `FTEQCC_MAX_TOKEN` in FTEF-13, from `char pr_token[8192];` in `qcc_pr_lex.c`: a string of
/// more than `FTEQCC_MAX_TOKEN - 1` bytes is FTEQCC's "String length exceeds 8191", and a name
/// or number that long runs past FTEQCC's buffer (FTEF-13.20).
pub(crate) const FTEQCC_MAX_TOKEN: usize = 8192;

/// The most bytes FTEQCC's `QCC_PR_LexMacroName` takes for a frame macro word,
/// `sizeof(qcc_token)-1`; a 1024th is "token exceeds 1023 chars" (FTEF-14.66).
pub const FTEQCC_MAX_WORD: usize = 1023;

/// Longest frame name id's `qcc` can store, without its NUL.
///
/// `QC_MAX_FRAME_NAME` in QC-8, from `pr_framemacros[MAX_FRAMES][16]` in `qcc/pr_lex.c`.
pub(crate) const QC_MAX_FRAME_NAME: usize = 15;

/// Splits `source` into tokens, in the vanilla dialect.
///
/// Implements QC-1, QC-2, QC-3.1, QC-4, QC-5, QC-6, QC-7 and the lexical part of QC-8, with
/// the divergences QC-27.2, QC-27.4, QC-27.5, QC-27.6 and QC-27.14. Never fails: an error is
/// reported and lexing carries on after it. Equivalent to
/// [`lex_with`]`(source, Dialect::Vanilla)`.
#[must_use]
pub fn lex(source: &[u8]) -> Lexed {
    lex_with(source, Dialect::Vanilla)
}

/// Splits `source` into tokens in `dialect`.
///
/// With [`Dialect::Vanilla`] the output is byte for byte what [`lex`] produces. A dialect
/// with FTEQCC extensions ([`Dialect::has_fteqcc_extensions`]) also lexes the FTEQCC
/// punctuation of `Punct::FTEQCC_TABLE` (`docs/spec/dialect-fteqcc-rerelease.md`, FTE-5 to
/// FTE-8, FTE-19.1), a number that starts with `.` or ends with an `f` suffix (FTE-20.1,
/// FTE-20.2), and the further string escapes of FTE-20.4; and the full dialect's tokens of
/// `docs/spec/dialect-fteqcc.md`: `::`, line continuations, character constants and
/// two-component vectors, every escape, and FTEQCC's number forms (FTEF-3, FTEF-13). Every
/// other rule is the same.
#[must_use]
pub fn lex_with(source: &[u8], dialect: Dialect) -> Lexed {
    lex_flagged(source, dialect, LexFlags::default(), &|_| None)
}

/// [`lex_with`] with FTEQCC's compiler flags `flags` (FTEF-12.12), which an FTEQCC dialect reads;
/// the vanilla dialect reads none. Under `macroinstrings`, `macros` gives the text of the macro a
/// name names, `None` when there is none.
#[must_use]
pub fn lex_flagged(
    source: &[u8],
    dialect: Dialect,
    flags: LexFlags,
    macros: &dyn Fn(&[u8]) -> Option<Vec<u8>>,
) -> Lexed {
    lex_marked(source, dialect, &[(0, flags)], macros)
}

/// [`lex_flagged`] of a text whose flags change: each mark is the byte the flags hold from and
/// the flags, in order, the text before the first under the default flags (FTEF-12.12). The
/// text is lexed in one pass, so a string joined across a mark (QC-13) and whether a token starts
/// a line are as they are with no mark there; the flags change before the first token at or
/// after a mark's byte.
#[must_use]
pub fn lex_marked(
    source: &[u8],
    dialect: Dialect,
    marks: &[(usize, LexFlags)],
    macros: &dyn Fn(&[u8]) -> Option<Vec<u8>>,
) -> Lexed {
    let text = source
        .iter()
        .position(|&b| b == 0)
        .and_then(|nul| source.get(..nul))
        .unwrap_or(source);
    // GMQ-29: GMQCC reads digraphs and trigraphs as the bytes they stand for; the tokens of the
    // translated text are given the spans of the source they were read from.
    let translated = (dialect == Dialect::Gmqcc)
        .then(|| ngraph::Translated::of(text))
        .flatten();
    let Some(translated) = translated else {
        return Lexer::new(text, dialect, marks, macros).lexed();
    };
    let marks: Vec<(usize, LexFlags)> = marks
        .iter()
        .map(|&(at, flags)| (translated.translated_offset(at), flags))
        .collect();
    let mut lexed = Lexer::new(&translated.text, dialect, &marks, macros).lexed();
    for token in &mut lexed.tokens {
        token.span = translated.source_span(token.span);
    }
    for diagnostic in &mut lexed.diagnostics {
        diagnostic.span = translated.source_span(diagnostic.span);
    }
    lexed
}

struct Lexer<'a> {
    text: &'a [u8],
    pos: usize,
    dialect: Dialect,
    /// FTEQCC's compiler flags the lexer reads (FTEF-12.12).
    flags: LexFlags,
    /// The flag changes not yet reached: each the byte the flags hold from, and the flags.
    marks: &'a [(usize, LexFlags)],
    /// The text of the macro a name names, for `macroinstrings` (FTEF-12.12).
    macros: &'a dyn Fn(&[u8]) -> Option<Vec<u8>>,
    out: Lexed,
    /// Under FTEQCC, the bytes of the string parts read together so far, which
    /// `QCC_PR_LexString` joins into one token (FTEF-13.20).
    joined: usize,
}

impl<'a> Lexer<'a> {
    fn new(
        text: &'a [u8],
        dialect: Dialect,
        marks: &'a [(usize, LexFlags)],
        macros: &'a dyn Fn(&[u8]) -> Option<Vec<u8>>,
    ) -> Self {
        Self {
            text,
            pos: 0,
            dialect,
            flags: LexFlags::default(),
            marks,
            macros,
            out: Lexed::default(),
            joined: 0,
        }
    }

    /// The tokens and diagnostics of the whole text.
    fn lexed(mut self) -> Lexed {
        self.run();
        self.out
    }

    fn peek(&self, ahead: usize) -> Option<u8> {
        self.text.get(self.pos.checked_add(ahead)?).copied()
    }

    fn bump(&mut self, n: usize) {
        self.pos = self.pos.saturating_add(n).min(self.text.len());
    }

    fn bytes(&self, span: Span) -> &[u8] {
        self.text.get(span.range()).unwrap_or_default()
    }

    fn error(&mut self, code: Code, message: impl Into<String>, span: Span) {
        self.out.diagnostics.push(Diagnostic {
            code,
            message: message.into(),
            span,
        });
    }

    /// A token of `len` bytes at `span` longer than the dialect's token buffer holds: id's
    /// `pr_token[2048]` (QC-27.4), FTEQCC's `pr_token[8192]` (FTEF-13.20).
    fn check_length(&mut self, len: usize, span: Span) {
        let max = if self.dialect.has_fteqcc_extensions() {
            FTEQCC_MAX_TOKEN
        } else {
            QC_MAX_TOKEN
        };
        if len > max.saturating_sub(1) {
            self.error(Code::E0502, "token too long", span);
        }
    }

    fn push(&mut self, kind: TokenKind, start: usize) {
        let span = Span::new(start, self.pos);
        let line_start = self
            .text
            .get(..start)
            .unwrap_or_default()
            .iter()
            .rev()
            .take_while(|&&b| b != b'\n')
            .all(|&b| self.white(b));
        self.out.tokens.push(Token {
            kind,
            span,
            line_start,
        });
    }

    fn run(&mut self) {
        loop {
            self.apply_marks();
            self.skip_trivia();
            self.apply_marks();
            let Some(c) = self.peek(0) else { return };
            let start = self.pos;
            // FTEF-13.7: an `L` prefix is read only after another part of a string, which a
            // directive's string (an `#include` file, a `#warning` text) is not.
            let joins = self.out.tokens.last().is_some_and(|last| {
                let same_line = !self.bytes(Span::new(last.span.end, start)).contains(&b'\n');
                matches!(last.kind, TokenKind::String(_))
                    && (same_line || !self.on_directive_line(last.span.start))
            });
            let fte_string = self
                .dialect
                .has_fteqcc_extensions()
                .then(|| self.fte_string_prefix(joins))
                .flatten();
            let qccx_join = self.qccx() && joins && c == b':';
            let qccx_immediate = self.qccx()
                && c == b'%'
                && self
                    .peek(1)
                    .is_some_and(|b| b == b'-' || b.is_ascii_digit());
            if qccx_join {
                // FTEF-12.12: `if (flag_qccx && *pr_file_p == ':') { pr_file_p++;
                // pr_token[len++] = 0; continue; }`, a NUL in the string being read.
                self.bump(1);
                self.joined = self.joined.saturating_add(1);
                self.push(TokenKind::String(vec![0]), start);
            } else if qccx_immediate {
                self.denormal_immediate();
            } else if let Some(prefix) = fte_string {
                self.fte_string(prefix, joins);
            } else if c == b'"' {
                self.string();
            } else if c == b'\'' {
                self.vector();
            } else if c.is_ascii_digit()
                || (c == b'-' && self.peek(1).is_some_and(|d| d.is_ascii_digit()))
                // FTE-20.1: in FTEQCC a `.` before a digit starts a number, `.5`.
                || (self.dialect.has_fteqcc_extensions()
                    && c == b'.'
                    && self.peek(1).is_some_and(|d| d.is_ascii_digit()))
            {
                let value = if self.dialect.has_fteqcc_extensions() {
                    self.fteqcc_number()
                } else {
                    self.number()
                };
                self.push(TokenKind::Float(value), start);
            } else if self.dialect.has_fteqcc_extensions() && (is_name_start(c) || c >= 0x80) {
                self.fte_name();
            } else if is_name_start(c) {
                self.name();
            } else if c == b'$' {
                self.dollar();
            } else {
                self.punctuation();
            }
        }
    }

    /// Takes the flags of each mark at or before where reading stands (FTEF-12.12).
    fn apply_marks(&mut self) {
        while let Some((&(at, flags), rest)) = self.marks.split_first() {
            if at > self.pos {
                break;
            }
            self.flags = flags;
            self.marks = rest;
        }
    }
}
