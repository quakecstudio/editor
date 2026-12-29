// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_SimpleGetToken, QCC_PR_SimpleGetString, QCC_PR_LexInteger
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_cmdlib.c, QCC_COM_Parse

//! The words, strings and numbers of a directive, and FTEQCC's errors for them.

use std::ops::Range;

use qc_lexer::{FTEQCC_MAX_WORD, is_fteqcc_whitespace};

use super::scan::byte_at;
use crate::cond;

/// FTEQCC's error for a word or string past [`FTEQCC_MAX_WORD`] bytes, which
/// `QCC_PR_SimpleGetToken` and `QCC_PR_SimpleGetString` give with `QCC_Error` (FTEF-14.66).
pub(crate) const WORD_TOO_LONG: &str = "token exceeds 1023 chars";

/// This profile's error for a `#pragma` whose name or text FTEQCC's `char msg[1024]` cannot
/// hold, which the pinned build aborts at (FTEF-14.66).
const PRAGMA_TOO_LONG: &str = "#pragma name or text longer than FTEQCC's 1023 bytes";

/// FTEQCC's error for a line break in a string `QCC_PR_SimpleGetString` reads (FTEF-14.66).
const NEW_LINE_IN_STRING: &str = "new line inside string";

/// Why FTEQCC stops reading a directive or its condition: each a `QCC_Error` or
/// `QCC_PR_ParseError` of FTEQCC's, with its text (FTEF-14.66).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    /// A word of 1024 bytes or more.
    WordTooLong,
    /// A `#pragma` name or text of 1024 bytes or more.
    PragmaTooLong,
    /// A line break inside a string.
    NewLineInString,
    /// `#include` followed by neither `"` nor `<`.
    IncludeNotString,
    /// An `#include` name the line ends in.
    IncludeOverLine,
    /// A `#if` bracket that is not closed.
    UnclosedBracket,
    /// A `defined(` that is not closed.
    UnclosedDefined,
    /// A `#if` condition the line ends in.
    UnexpectedEndOfLine,
}

impl Fault {
    /// FTEQCC's text for it.
    pub(crate) const fn message(self) -> &'static str {
        match self {
            Self::WordTooLong => WORD_TOO_LONG,
            Self::PragmaTooLong => PRAGMA_TOO_LONG,
            Self::NewLineInString => NEW_LINE_IN_STRING,
            Self::IncludeNotString => "Not a string literal (on a #include)",
            Self::IncludeOverLine => "#include continued over line boundry",
            Self::UnclosedBracket => "unclosed bracket condition",
            Self::UnclosedDefined => "unclosed defined condition",
            Self::UnexpectedEndOfLine => "unexpected end-of-line",
        }
    }
}

/// Whether `word`, read by [`simple_get_token`], is longer than FTEQCC's readers take
/// (FTEF-14.66).
pub(crate) fn too_long(word: Option<&Range<usize>>) -> bool {
    word.is_some_and(|word| word.len() > FTEQCC_MAX_WORD)
}

/// `QCC_PR_SimpleGetToken`: the word from `at` after white space on the line, up to white
/// space, `,`, `;`, `(`, `)`, `]` or `//`; `None` at a line break, at the end of the text, or
/// before a comment, or when no byte is taken. Also where reading stopped: a `//` comment is
/// read to its line break.
pub(crate) fn simple_get_token(text: &[u8], mut at: usize) -> (Option<Range<usize>>, usize) {
    loop {
        let Some(byte) = byte_at(text, at) else {
            return (None, at.min(text.len()));
        };
        if !is_fteqcc_whitespace(byte) {
            break;
        }
        if byte == b'\n' {
            return (None, at);
        }
        at = at.saturating_add(1);
    }
    let comment = |at: usize| {
        byte_at(text, at) == Some(b'/') && text.get(at.saturating_add(1)) == Some(&b'/')
    };
    if comment(at) {
        while byte_at(text, at).is_some_and(|b| b != b'\n') {
            at = at.saturating_add(1);
        }
        return (None, at.min(text.len()));
    }
    if text.get(at..at.saturating_add(2)) == Some(b"/*") {
        return (None, at);
    }
    let start = at;
    while let Some(byte) = byte_at(text, at) {
        if is_fteqcc_whitespace(byte) || b",;()]".contains(&byte) || comment(at) {
            break;
        }
        at = at.saturating_add(1);
    }
    ((at > start).then_some(start..at), at)
}

