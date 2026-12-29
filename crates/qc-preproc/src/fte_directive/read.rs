// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_Precompiler

//! Reading a directive: what its line asks for, before any of it is run.

use std::ops::Range;

use qc_lexer::{
    Directive as LexDirective, FTEQCC_MAX_WORD, Pragma as PragmaName, is_fteqcc_whitespace,
};

use super::paths::pragma_include_dir;
use super::scan::{Junk, LineEnd, blank, byte_at, skip_blanks, skip_to_end_of_line};
use super::word::{
    Fault, com_parse, lex_integer, simple_get_string, simple_get_token, strtoul, too_long,
};
use crate::forced_crc::ForcedCrc;

/// The most bytes of a `#warning` or `#error` text FTEQCC keeps: its `char msg[1024]`, filled
/// `for (a = 0; a < 1023 && ...` (FTEF-14.38).
const FTE_MAX_MESSAGE: usize = 1023;

/// The most packs `#pack` names: "No more than 5 packs are allowed" (FTEF-14.39).
const FTE_MAX_PACKS: i32 = 5;

/// Which side of a conditional `#elif` reads (FTEF-14.37).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ElifTest {
    /// `#elifdef NAME`.
    Defined,
    /// `#elifndef NAME`.
    NotDefined,
    /// `#elif EXPR`.
    Expression,
}

/// The test of an `#if`, `#ifdef` or `#ifndef` (FTEF-14.57).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IfTest {
    /// `#ifdef NAME`: true when NAME is a macro.
    Defined,
    /// `#ifndef NAME`.
    NotDefined,
    /// `#if EXPR`, the expression from this offset.
    Expression(usize),
}

/// A pragma as `QCC_PR_Precompiler` reads it (FTEF-14.43, FTEF-14.70): its name, and the text
/// after it, from after a space or tab or from a `(`, to the end of the line, its trailing white
/// space dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pragma {
    pub(crate) name: Vec<u8>,
    pub(crate) message: Vec<u8>,
}

impl Pragma {
    /// Whether the pragma's name is `known`'s, in any case (`QC_strcasecmp`).
    pub(crate) fn named(&self, known: PragmaName) -> bool {
        PragmaName::from_word(&self.name) == Some(known)
    }

    /// The include directory `#pragma includedir` adds, in a file being compiled as `compiling`
    /// (FTEF-14.70): the text's first token read with `QCC_COM_Parse`, with a `/` after it unless
    /// it ends in `/` or `\`, joined to `compiling`.
    pub(crate) fn include_dir(&self, compiling: &[u8]) -> Vec<u8> {
        let token = com_parse(&self.message, 0).map_or_default(|(token, _)| token);
        pragma_include_dir(&token, compiling)
    }

    /// The name `#pragma file` gives (FTEF-14.74): the text, or within the `(` it starts with and
    /// the first `)` after it.
    pub(crate) fn file_name(&self) -> Vec<u8> {
        match self.message.strip_prefix(b"(") {
            Some(inside) => inside
                .iter()
                .position(|&b| b == b')')
                .and_then(|close| inside.get(..close))
                .unwrap_or(inside)
                .to_vec(),
            None => self.message.clone(),
        }
    }

    /// The line `#pragma line` gives the line after it (FTEF-14.43): `pr_source_line =
    /// strtoul(m, &m, 0)-1;`, `m` the text after a `(` it starts with, and the line break after
    /// the pragma counting one, the number `strtoul` reads kept to the 32 bits of FTEQCC's `int`.
    pub(crate) fn line(&self) -> i32 {
        let text = self.message.strip_prefix(b"(").unwrap_or(&self.message);
        let value = strtoul(text);
        // `(int)(value - 1) + 1`: the low 32 bits of `value`, as two's complement.
        i32::from_le_bytes(
            value
                .to_le_bytes()
                .first_chunk::<4>()
                .copied()
                .unwrap_or_default(),
        )
    }
}

