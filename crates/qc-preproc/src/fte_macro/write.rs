// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_ExpandPreProcessorMacro, QCC_PR_ExpandStrCatMarkup

//! Writing an expansion: the body with the arguments copied in.

use std::ops::Range;

use qc_lexer::is_fteqcc_whitespace;

use super::arguments::Call;
use super::text::{Origin, Text};
use super::word::{
    COMMENT_MARKS, Word, comment_end, copied_string_end, matching_paren, no_tokens, parse2,
};
use crate::FileSpan;
use crate::fte_directive::{Gap, byte_at, whitespace};
use crate::macros::Variadic;

/// How a variadic macro's body reads `#__VA_ARGS__` and `__VA_OPT__`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Variadics {
    /// FTEQCC's: `#__VA_ARGS__` is `#` and the token, `__VA_ARGS__` naming no parameter
    /// (FTEF-14.78), and `__VA_OPT__` is a plain name.
    Fteqcc,
    /// The C preprocessor's, which Xonotic's GMQCC build runs first: `#__VA_ARGS__` is the
    /// variadic arguments' text as one string (GMQ-21.1), and `__VA_OPT__(x)` is `x` when they
    /// are given and nothing when not (GMQ-21.2).
    Cpp,
}

/// The text of an expansion as `QCC_PR_ExpandPreProcessorMacro` writes it.
pub(super) struct Writer<'a> {
    pub(super) body: &'a Text,
    pub(super) params: &'a [Vec<u8>],
    pub(super) variadic: Variadic,
    pub(super) call: &'a Call,
    /// The value of a built-in constant by its name, `QCC_PR_CheckBuiltinCompConst`.
    pub(super) builtin: &'a dyn Fn(&[u8]) -> Option<Vec<u8>>,
    /// The most bytes the expansion may write (FTEF-14.28).
    pub(super) limit: usize,
    /// The use, where text that stands nowhere else stands.
    pub(super) at: FileSpan,
    /// Each word after a `#` that names no parameter, and where it is (FTEF-14.78).
    pub(super) strays: std::cell::RefCell<Vec<(Vec<u8>, FileSpan)>>,
    /// What `#__VA_ARGS__` writes.
    pub(super) variadics: Variadics,
    /// GMQ-21.6: each argument macro-expanded alone, as C replaces a parameter by, where the
    /// C preprocessor runs; empty under FTEQCC, which writes an argument as it is.
    pub(super) expanded: &'a [Text],
    /// GMQ-21.10: each `__VA_ARGS__##[N]` GMQCC refuses, and where it is.
    pub(super) subscripts: std::cell::RefCell<Vec<(SubscriptError, FileSpan)>>,
}

/// Why GMQCC refuses a `__VA_ARGS__` followed at once by `#` (GMQ-21.11): the errors of
/// `ftepp_define_body` and `ftepp_macro_expand`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SubscriptError {
    /// A `#` with no second `#` after it.
    NoHashes,
    /// `##` with no `[` after it.
    NoOpen,
    /// `##[` with no number after it.
    NoIndex,
    /// `##[N` with no `]` after it.
    NoClose,
    /// An index past the last variadic argument.
    OutOfBounds(usize),
}

impl SubscriptError {
    /// GMQCC's message.
    pub(crate) fn message(self) -> String {
        match self {
            Self::NoHashes => "expected `##` in __VA_ARGS__ for subscripting".to_owned(),
            Self::NoOpen => "expected `[` for subscripting of __VA_ARGS__".to_owned(),
            Self::NoIndex => "expected index for __VA_ARGS__ subscript".to_owned(),
            Self::NoClose => "expected `]` in __VA_ARGS__ subscript".to_owned(),
            Self::OutOfBounds(index) => {
                format!("subscript of `[{index}]` is out of bounds for `__VA_ARGS__`")
            }
        }
    }
}

/// Reads the `##[N]` at `at` in a macro's body, as `ftepp_define_body` reads it after
/// `__VA_ARGS__` (GMQ-21.11): the index or why it is refused, and where reading resumes.
fn read_subscript(bytes: &[u8], at: usize) -> (Result<usize, SubscriptError>, usize) {
    let hashes = at.saturating_add(1);
    if byte_at(bytes, hashes) != Some(b'#') {
        return (Err(SubscriptError::NoHashes), hashes);
    }
    let open = hashes.saturating_add(1);
    if byte_at(bytes, open) != Some(b'[') {
        return (Err(SubscriptError::NoOpen), open);
    }
    let first = open.saturating_add(1);
    let digits = bytes
        .get(first..)
        .unwrap_or_default()
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .count();
    let close = first.saturating_add(digits);
    let Some(index) = std::str::from_utf8(bytes.get(first..close).unwrap_or_default())
        .ok()
        .and_then(|text| text.parse::<usize>().ok())
    else {
        return (Err(SubscriptError::NoIndex), first);
    };
    if byte_at(bytes, close) != Some(b']') {
        return (Err(SubscriptError::NoClose), close);
    }
    (Ok(index), close.saturating_add(1))
}