/// `QCC_PR_SimpleGetString`: after white space on the line, the `"` string from there, read to
/// its closing quote, `pr_token`'s text (`\n`, `\r` and `\t` the bytes they name, and `\` before
/// any other byte that byte), and where reading stopped, after the quote; nothing is read, and
/// reading stays, at a line break, a comment, a byte that opens no string, or the end of the text
/// in the string. A line break in the string, and a 1024th byte, stop FTEQCC's compile: the
/// error, "new line inside string" or "token exceeds 1023 chars" (FTEF-14.66).
pub(super) fn simple_get_string(
    text: &[u8],
    mut at: usize,
) -> Result<(Option<Vec<u8>>, usize), Fault> {
    loop {
        let Some(byte) = byte_at(text, at) else {
            return Ok((None, at.min(text.len())));
        };
        if !is_fteqcc_whitespace(byte) {
            break;
        }
        if byte == b'\n' {
            return Ok((None, at));
        }
        at = at.saturating_add(1);
    }
    if byte_at(text, at) != Some(b'"') {
        return Ok((None, at));
    }
    let mut token = Vec::new();
    let mut end = at.saturating_add(1);
    while let Some(byte) = byte_at(text, end) {
        end = end.saturating_add(1);
        if byte == b'\n' {
            return Err(Fault::NewLineInString);
        }
        if byte != b'"' && token.len() >= FTEQCC_MAX_WORD {
            return Err(Fault::WordTooLong);
        }
        match byte {
            b'"' => return Ok((Some(token), end)),
            b'\\' => {
                let Some(escaped) = byte_at(text, end) else {
                    break;
                };
                end = end.saturating_add(1);
                token.push(match escaped {
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    other => other,
                });
            }
            other => token.push(other),
        }
    }
    Ok((None, at))
}

/// `QCC_PR_LexInteger`: the offset after the number at `at`, which takes the byte there
/// whatever it is, then digits, `a` to `f` and `.` not before another `.`; and the number
/// `atoi` reads from those bytes into FTEQCC's `int` (FTEF-14.55).
pub(super) fn lex_integer(text: &[u8], at: usize) -> (usize, i32) {
    let mut end = at;
    if text.get(at) == Some(&b'0') && matches!(text.get(at.saturating_add(1)), Some(b'x' | b'X')) {
        end = end.saturating_add(2);
    }
    end = end.saturating_add(1);
    while let Some(byte) = byte_at(text, end) {
        let more = byte.is_ascii_digit()
            || (byte == b'.' && text.get(end.saturating_add(1)) != Some(&b'.'))
            || (b'a'..=b'f').contains(&byte);
        if !more {
            break;
        }
        end = end.saturating_add(1);
    }
    let end = end.min(text.len());
    (end, cond::fte_atoi(text.get(at..end).unwrap_or_default()))
}