/// Which of `#define` and `#append` defines a macro (FTEF-14.39).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Definer {
    /// `#define`: the body replaces any the macro had.
    Define,
    /// `#append`: the body is added to the macro's, when its parameters are the same.
    Append,
}

/// A directive as `QCC_PR_Precompiler` reads it, before it is run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Directive {
    /// A `#` with only white space after it on its line: "Hanging # with no directive".
    Hanging(LineEnd),
    /// `#define` or `#append`, whose name `QCC_PR_PreProcessor_Define` reads after the word
    /// that ends at `word_end`, the directive's own (FTEF-14.24).
    Define { definer: Definer, word_end: usize },
    /// `#undef` and the name after it, possibly empty (FTEF-14.57).
    Undef { name: Range<usize>, end: LineEnd },
    /// `#if`, `#ifdef` or `#ifndef`; for a name, the name and the line's end.
    If {
        test: IfTest,
        name: Range<usize>,
        end: LineEnd,
    },
    /// `#if` and a byte that is no white space after its name: "Unknown pragma", and reading
    /// goes on after the word, as code (FTEF-14.57); the word starts after the `#`'s blanks.
    NotIf { word: Range<usize> },
    /// `#else` or `#elif` on a side that is taken (FTEF-14.37), whose line `#else` reads with
    /// [`Junk::Checked`] and `#elif` with no check.
    Else { end: LineEnd },
    /// `#endif`.
    Endif { end: LineEnd },
    /// `#eof`, which ends the text being read.
    Eof,
    /// `#error` and its text.
    Error { message: Vec<u8>, end: LineEnd },
    /// `#warning` and its text.
    Warning { message: Vec<u8>, end: LineEnd },
    /// A directive that changes only the build: `#message`, with the text it prints
    /// (FTEF-21.44), and `#copyright` (FTEF-14.39).
    Build {
        message: Option<Vec<u8>>,
        end: LineEnd,
    },
    /// `#forcecrc` and the CRC `QCC_PR_LexInteger` reads after it (FTEF-12.5, FTEF-14.39).
    ForceCrc { crc: ForcedCrc, end: LineEnd },
    /// `#merge` and the bytes of the string after it, the progs the build starts from
    /// (FTEF-14.93).
    Merge { name: Vec<u8>, end: LineEnd },
    /// `#datafile` and the bytes of the string after it, a file the output carries
    /// (FTEF-14.94).
    DataFile { name: Vec<u8>, end: LineEnd },
    /// `#output` and the text of the string after it, which names the module's output for the
    /// project graph (PRJ-5.6); `None` when no string follows (FTEF-14.39).
    Output { name: Option<Vec<u8>>, end: LineEnd },
    /// `#pack`, with the range of the `N` of `#pack N` when it is above 5, which is "No more
    /// than 5 packs are allowed" at that number, so the error keeps the place of its own text,
    /// apart from any "unexpected tokens at end of line" for the line's junk (FTEF-14.39,
    /// QCD-1.6); `None` when the count is in range or `#pack id`.
    Pack {
        end: LineEnd,
        too_many: Option<Range<usize>>,
    },
    /// `#package`, which ends the text being read once its line is read.
    Package { end: LineEnd },
    /// `#includelist`, whose list starts at the line's end (FTEF-14.41).
    IncludeList { end: LineEnd },
    /// `#include` and the bytes between its quotes, or FTEQCC's error (FTEF-14.40).
    Include {
        name: Result<Vec<u8>, Fault>,
        end: LineEnd,
    },
    /// `#pragma` (FTEF-14.43, FTEF-14.70); its line ends at the break.
    Pragma { pragma: Pragma, end: usize },
    /// A word or string of the directive that stops FTEQCC's compile (`QCC_Error`), FTEQCC's
    /// error and where reading stopped (FTEF-14.66).
    Fatal { fault: Fault, at: usize },
}

