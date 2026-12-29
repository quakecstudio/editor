// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_cmdlib.c, QCC_COM_Parse2

//! The words of a macro's body and arguments, as FTEQCC splits them, and where strings, comments and
//! parentheses end.

use qc_lexer::{is_fteqcc_whitespace, is_name_char, is_name_start};

use crate::fte_directive::{Gap, byte_at, whitespace};

/// A block comment's `/*` and `*/`, past which its end is.
pub(super) const COMMENT_MARKS: usize = 4;

/// The most bytes of a token `QCC_COM_Parse2` keeps: its `qcc_token` is `char qcc_token[1024]`
/// and it stores a byte only `if (len < sizeof(qcc_token)-1)` (FTEF-14.25).
const FTE_MAX_TOKEN: usize = 1023;

/// Where the skip over a string that `QCC_PR_ExpandPreProcessorMacro` makes from the `"` at `at`
/// stops: `do { pr_file_p++; } while( (pr_file_p[-1] == '\\' || pr_file_p[0] != '\"') &&
/// *pr_file_p && *pr_file_p != '\n' );`, at the next `"` with no `\` right before it (a `\\`
/// before it included), at a line break, or at the end of the text (FTEF-14.22).
pub(super) fn string_end(text: &[u8], mut at: usize) -> usize {
    loop {
        let before = text.get(at).copied();
        at = at.saturating_add(1);
        match byte_at(text, at) {
            None | Some(b'\n') => return at,
            Some(b'"') if before != Some(b'\\') => return at,
            Some(_) => {}
        }
    }
}

/// The end of the string at `at` as `QCC_PR_ExpandPreProcessorMacro` copies it, its closing
/// `"` included when [`string_end`] stopped at one.
pub(super) fn copied_string_end(text: &[u8], at: usize) -> usize {
    let end = string_end(text, at);
    if byte_at(text, end) == Some(b'"') {
        end.saturating_add(1)
    } else {
        end.min(text.len())
    }
}

/// A token as `QCC_COM_Parse2` reads it.
pub(super) struct Word {
    /// `qcc_token`: the token's bytes, a string's with its escapes read and no quotes.
    pub(super) token: Vec<u8>,
    /// Where the token starts.
    pub(super) start: usize,
    /// Where reading goes on.
    pub(super) next: usize,
    /// Whether `token` is the text's bytes from `start`: every token but a string.
    pub(super) verbatim: bool,
}

/// `QCC_COM_Parse2`: after white space and `//` comments from `at`, a string (its escapes
/// `\"`, `\\` and `\n` read, reading going on one byte past its closing `"`), a number (digits
/// and `.`, or `0x` and hex digits and `.`), a word (a letter or `_`, then letters, digits and
/// `_`), or one byte; each token kept to its first 1023 bytes (FTEF-14.25). `None` at the end of
/// the text.
pub(super) fn parse2(text: &[u8], mut at: usize) -> Option<Word> {
    loop {
        while byte_at(text, at).is_some_and(is_fteqcc_whitespace) {
            at = at.saturating_add(1);
        }
        let byte = byte_at(text, at)?;
        if byte != b'/' || text.get(at.saturating_add(1)) != Some(&b'/') {
            break;
        }
        while byte_at(text, at).is_some_and(|b| b != b'\n') {
            at = at.saturating_add(1);
        }
    }
    let start = at;
    let first = byte_at(text, at)?;
    let mut token = Vec::new();
    let keep = |token: &mut Vec<u8>, byte: u8| {
        if token.len() < FTE_MAX_TOKEN {
            token.push(byte);
        }
    };
    let continues: fn(u8) -> bool = if first == b'"' {
        at = at.saturating_add(1);
        loop {
            let byte = byte_at(text, at).unwrap_or(0);
            at = at.saturating_add(1);
            let byte = match (byte, text.get(at).copied()) {
                (b'\\', Some(escaped @ (b'"' | b'\\'))) => {
                    at = at.saturating_add(1);
                    escaped
                }
                (b'\\', Some(b'n')) => {
                    at = at.saturating_add(1);
                    b'\n'
                }
                (b'"' | 0, _) => break,
                (byte, _) => byte,
            };
            keep(&mut token, byte);
        }
        return Some(Word {
            token,
            start,
            next: at.saturating_add(1),
            verbatim: false,
        });
    } else if first == b'0' && text.get(at.saturating_add(1)) == Some(&b'x') {
        keep(&mut token, b'0');
        at = at.saturating_add(1);
        |b: u8| b.is_ascii_hexdigit() || b == b'.'
    } else if first.is_ascii_digit() {
        |b: u8| b.is_ascii_digit() || b == b'.'
    } else if is_name_start(first) {
        is_name_char
    } else {
        token.push(first);
        return Some(Word {
            token,
            start,
            next: at.saturating_add(1),
            verbatim: true,
        });
    };
    // The byte at `at` is the token's first, or the `x` of `0x`.
    let mut byte = byte_at(text, at).unwrap_or(first);
    loop {
        keep(&mut token, byte);
        at = at.saturating_add(1);
        match byte_at(text, at).filter(|&next| continues(next)) {
            Some(next) => byte = next,
            None => break,
        }
    }
    Some(Word {
        token,
        start,
        next: at,
        verbatim: true,
    })
}