/// `QCC_COM_Parse`: after white space and comments from `at`, a `"` string with its escapes
/// read, one of `{`, `}`, `)`, `(`, `'`, `:` and `,`, or a word up to white space or one of
/// those or `"`; the token and where reading goes on, `None` at the end of the text. The token
/// holds at most the 1023 bytes `qcc_token` does, the bytes past them dropped (`if (len >=
/// sizeof(qcc_token)-1) ; else ...`, FTEF-14.66). Implements PRJ-4.9.
#[must_use]
pub fn com_parse(text: &[u8], mut at: usize) -> Option<(Vec<u8>, usize)> {
    loop {
        while byte_at(text, at).is_some_and(is_fteqcc_whitespace) {
            at = at.saturating_add(1);
        }
        let byte = byte_at(text, at)?;
        let next = text.get(at.saturating_add(1)).copied();
        match (byte, next) {
            (b'/', Some(b'/')) => {
                while byte_at(text, at).is_some_and(|b| b != b'\n') {
                    at = at.saturating_add(1);
                }
            }
            (b'/', Some(b'*')) => {
                while byte_at(text, at.saturating_add(1)).is_some()
                    && text.get(at..at.saturating_add(2)) != Some(b"*/")
                {
                    at = at.saturating_add(1);
                }
                at = at.saturating_add(2);
            }
            _ => break,
        }
    }
    let first = byte_at(text, at)?;
    let mut token = Vec::new();
    if first == b'"' {
        at = at.saturating_add(1);
        loop {
            let Some(byte) = byte_at(text, at) else {
                return Some((token, at));
            };
            at = at.saturating_add(1);
            let next = text.get(at).copied();
            let byte = match (byte, next) {
                (b'\\', Some(b'"' | b'\\')) => {
                    at = at.saturating_add(1);
                    next.unwrap_or(byte)
                }
                (b'\\', Some(b'n')) => {
                    at = at.saturating_add(1);
                    b'\n'
                }
                (b'\\', Some(b'r')) => {
                    at = at.saturating_add(1);
                    b'\r'
                }
                (b'\\', Some(b't')) => {
                    at = at.saturating_add(1);
                    b'\t'
                }
                (b'"', _) => return Some((token, at)),
                (b'\n' | b'\r', _) if token.last() == Some(&b'"') => return Some((token, at)),
                (byte, _) => byte,
            };
            if token.len() < FTEQCC_MAX_WORD {
                token.push(byte);
            }
        }
    }
    let single = |b: u8| matches!(b, b'{' | b'}' | b')' | b'(' | b'\'' | b':' | b',');
    if single(first) {
        return Some((vec![first], at.saturating_add(1)));
    }
    while let Some(byte) = byte_at(text, at) {
        if token.len() < FTEQCC_MAX_WORD {
            token.push(byte);
        }
        at = at.saturating_add(1);
        match byte_at(text, at) {
            Some(b) if single(b) || b == b'"' || is_fteqcc_whitespace(b) => break,
            Some(_) => {}
            None => break,
        }
    }
    Some((token, at))
}

/// C's `strtoul(text, &end, 0)` on a 64-bit `unsigned long`: white space, a sign, then `0x` and
/// hex digits, `0` and octal digits, or decimal digits; a value too large is `ULONG_MAX`, and a
/// `-` negates the value modulo 2^64.
pub(super) fn strtoul(text: &[u8]) -> u64 {
    let mut at = text
        .iter()
        .take_while(|&&b| is_fteqcc_whitespace(b) || b == 0x0c)
        .count();
    let negative = match text.get(at) {
        Some(b'-') => {
            at = at.saturating_add(1);
            true
        }
        Some(b'+') => {
            at = at.saturating_add(1);
            false
        }
        _ => false,
    };
    let rest = text.get(at..).unwrap_or_default();
    let hex = matches!(rest, [b'0', b'x' | b'X', digit, ..] if digit.is_ascii_hexdigit());
    let (radix, digits) = if hex {
        (16, rest.get(2..).unwrap_or_default())
    } else if rest.first() == Some(&b'0') {
        (8, rest)
    } else {
        (10, rest)
    };
    let mut value = 0_u64;
    let mut overflow = false;
    for &byte in digits {
        let Some(digit) = char::from(byte).to_digit(radix) else {
            break;
        };
        match value
            .checked_mul(u64::from(radix))
            .and_then(|v| v.checked_add(u64::from(digit)))
        {
            Some(next) => value = next,
            None => overflow = true,
        }
    }
    if overflow {
        return u64::MAX;
    }
    if negative {
        value.wrapping_neg()
    } else {
        value
    }
}