/// The ranges of the arguments `ftepp_macro_call_params` splits `bytes` into: at each `,`
/// outside parentheses and strings, each with the white space before it left out (GMQ-21.11).
fn split_arguments(bytes: &[u8]) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    let mut depth = 0_usize;
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'"' | b'\'' => {
                at = copied_string_end(bytes, at);
                continue;
            }
            b'(' => depth = depth.saturating_add(1),
            b')' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                ranges.push(start..at);
                start = at.saturating_add(1);
            }
            _ => {}
        }
        at = at.saturating_add(1);
    }
    ranges.push(start..bytes.len());
    for range in &mut ranges {
        while bytes
            .get(range.start)
            .is_some_and(|&b| is_fteqcc_whitespace(b))
            && range.start < range.end
        {
            range.start = range.start.saturating_add(1);
        }
    }
    ranges
}

/// Whether a word of a macro's body stands beside a `##`, which keeps an argument from being
/// expanded (`noargexpand`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pasting {
    /// Beside none.
    No,
    /// After one: the word is pasted to what stands before it.
    ToBefore,
    /// Before one only: what stands after the `##` is pasted to the word.
    ToAfter,
}

/// The parentheses of a `__VA_OPT__` that ends at `at`, `None` when none open after its white space.
fn option_parens(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    let open = (at..bytes.len())
        .find(|&i| !byte_at(bytes, i).is_some_and(is_fteqcc_whitespace))
        .filter(|&i| byte_at(bytes, i) == Some(b'('))?;
    Some((open, matching_paren(bytes, open)?))
}