/// The directive at the `#` at `hash` (FTEF-14.52), as `QCC_PR_Precompiler` reads it: after the
/// `#` every byte up to `' '` but a line break is passed over, and the name is matched by its
/// first bytes, in FTEQCC's order: `define`, `append`, `undef`, `if`, `else` and `elif`,
/// `endif`, `eof`, `error`, `warning`, `message`, `copyright`, `package`, `pack`, `forcecrc`,
/// `merge`, `includelist`, `include`, `datafile`, `output` and `pragma`. `None` when it matches
/// none of them: the `#` is read as code (FTE-23.10). A byte of 0x80 or more is passed over too,
/// as FTEQCC's signed `char` makes it less than `' '`.
pub(crate) fn read(text: &[u8], hash: usize) -> Option<Directive> {
    let mut at = hash.saturating_add(1);
    loop {
        match byte_at(text, at) {
            None => break,
            Some(b'\r' | b'\n') => {
                return Some(Directive::Hanging(skip_to_end_of_line(
                    text,
                    at,
                    Junk::Ignored,
                )));
            }
            Some(b) if b > b' ' && b < 0x80 => break,
            Some(_) => at = at.saturating_add(1),
        }
    }
    let rest = text.get(at..).unwrap_or_default();
    let after = |len: usize| at.saturating_add(len);
    let line = |from: usize, junk: Junk| skip_to_end_of_line(text, from, junk);
    let (name, len) = LexDirective::fteqcc_prefix(rest)?;
    let directive = match name {
        LexDirective::Define => read_definer(text, at, Definer::Define),
        LexDirective::Append => read_definer(text, at, Definer::Append),
        LexDirective::Undef => read_undef(text, skip_blanks(text, after(len))),
        LexDirective::If | LexDirective::Ifdef | LexDirective::Ifndef => read_if(text, at),
        // `elifdef` and `elifndef` start with `elif`, which FTEQCC's `strncmp` finds first.
        LexDirective::Else
        | LexDirective::Elif
        | LexDirective::Elifdef
        | LexDirective::Elifndef => {
            let junk = if name == LexDirective::Elif {
                Junk::Ignored
            } else {
                Junk::Checked
            };
            Directive::Else {
                end: line(after(len), junk),
            }
        }
        LexDirective::Endif => Directive::Endif {
            end: line(after(len), Junk::Checked),
        },
        // `QCC_PR_Precompiler` has no `#endlist`: the text after the `#` is code.
        LexDirective::EndList => return None,
        LexDirective::Eof => Directive::Eof,
        LexDirective::Error => Directive::Error {
            message: message(text, after(len), |b| b == b'\t' || b == b'\n'),
            end: line(after(len), Junk::Ignored),
        },
        LexDirective::Warning => Directive::Warning {
            message: message(text, after(len), |b| b == b'\r' || b == b'\n'),
            end: line(after(len), Junk::Ignored),
        },
        LexDirective::Message => Directive::Build {
            message: Some(message(text, after(len), |b| b == b'\r' || b == b'\n')),
            end: line(after(len), Junk::Ignored),
        },
        LexDirective::Copyright => Directive::Build {
            message: None,
            end: line(after(len), Junk::Ignored),
        },
        LexDirective::Package => Directive::Package {
            end: line(after(len), Junk::Checked),
        },
        LexDirective::Pack => read_pack(text, after(len)),
        LexDirective::ForceCrc => {
            let (end, crc) = lex_integer(text, after(len));
            Directive::ForceCrc {
                crc: ForcedCrc::new(crc),
                end: line(end, Junk::Checked),
            }
        }
        LexDirective::Merge => match simple_get_string(text, skip_blanks(text, after(len))) {
            Ok((name, end)) => Directive::Merge {
                name: name.unwrap_or_default(),
                end: line(end, Junk::Checked),
            },
            Err(fault) => Directive::Fatal { fault, at },
        },
        LexDirective::IncludeList => Directive::IncludeList {
            end: line(after(len), Junk::Checked),
        },
        LexDirective::Include => read_include(text, skip_blanks(text, after(len))),
        LexDirective::DataFile => read_data_file(text, at, skip_blanks(text, after(len))),
        LexDirective::Output => match simple_get_string(text, skip_blanks(text, after(len))) {
            Ok((name, end)) => Directive::Output {
                name,
                end: line(end, Junk::Checked),
            },
            Err(fault) => Directive::Fatal { fault, at },
        },
        LexDirective::Pragma => read_pragma(text, skip_blanks(text, after(len))),
    };
    Some(directive)
}

