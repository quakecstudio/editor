// SPDX-License-Identifier: GPL-3.0-or-later

//! What stands between quotes: strings, vectors and character constants.

use qc_diag::{Code, Span};

use super::convert::int_to_f32;
use super::flags::LexFlag;
use super::token::TokenKind;
use super::{Lexer, fte_string};

impl Lexer<'_> {
    /// A vanilla string literal (QC-6); an FTEQCC one is [`Self::fte_string`]'s.
    pub(super) fn string(&mut self) {
        let start = self.pos;
        self.bump(1);
        let mut contents = Vec::new();
        loop {
            match self.peek(0) {
                None => {
                    self.error(Code::E0101, "EOF inside quote", Span::new(start, self.pos));
                    break;
                }
                Some(b'\n') => {
                    self.error(
                        Code::E0102,
                        "newline inside quote",
                        Span::new(start, self.pos),
                    );
                    break;
                }
                Some(b'"') => {
                    self.bump(1);
                    break;
                }
                Some(b'\\') => {
                    let escape = self.pos;
                    self.bump(1);
                    match self.peek(0) {
                        None => {
                            self.error(Code::E0101, "EOF inside quote", Span::new(start, self.pos));
                            break;
                        }
                        Some(b'n') => {
                            contents.push(b'\n');
                            self.bump(1);
                        }
                        Some(b'"') => {
                            contents.push(b'"');
                            self.bump(1);
                        }
                        // The line break is left for the next turn, which reports it.
                        Some(b'\n') => self.error(
                            Code::E0103,
                            "Unknown escape char",
                            Span::new(escape, self.pos),
                        ),
                        Some(_) => {
                            self.bump(1);
                            self.error(
                                Code::E0103,
                                "Unknown escape char",
                                Span::new(escape, self.pos),
                            );
                        }
                    }
                }
                Some(b) => {
                    contents.push(b);
                    self.bump(1);
                }
            }
        }
        self.check_length(contents.len(), Span::new(start, self.pos));
        self.push(TokenKind::String(contents), start);
    }

    /// A vector literal (QC-5).
    ///
    /// In an FTEQCC dialect a quote also holds a character constant, `'a'` or `'\n'`, whose
    /// value is the character's code, and a vector may have two components, `'8 8'`, the
    /// third 0 (FTEF-13.3).
    pub(super) fn vector(&mut self) {
        let start = self.pos;
        if self.dialect.has_fteqcc_extensions()
            && let Some(value) = self.character()
        {
            self.push(TokenKind::Float(value), start);
            return;
        }
        self.bump(1);
        let mut value = [0.0_f32; 3];
        let fteqcc = self.dialect.has_fteqcc_extensions();
        // FTEF-13.23: `QCC_PR_LexWhitespace (false);` before the first component, and after each,
        // not `QCC_PR_LexComment`.
        if fteqcc {
            self.fte_lex_whitespace();
        }
        for (index, component) in value.iter_mut().enumerate() {
            if fteqcc && index == 2 && self.peek(0) == Some(b'\'') {
                // FTEF-13.22: `QCC_PR_ParseWarning (WARN_FTE_SPECIFIC, "2d vector");`.
                self.error(
                    Code::W0120,
                    "2d vector",
                    Span::new(start, self.pos.saturating_add(1)),
                );
                break;
            }
            if self.peek(0).is_some() {
                *component = self.number();
            }
            if fteqcc {
                self.fte_lex_whitespace();
            } else {
                self.skip_trivia();
            }
        }
        if self.peek(0) == Some(b'\'') {
            self.bump(1);
        } else {
            self.error(Code::E0104, "Bad vector", Span::new(start, self.pos));
        }
        self.push(TokenKind::Vector(value), start);
    }

    /// An FTEQCC character constant at a `'` (FTEF-13.3), as `QCC_PR_LexVector` reads one:
    /// `'\c'`, an escape read as a string's is, errors included (FTEF-13.27); one byte and a
    /// closing `'`; or a UTF-8 sequence. The value of the float token it is, the character's
    /// code; `None`, consuming nothing, when the quote holds a vector.
    fn character(&mut self) -> Option<f32> {
        let start = self.pos;
        let (first, second) = (self.peek(1)?, self.peek(2));
        let code = if first == b'\\' {
            let escape = start.saturating_add(1);
            self.bump(2);
            // FTEQCC stops at "EOF inside quote", before it looks for the closing `'`.
            let code = self.fte_escape(start, escape);
            if self.peek(0) == Some(b'\'') {
                self.bump(1);
            } else if code.is_some() {
                self.error(
                    Code::E0104,
                    "Bad character constant",
                    Span::new(start, self.pos),
                );
            }
            code.unwrap_or(0)
        } else if first >= 0x80 {
            // FTEF-13.14: `pr_file_p+=b+1;` skips the sequence and one byte more, unread; a
            // byte that starts no sequence is `0xFFFD` and is skipped alone.
            let rest = self.text.get(start.saturating_add(1)..).unwrap_or_default();
            let (code, skip) = match fte_string::utf8_check(rest) {
                Some((code, len)) => (code, len.saturating_add(2)),
                None => (0xfffd, 2),
            };
            self.bump(skip);
            if self.qccx_char() {
                // FTEF-12.12: `pr_immediate._int` keeps the code, the float its bits.
                self.denormal(start, "char constant: denormal");
                return Some(f32::from_bits(code));
            }
            code
        } else if second == Some(b'\'') {
            self.bump(3);
            if self.qccx_char() {
                // FTEF-12.12: `pr_immediate._int = pr_file_p[0];`, a signed `char`.
                self.denormal(start, "char constant: denormal");
                let bits = i32::from(i8::from_le_bytes([first]));
                return Some(f32::from_bits(bits.cast_unsigned()));
            }
            u32::from(first)
        } else {
            return None;
        };
        Some(int_to_f32(i64::from(code)))
    }

    /// Whether a character constant is QCCX's float of an `int`'s bits: `flag_qccx` without
    /// `flag_assume_integer`, which makes it an integer first (FTEF-12.12).
    const fn qccx_char(&self) -> bool {
        self.qccx() && !self.flags.has(LexFlag::AssumeInt)
    }
}