impl Writer<'_> {
    /// GMQ-21.6: the argument numbered `argument` as it expands alone, when the C preprocessor's rule
    /// holds.
    pub(super) fn expanded(&self, argument: usize) -> Option<&Text> {
        self.expanded.get(argument)
    }

    /// The variadic argument, when one was given: `if (param-1 == c->numparams)`.
    fn rest(&self) -> Option<&Text> {
        let named = self.params.len();
        self.call
            .args
            .get(named)
            .filter(|_| self.call.args.len() == named.saturating_add(1))
    }

    /// GMQ-21.8: how much of the variadic arguments `arg` are given: all of them, but under
    /// GMQCC a last one left empty after its comma is none, as `ftepp_macro_call_params` stops
    /// at the `)` that follows the comma before reading an argument.
    fn given_len(&self, arg: &Text) -> usize {
        let bytes = arg.bytes();
        if self.variadics == Variadics::Fteqcc {
            return bytes.len();
        }
        if no_tokens(bytes) {
            return 0;
        }
        let mut depth = 0_usize;
        let mut last_comma = None;
        let mut at = 0_usize;
        while let Some(byte) = byte_at(bytes, at) {
            match byte {
                b'"' => {
                    at = copied_string_end(bytes, at);
                    continue;
                }
                // GMQ-21.7: a comment is white space, its commas none.
                b'/' if matches!(byte_at(bytes, at.saturating_add(1)), Some(b'/' | b'*')) => {
                    at = comment_end(bytes, at).unwrap_or(bytes.len());
                    continue;
                }
                b'(' => depth = depth.saturating_add(1),
                b')' => depth = depth.saturating_sub(1),
                b',' if depth == 0 => last_comma = Some(at),
                _ => {}
            }
            at = at.saturating_add(1);
        }
        match last_comma {
            Some(comma) if bytes.get(comma.saturating_add(1)..).is_some_and(no_tokens) => comma,
            _ => bytes.len(),
        }
    }

    /// The argument of the named parameter `token`, `!STRCMP(qcc_token, c->params[p])`.
    fn argument_of(&self, token: &[u8]) -> Option<&Text> {
        let p = self.params.iter().position(|p| p.as_slice() == token)?;
        self.call.args.get(p)
    }

    /// Where the bytes `range` of `text`, a body or an argument, stand ([`Text::place`]).
    pub(super) fn place(&self, text: &Text, range: Range<usize>) -> FileSpan {
        text.place(range).map_or(self.at, |(span, _)| span)
    }

    /// The expansion's text (FTEF-14.14 to FTEF-14.16, FTEF-14.20, FTEF-14.26), or `None` past
    /// the limit. For each piece of the body: its white space and comments are copied; a string
    /// is copied as [`string_end`] reads it; `##` drops the white space just copied and copies
    /// the next argument whole (`noargexpand`); `#` and a named parameter write the argument's
    /// text as a string, and `#` and any other token `#` and that token; a named parameter is
    /// its argument, whole before a `##` and otherwise a token at a time ([`Self::argument`]);
    /// `__VA_ARGS__` is the variadic argument, or with none after `##` takes away a `,` written
    /// right before; `__VA_COUNT__` is FTEQCC's count; every other token is copied.
    pub(super) fn write(&self) -> Option<Text> {
        let bytes = self.body.bytes();
        let mut out = Text::default();
        let mut at = 0_usize;
        // GMQ-21.2: the `)` of each `__VA_OPT__(` kept open, dropped when it is reached.
        let mut opt_closes: Vec<usize> = Vec::new();
        loop {
            if opt_closes.last() == Some(&at) {
                opt_closes.pop();
                at = at.saturating_add(1);
                continue;
            }
            let whitestart = out.bytes.len();
            // `QCC_PR_LexWhitespace(true)` runs no directive, so it stops at a line's `#` too.
            let white_end = match whitespace(bytes, at) {
                Gap::Text(end) | Gap::LineStart(end) => end,
                Gap::Unclosed(_) => bytes.len(),
            };
            out.push_from(self.body, at..white_end);
            at = white_end;
            // A kept `__VA_OPT__`'s `)` after white space is dropped too.
            if opt_closes.last() == Some(&at) {
                opt_closes.pop();
                at = at.saturating_add(1);
                continue;
            }
            // Everything written so far, the pieces before this one included.
            if out.bytes.len() > self.limit {
                return None;
            }
            let mut noargexpand = false;
            match byte_at(bytes, at) {
                Some(b'"') => {
                    let end = copied_string_end(bytes, at);
                    out.push_from(self.body, at..end);
                    at = end;
                    continue;
                }
                Some(b'#') if byte_at(bytes, at.saturating_add(1)) == Some(b'#') => {
                    out.truncate(whitestart);
                    at = at.saturating_add(2);
                    noargexpand = true;
                }
                Some(b'#') => {
                    let Some(next) = self.stringize(at, &mut out) else {
                        break;
                    };
                    at = next;
                    continue;
                }
                _ => {}
            }
            let Some(word) = parse2(bytes, at) else {
                break;
            };
            at = word.next;
            let mut after = at;
            while byte_at(bytes, after).is_some_and(is_fteqcc_whitespace) {
                after = after.saturating_add(1);
            }
            let pasting = if noargexpand {
                Pasting::ToBefore
            } else if bytes.get(after..after.saturating_add(2)) == Some(b"##") {
                Pasting::ToAfter
            } else {
                Pasting::No
            };
            let index = self.params.iter().position(|p| p.as_slice() == word.token);
            if let Some(arg) = self.argument_of(&word.token) {
                match index
                    .and_then(|i| self.expanded(i))
                    .filter(|_| pasting == Pasting::No)
                {
                    Some(expanded) => out.push_from(expanded, 0..expanded.bytes.len()),
                    None if pasting != Pasting::No => out.push_from(arg, 0..arg.bytes.len()),
                    None => self.argument(arg, &mut out),
                }
            } else if self.is_subscript(&word, at) {
                at = self.write_subscript(&word, at, &mut out);
            } else if self.variadic == Variadic::Yes && word.token == b"__VA_ARGS__" {
                self.variadic_arguments(pasting, &mut out);
            } else if self.variadics == Variadics::Cpp
                && self.variadic == Variadic::Yes
                && word.token == b"__VA_OPT__"
                && let Some((open, close)) = option_parens(bytes, at)
            {
                // GMQ-21.2: `__VA_OPT__(x)` is `x` when variadic arguments are given.
                // Given when they hold a token: white space and comments are none.
                let given = self
                    .rest()
                    .is_some_and(|arg| c_stringize(arg.bytes()) != b"\"\"");
                if given {
                    opt_closes.push(close);
                    at = open.saturating_add(1);
                } else {
                    at = close.saturating_add(1);
                }
            } else if self.variadic == Variadic::Yes && word.token == b"__VA_COUNT__" {
                let count = self.variadic_count();
                let span = self.place(self.body, word.start..word.next);
                out.push(count.to_string().as_bytes(), Origin::Made(span));
            } else {
                self.copy_token(&word, &mut out);
            }
        }
        Some(out)
    }

    /// A `#` of the body at `hash` and the word after it: a named parameter's argument as a string,
    /// or the two as they stand. Returns where reading goes on, `None` when no word follows.
    fn stringize(&self, hash: usize, out: &mut Text) -> Option<usize> {
        let word = parse2(self.body.bytes(), hash.saturating_add(1))?;
        // GMQ-21.1: `#__VA_ARGS__` is the variadic arguments as one string, `""` when
        // none is given.
        let rest = (self.variadics == Variadics::Cpp
            && self.variadic == Variadic::Yes
            && word.token == b"__VA_ARGS__")
            .then(|| {
                self.rest().map_or_else(Vec::new, |arg| {
                    let given = self.given_len(arg);
                    arg.bytes().get(..given).unwrap_or_default().to_vec()
                })
            });
        match (self.argument_of(&word.token), rest) {
            (_, Some(rest)) => {
                let span = self.place(self.body, hash..word.next);
                out.push(&c_stringize(&rest), Origin::Made(span));
            }
            (Some(arg), None) => {
                let span = self.place(self.body, hash..word.next);
                // GMQ-21.1: `#param` is C's `#` too where the C preprocessor runs.
                let string = match self.variadics {
                    Variadics::Cpp => c_stringize(arg.bytes()),
                    Variadics::Fteqcc => markup(arg.bytes()),
                };
                out.push(&string, Origin::Made(span));
            }
            (None, None) => {
                let span = self.place(self.body, hash..word.next);
                self.strays.borrow_mut().push((word.token.clone(), span));
                out.push_from(self.body, hash..hash.saturating_add(1));
                self.copy_token(&word, out);
            }
        }
        Some(word.next)
    }

    /// `__VA_ARGS__`: the variadic arguments, expanded unless they stand beside a `##`; when none
    /// is given, a `,` that stands right before the `##` before them goes.
    fn variadic_arguments(&self, pasting: Pasting, out: &mut Text) {
        // GMQ-21.8 reads the arguments as written; their expansion is written.
        let rest = self.rest().map(|raw| {
            let given = self.given_len(raw);
            let arg = self
                .expanded(self.params.len())
                .filter(|_| pasting == Pasting::No)
                .unwrap_or(raw);
            let len = match given {
                0 => 0,
                _ if given < raw.bytes.len() => self.given_len(arg),
                _ => arg.bytes.len(),
            };
            (arg, len)
        });
        if let Some((arg, len)) = rest.filter(|&(_, len)| len > 0) {
            out.push_from(arg, 0..len);
        } else if pasting == Pasting::ToBefore && out.bytes.last() == Some(&b',') {
            out.truncate(out.bytes.len().saturating_sub(1));
        }
    }

    /// `__VA_COUNT__`: how many variadic arguments are given.
    fn variadic_count(&self) -> usize {
        // `QC_snprintfz(tmp, sizeof(tmp), "%i", param-1+extraparam);`; GMQ-21.8: under
        // GMQCC a last argument left empty after its comma is none.
        self.call
            .args
            .len()
            .saturating_sub(1)
            .saturating_add(self.call.extra)
            .saturating_sub(usize::from(self.rest().is_some_and(|arg| {
                let given = self.given_len(arg);
                given == 0 || given < arg.bytes.len()
            })))
    }

    /// Whether `word`, with `at` after it, starts a subscript of the variadic arguments, a
    /// `__VA_ARGS__` followed at once by `#` where the C preprocessor runs (GMQ-21.11).
    fn is_subscript(&self, word: &Word, at: usize) -> bool {
        self.variadics == Variadics::Cpp
            && self.variadic == Variadic::Yes
            && word.token == b"__VA_ARGS__"
            && byte_at(self.body.bytes(), at) == Some(b'#')
    }

    /// Writes the variadic argument `__VA_ARGS__##[N]` at `at` names (GMQ-21.11), or records
    /// why GMQCC refuses it, and returns where reading resumes.
    fn write_subscript(&self, word: &Word, at: usize, out: &mut Text) -> usize {
        let (read, end) = read_subscript(self.body.bytes(), at);
        let span = self.place(self.body, word.start..end);
        let index = match read {
            Ok(index) => index,
            Err(error) => {
                self.subscripts.borrow_mut().push((error, span));
                return end;
            }
        };
        let given = self.rest().and_then(|arg| {
            let len = self.given_len(arg);
            let ranges = split_arguments(arg.bytes().get(..len).unwrap_or_default());
            ranges
                .get(index)
                .cloned()
                .filter(|_| len > 0)
                .map(|range| (arg, range))
        });
        match given {
            Some((arg, range)) => out.push_from(arg, range),
            None => self
                .subscripts
                .borrow_mut()
                .push((SubscriptError::OutOfBounds(index), span)),
        }
        end
    }

    /// Writes `qcc_token` of `word`, read from the body: its bytes there, or for a string's
    /// token the text `QCC_COM_Parse2` made of it.
    fn copy_token(&self, word: &Word, out: &mut Text) {
        if word.verbatim {
            let end = word.start.saturating_add(word.token.len());
            out.push_from(self.body, word.start..end);
        } else {
            let span = self.place(self.body, word.start..word.next);
            out.push(&word.token, Origin::Made(span));
        }
    }

    /// Writes the argument `arg` a token at a time, as `QCC_PR_ExpandPreProcessorMacro` does
    /// for one not beside `##` (FTEF-14.20, FTEF-14.26): each token with the white space and
    /// `//` comments before it, a string as [`string_end`] reads it, a built-in constant's
    /// value in place of it and what stands before it, and nothing after the last token.
    fn argument(&self, arg: &Text, out: &mut Text) {
        let bytes = arg.bytes();
        let mut start = 0_usize;
        loop {
            let mut end = start;
            while byte_at(bytes, end).is_some_and(is_fteqcc_whitespace) {
                end = end.saturating_add(1);
            }
            let value = if byte_at(bytes, end) == Some(b'"') {
                end = copied_string_end(bytes, end);
                None
            } else {
                let Some(word) = parse2(bytes, end) else {
                    break;
                };
                end = word.next.min(bytes.len());
                (self.builtin)(&word.token)
            };
            match value {
                Some(value) => out.push(&value, Origin::Made(self.place(arg, start..end))),
                None => out.push_from(arg, start..end),
            }
            start = end;
        }
    }
}