/// `#define` or `#append`, whose word starts at `at`.
fn read_definer(text: &[u8], at: usize, definer: Definer) -> Directive {
    let (word, word_end) = simple_get_token(text, at);
    if too_long(word.as_ref()) {
        return Directive::Fatal {
            fault: Fault::WordTooLong,
            at: word_end,
        };
    }
    Directive::Define { definer, word_end }
}

/// `#undef` whose name starts at `at` (FTEF-14.57).
fn read_undef(text: &[u8], at: usize) -> Directive {
    let (name, stop) = simple_get_token(text, at);
    if too_long(name.as_ref()) {
        return Directive::Fatal {
            fault: Fault::WordTooLong,
            at: stop,
        };
    }
    Directive::Undef {
        name: name.unwrap_or(stop..stop),
        end: skip_to_end_of_line(text, stop, Junk::Checked),
    }
}

/// `#datafile`, whose word starts at `word` and whose string starts at `at` (FTEF-14.94).
fn read_data_file(text: &[u8], word: usize, at: usize) -> Directive {
    // `pr_file_p++;` after the string, then on to the line break as bytes.
    let (name, end) = match simple_get_string(text, at) {
        Ok(read) => read,
        Err(fault) => return Directive::Fatal { fault, at: word },
    };
    let end = end.saturating_add(1);
    let end = text
        .get(end..)
        .and_then(|rest| rest.iter().position(|&b| b == b'\n' || b == 0))
        .map_or(text.len(), |len| end.saturating_add(len));
    Directive::DataFile {
        name: name.unwrap_or_default(),
        end: LineEnd {
            at: end,
            junk: false,
        },
    }
}

/// The text of a `#warning` or `#error` from `at`: its bytes up to a NUL or a byte `stop` names,
/// at most 1023 (FTEF-14.38).
pub(super) fn message(text: &[u8], at: usize, stop: impl Fn(u8) -> bool) -> Vec<u8> {
    text.get(at..)
        .unwrap_or_default()
        .iter()
        .take(FTE_MAX_MESSAGE)
        .take_while(|&&b| b != 0 && !stop(b))
        .copied()
        .collect()
}

/// `#if`, `#ifdef` or `#ifndef` whose name starts at `at` (FTEF-14.57).
fn read_if(text: &[u8], at: usize) -> Directive {
    let rest = text.get(at..).unwrap_or_default();
    let (test, from) = if rest.starts_with(b"ifdef") {
        (IfTest::Defined, at.saturating_add(5))
    } else if rest.starts_with(b"ifndef") {
        (IfTest::NotDefined, at.saturating_add(6))
    } else {
        let from = at.saturating_add(2);
        (IfTest::Expression(from), from)
    };
    if !byte_at(text, from).is_some_and(is_fteqcc_whitespace) {
        let (word, word_end) = simple_get_token(text, at);
        if too_long(word.as_ref()) {
            return Directive::Fatal {
                fault: Fault::WordTooLong,
                at: word_end,
            };
        }
        return Directive::NotIf {
            word: word.unwrap_or(word_end..word_end),
        };
    }
    if matches!(test, IfTest::Expression(_)) {
        return Directive::If {
            test,
            name: from..from,
            end: LineEnd {
                at: from,
                junk: false,
            },
        };
    }
    let (name, stop) = simple_get_token(text, from);
    if too_long(name.as_ref()) {
        return Directive::Fatal {
            fault: Fault::WordTooLong,
            at: stop,
        };
    }
    Directive::If {
        test,
        name: name.unwrap_or(stop..stop),
        end: skip_to_end_of_line(text, stop, Junk::Checked),
    }
}