/// GMQ-21.7: the end of the comment at `at` in `bytes`: a line comment's line break, which a
/// directive after it may follow, or the byte after a block comment's `*/`; `None` for a block
/// comment that is not closed.
pub(super) fn comment_end(bytes: &[u8], at: usize) -> Option<usize> {
    if byte_at(bytes, at.saturating_add(1)) == Some(b'/') {
        return Some(
            (at..bytes.len())
                .find(|&i| byte_at(bytes, i) == Some(b'\n'))
                .unwrap_or(bytes.len()),
        );
    }
    bytes
        .get(at.saturating_add(2)..)
        .and_then(|rest| rest.windows(2).position(|w| w == b"*/"))
        .map(|end| at.saturating_add(end).saturating_add(COMMENT_MARKS))
}

/// Whether `bytes` hold no token: only white space and comments (GMQ-21.7).
pub(super) fn no_tokens(bytes: &[u8]) -> bool {
    let mut at = 0_usize;
    while let Some(byte) = byte_at(bytes, at) {
        if byte.is_ascii_whitespace() {
            at = at.saturating_add(1);
        } else if byte == b'/' && matches!(byte_at(bytes, at.saturating_add(1)), Some(b'/' | b'*'))
        {
            match comment_end(bytes, at) {
                Some(end) => at = end,
                None => return true,
            }
        } else {
            return false;
        }
    }
    true
}

/// The offset of the `)` that closes the `(` at `open` in `bytes`, past the strings and
/// comments between.
pub(super) fn matching_paren(bytes: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0_usize;
    let mut at = open;
    while let Some(byte) = byte_at(bytes, at) {
        match byte {
            b'"' => {
                at = copied_string_end(bytes, at);
                continue;
            }
            b'/' if matches!(byte_at(bytes, at.saturating_add(1)), Some(b'/' | b'*')) => {
                at = match whitespace(bytes, at) {
                    Gap::Text(end) | Gap::LineStart(end) => end.max(at.saturating_add(1)),
                    Gap::Unclosed(_) => return None,
                };
                continue;
            }
            b'(' => depth = depth.saturating_add(1),
            b')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
        at = at.saturating_add(1);
    }
    None
}

/// Whether `byte` ends the word `QCC_PR_CheckCompConst` reads as a macro's name
/// (FTEF-14.13): a NUL, white space (`qcc_iswhite`: space, CR, LF, tab and vertical tab) or
/// one of `)(+-*/|&=^~[]"{};:<>,.#`.
pub(crate) fn ends_word(byte: u8) -> bool {
    const STOPS: &[u8] = b")(+-*/|&=^~[]\"{};:<>,.#";
    byte == 0 || is_fteqcc_whitespace(byte) || STOPS.contains(&byte)
}