/// `QCC_PR_ExpandStrCatMarkup`: `bytes` with `\` before each line break, `\` and `"` (a NUL ends
/// an argument's text, so none is in it), and in `"` quotes, the string `#param` writes
/// (FTEF-14.31).
fn markup(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len().saturating_add(2));
    out.push(b'"');
    for &byte in bytes {
        match byte {
            b'\n' => out.extend_from_slice(b"\\\n"),
            b'\\' => out.extend_from_slice(b"\\\\"),
            b'"' => out.extend_from_slice(b"\\\""),
            _ => out.push(byte),
        }
    }
    out.push(b'"');
    out
}

/// GMQ-21.1: the string C's `#` makes of `bytes`, an argument's text (C11 6.10.3.2): each run of
/// white space between its tokens, a comment or a continued line among it, one space; none
/// before the first or after the last; `\` before each `"` and `\` of a string literal or a
/// character constant, and every other byte as it is spelled.
fn c_stringize(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len().saturating_add(2));
    out.push(b'"');
    let mut space = false;
    let mut at = 0_usize;
    while let Some(byte) = byte_at(bytes, at) {
        let next = byte_at(bytes, at.saturating_add(1));
        let gap_end = match (byte, next) {
            (b'/', Some(b'/')) => Some(
                (at..bytes.len())
                    .find(|&i| byte_at(bytes, i) == Some(b'\n'))
                    .unwrap_or(bytes.len()),
            ),
            (b'/', Some(b'*')) => Some(
                bytes
                    .get(at.saturating_add(2)..)
                    .and_then(|rest| rest.windows(2).position(|w| w == b"*/"))
                    .map_or(bytes.len(), |end| {
                        at.saturating_add(end).saturating_add(COMMENT_MARKS)
                    }),
            ),
            (b'\\', Some(b'\n')) => Some(at.saturating_add(2)),
            (white, _) if white.is_ascii_whitespace() => Some(at.saturating_add(1)),
            _ => None,
        };
        if let Some(end) = gap_end {
            space = true;
            at = end;
            continue;
        }
        if space && out.len() > 1 {
            out.push(b' ');
        }
        space = false;
        if matches!(byte, b'"' | b'\'') {
            // A literal's `"` and `\` are escaped, its delimiters among them.
            let mut end = at.saturating_add(1);
            while let Some(inner) = byte_at(bytes, end) {
                end = end.saturating_add(1);
                if inner == b'\\' {
                    end = end.saturating_add(1);
                } else if inner == byte {
                    break;
                }
            }
            for &inner in bytes.get(at..end.min(bytes.len())).unwrap_or_default() {
                if matches!(inner, b'"' | b'\\') {
                    out.push(b'\\');
                }
                out.push(inner);
            }
            at = end;
            continue;
        }
        out.push(byte);
        at = at.saturating_add(1);
    }
    out.push(b'"');
    out
}