/// `#pack id`'s word (FTEF-14.39).
const PACK_ID: &[u8] = b"id";

/// The byte `#pack` passes over after its word or its number (FTEF-14.39).
const PACK_PAST: usize = 1;

/// `#pack`, read from `at` after its name: `id` and one byte more passed over, or else a
/// number read with `QCC_PR_LexInteger` and one byte more; a number above 5 is too many
/// (FTEF-14.39).
fn read_pack(text: &[u8], at: usize) -> Directive {
    let (end, too_many) = if text.get(at..).is_some_and(|rest| rest.starts_with(PACK_ID)) {
        (
            at.saturating_add(PACK_ID.len()).saturating_add(PACK_PAST),
            None,
        )
    } else {
        let (number_end, value) = lex_integer(text, at);
        let packs = if value == 0 { 1 } else { value };
        // `N` spans `at..number_end`; `#pack N` then passes over one byte more (FTEF-14.39).
        let too_many = (packs > FTE_MAX_PACKS).then_some(at..number_end);
        (number_end.saturating_add(PACK_PAST), too_many)
    };
    Directive::Pack {
        end: skip_to_end_of_line(text, end.min(text.len()), Junk::Checked),
        too_many,
    }
}

/// `#include` whose operand starts at `at` (FTEF-14.40): the bytes between `"` and `"`, or `<`
/// and `>`, on one line.
fn read_include(text: &[u8], at: usize) -> Directive {
    let close = match byte_at(text, at) {
        Some(b'"') => b'"',
        Some(b'<') => b'>',
        _ => {
            return Directive::Include {
                name: Err(Fault::IncludeNotString),
                end: skip_to_end_of_line(text, at, Junk::Ignored),
            };
        }
    };
    let start = at.saturating_add(1);
    let mut end = start;
    loop {
        match byte_at(text, end) {
            Some(b) if b == close => break,
            Some(b'\n') | None => {
                return Directive::Include {
                    name: Err(Fault::IncludeOverLine),
                    end: skip_to_end_of_line(text, end, Junk::Ignored),
                };
            }
            Some(_) => end = end.saturating_add(1),
        }
    }
    Directive::Include {
        name: Ok(text.get(start..end).unwrap_or_default().to_vec()),
        end: skip_to_end_of_line(text, end.saturating_add(1), Junk::Checked),
    }
}

/// `#pragma` whose name starts at `at` (FTEF-14.43): the bytes to the line break, split at the
/// first space, tab or `(` met while the name read so far is empty, into the name before it
/// and the text after it (from the `(`, or after the space or tab); the text's white space at
/// its end dropped, and with no split the whole line, so dropped, the name.
fn read_pragma(text: &[u8], at: usize) -> Directive {
    let line = text.get(at..).unwrap_or_default();
    let len = line
        .iter()
        .position(|&b| b == b'\n' || b == 0)
        .unwrap_or(line.len());
    let mut name = Vec::new();
    let mut message = Vec::new();
    for &byte in line.get(..len).unwrap_or_default() {
        if (blank(byte) || byte == b'(') && name.is_empty() {
            name = std::mem::take(&mut message);
            if byte != b'(' {
                continue;
            }
        }
        // FTEF-14.66: `msg[a++] = *pr_file_p;` into `char msg[1024]` with no bound, and
        // `msg[a] = '\0';` after: a name or text of 1024 bytes runs past it.
        if message.len() >= FTEQCC_MAX_WORD {
            return Directive::Fatal {
                fault: Fault::PragmaTooLong,
                at: at.saturating_add(len),
            };
        }
        message.push(byte);
    }
    while message.last().copied().is_some_and(is_fteqcc_whitespace) {
        message.pop();
    }
    if name.is_empty() {
        name = std::mem::take(&mut message);
    }
    Directive::Pragma {
        pragma: Pragma { name, message },
        end: at.saturating_add(len),
    }
}
