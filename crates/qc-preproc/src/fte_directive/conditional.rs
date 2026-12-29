// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_Precompiler, QCC_PR_FalsePreProcessorIf

//! `#if` and its kind: the test, and the side of a block that is skipped.

use crate::fte_directive::read::IfTest;
use qc_lexer::Code;
use std::ops::Range;

use super::lossy;
use super::read::ElifTest;
use super::scan::{Junk, LineEnd, blank, byte_at, skip_blanks, skip_to_end_of_line};
use super::state::{Bytes, Resume};
use super::word::{Fault, simple_get_token, too_long};
use crate::cond::FteIfError;
use crate::fte_macro::Reading;
use crate::run::Run;
use crate::{Loader, Preprocessor, cond};

/// The `#elif`, `#else` or `#endif` that `QCC_PR_FalsePreProcessorIf` stops at (FTEF-14.37).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    /// An `#else` whose `#` is at `hash`, at the block's level, its line read with junk
    /// checked, while no side was taken: the side after it is taken.
    Else { hash: usize, end: LineEnd },
    /// An `#elif`, `#elifdef` or `#elifndef` whose `#` is at `hash`, at the block's level while
    /// no side was taken, its test from `at`, the first byte after `elif`, `elifdef` or
    /// `elifndef`; `malformed` when that byte is no space or tab ("malformed #elif").
    Elif {
        hash: usize,
        test: ElifTest,
        at: usize,
        malformed: bool,
    },
    /// The block's `#endif`; the line break of its line.
    Endif(usize),
    /// The end of the text: "#if with no endif".
    Eof,
}

/// Whether a side of the block being skipped was taken before, `QCC_PR_FalsePreProcessorIf`'s
/// `hadtrue` (FTEF-14.37).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Earlier {
    /// No side was taken: an `#else` or a true `#elif` takes the next.
    NoSideTaken,
    /// A side was taken: the skip runs to the block's `#endif`.
    SideTaken,
}

/// `QCC_PR_FalsePreProcessorIf` from `at`, the end of a directive's line, inside a block that
/// is `level` deep in a skipped side: each line after spaces and tabs, a `#` and spaces and tabs
/// starting `endif` closes a level, one starting `if` opens one, and at the block's own level,
/// while no side was taken ([`Earlier::NoSideTaken`]), one starting `else` or `elif` is a side to
/// try. Each line ends where `QCC_PR_SkipToEndOfLine` ends it. Returns what it stopped at and the
/// block's level there, for an `#elif` whose test is false to go on from.
pub(crate) fn false_side(text: &[u8], mut at: usize, earlier: Earlier, level: &mut usize) -> Side {
    let open = earlier == Earlier::NoSideTaken;
    loop {
        at = skip_blanks(text, at);
        if byte_at(text, at).is_none() {
            return Side::Eof;
        }
        if text.get(at) == Some(&b'#') {
            let name = skip_blanks(text, at.saturating_add(1));
            let rest = text.get(name..).unwrap_or_default();
            if rest.starts_with(b"endif") {
                *level = level.saturating_sub(1);
            }
            if rest.starts_with(b"if") {
                *level = level.saturating_add(1);
            }
            if open && *level == 1 && rest.starts_with(b"else") {
                let end = skip_to_end_of_line(text, name.saturating_add(4), Junk::Checked);
                return Side::Else { hash: at, end };
            }
            if open && *level == 1 && rest.starts_with(b"elif") {
                let after = name.saturating_add(4);
                let tail = text.get(after..).unwrap_or_default();
                let (test, from) = if tail.starts_with(b"def") {
                    (ElifTest::Defined, after.saturating_add(3))
                } else if tail.starts_with(b"ndef") {
                    (ElifTest::NotDefined, after.saturating_add(4))
                } else {
                    (ElifTest::Expression, after)
                };
                let malformed = !byte_at(text, from).is_some_and(blank);
                return Side::Elif {
                    hash: at,
                    test,
                    at: from,
                    malformed,
                };
            }
            at = name;
        }
        let end = skip_to_end_of_line(text, at, Junk::Ignored).at;
        if *level == 0 {
            return Side::Endif(end);
        }
        if byte_at(text, end).is_none() {
            return Side::Eof;
        }
        at = end.saturating_add(1);
    }
}

/// `QCC_PR_FalsePreProcessorIf` going on after an `#elif` whose test was false, from `at`,
/// where its test stopped reading.
pub(crate) fn false_side_after(
    text: &[u8],
    at: usize,
    earlier: Earlier,
    level: &mut usize,
) -> Side {
    let end = skip_to_end_of_line(text, at, Junk::Ignored).at;
    if byte_at(text, end).is_none() {
        return Side::Eof;
    }
    false_side(text, end.saturating_add(1), earlier, level)
}

/// An `#if` or `#elif` expression from `from` in `text`, read as `ParsePrecompilerIf` reads it
/// (FTEF-14.33), each macro's text being what `macros` gives: whether it is true, or FTEQCC's
/// error, and where reading it stopped, which for an expression nested too deeply (FTEF-14.12)
/// is `from`.
pub(crate) fn condition(
    text: &[u8],
    from: usize,
    macros: &dyn Fn(&str) -> Option<String>,
) -> (Result<bool, FteIfError>, usize) {
    let (value, read) = cond::fte_if(text.get(from..).unwrap_or_default(), macros);
    match value {
        Ok(value) => (Ok(value != 0), from.saturating_add(read)),
        Err(FteIfError::TooDeep) => (Err(FteIfError::TooDeep), from),
        Err(error) => (Err(error), from.saturating_add(read)),
    }
}

/// An `#elif` that `QCC_PR_FalsePreProcessorIf` tests (FTEF-14.37): the `#` at `hash`, which
/// test it reads from `at`, the first byte after `elif`, `elifdef` or `elifndef`, and whether
/// that byte is no space or tab ("malformed #elif").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Elif {
    pub(crate) hash: usize,
    pub(crate) test: ElifTest,
    pub(crate) at: usize,
    pub(crate) malformed: bool,
}

/// Where a skipped side ends (FTEF-14.37).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Skipped {
    /// At the side the `#else` or `#elif` whose `#` is at `hash` takes, whose line ends at `end`.
    Taken { hash: usize, end: LineEnd },
    /// At the line break of the block's `#endif`.
    Endif(usize),
    /// At the end of the text: "#if with no endif".
    Eof,
}

/// `QCC_PR_FalsePreProcessorIf` from `from`, the end of the line of a conditional whose side is
/// skipped (FTEF-14.37), to the side an `#else` takes, or the first `#elif` that `test` finds
/// true, or to the block's `#endif`. `test` gives an `#elif`'s value, where reading its test
/// stopped and how the rest of its line is read.
pub(crate) fn skip_side(
    text: &[u8],
    from: usize,
    earlier: Earlier,
    mut test: impl FnMut(Elif) -> (bool, usize, Junk),
) -> Skipped {
    let mut level = 1_usize;
    let mut side = false_side(text, from, earlier, &mut level);
    loop {
        match side {
            Side::Else { hash, end } => return Skipped::Taken { hash, end },
            Side::Elif {
                hash,
                test: kind,
                at,
                malformed,
            } => {
                let (value, stop, junk) = test(Elif {
                    hash,
                    test: kind,
                    at,
                    malformed,
                });
                if value {
                    let end = skip_to_end_of_line(text, stop, junk);
                    return Skipped::Taken { hash, end };
                }
                side = false_side_after(text, stop, earlier, &mut level);
            }
            Side::Endif(end) => return Skipped::Endif(end),
            Side::Eof => return Skipped::Eof,
        }
    }
}

/// Whether the name `QCC_PR_SimpleGetToken` reads from `at` in `text` is a macro as
/// `is_defined` says, as `#elifdef` (`Defined`) or `#elifndef` asks, and where reading it
/// stopped (FTEF-14.37).
pub(crate) fn elif_defined(
    text: &[u8],
    at: usize,
    test: ElifTest,
    is_defined: impl Fn(&str) -> bool,
) -> (Result<bool, Fault>, usize) {
    let (name, stop) = simple_get_token(text, at);
    if too_long(name.as_ref()) {
        return (Err(Fault::WordTooLong), stop);
    }
    let name = lossy(name.and_then(|n| text.get(n)).unwrap_or_default());
    (Ok(is_defined(&name) == (test == ElifTest::Defined)), stop)
}

impl<L: Loader> Preprocessor<L> {
    /// The text of the macro `name` as an `#if` reads it, `c->value`: the body FTEQCC stored.
    fn fte_macro_value(&self, name: &str) -> Option<String> {
        self.macros.get(name).map(|m| {
            m.text()
                .map_or_else(String::new, |text| lossy(text.bytes()))
        })
    }

    /// An `#if` or `#elif` expression from `from` in `reading`, whose directive's `#` is at
    /// `hash` (FTEF-14.33): its value, an error FTEQCC reports being reported and false, where
    /// reading it stopped, and whether the rest of its line is checked for junk, which it is not
    /// after an error, where FTEQCC's compile stops.
    pub(super) fn fte_condition(
        &self,
        run: &mut Run,
        reading: &Reading<'_>,
        hash: usize,
        from: usize,
    ) -> (bool, usize, Junk) {
        let macros = |name: &str| self.fte_macro_value(name);
        let (value, stop) = condition(reading.bytes(), from, &macros);
        match value {
            Ok(value) => (value, stop, Junk::Checked),
            Err(FteIfError::Reported(fault)) => {
                run.report(Code::E0121, fault.message(), reading.place(hash..stop));
                (false, stop, Junk::Ignored)
            }
            // FTEF-14.12: FTEQCC would read on, so what is left of the line is no junk.
            Err(FteIfError::TooDeep) => (false, stop, Junk::Ignored),
        }
    }

    /// `QCC_PR_FalsePreProcessorIf(hadtrue, ...)` from `from`, the end of the line of the
    /// conditional whose `#` is at `hash` (FTEF-14.37): the side skipped to the `#else` or the
    /// first true `#elif` after it, which open a taken side, or to the block's `#endif`; at the
    /// end of the text, "#if with no endif" at the conditional.
    pub(super) fn fte_false_side(
        &mut self,
        run: &mut Run,
        bytes: &Bytes,
        hash: usize,
        from: usize,
        earlier: Earlier,
    ) -> Resume {
        let text = bytes.bytes();
        let reading = bytes.reading();
        let skipped = skip_side(text, from, earlier, |elif| {
            if elif.malformed {
                // `QCC_PR_ParseError(ERR_UNKNOWNPUCTUATION, "malformed #elif\n");` ends the
                // reading there, before the test (FTEF-14.76): no side is taken.
                let other = elif.hash;
                let span = reading.place(other..elif.at.max(other.saturating_add(1)));
                run.report(Code::E0121, "malformed #elif", span);
                return (false, elif.at, Junk::Ignored);
            }
            match elif.test {
                ElifTest::Expression => self.fte_condition(run, &reading, elif.hash, elif.at),
                ElifTest::Defined | ElifTest::NotDefined => {
                    let defined = |name: &str| self.macros.contains_key(name);
                    match elif_defined(text, elif.at, elif.test, defined) {
                        (Ok(value), stop) => (value, stop, Junk::Checked),
                        (Err(fault), stop) => {
                            run.report(
                                Code::E0121,
                                fault.message(),
                                reading.place(elif.hash..stop),
                            );
                            (false, stop, Junk::Ignored)
                        }
                    }
                }
            }
        });
        match skipped {
            Skipped::Taken { hash: other, end } => {
                self.fte.ifs = self.fte.ifs.saturating_add(1);
                end.resume(run, &reading, other)
            }
            Skipped::Endif(end) => Resume::At(end),
            Skipped::Eof => {
                let at = reading.place(hash..from.max(hash.saturating_add(1)));
                run.report(Code::E0110, "#if with no endif", at);
                Resume::End
            }
        }
    }

    /// `#if`, `#ifdef` or `#ifndef` whose `#` is at `hash` in `bytes`, with its test, the name it
    /// tests and its line's end as they were read.
    pub(super) fn fte_if(
        &mut self,
        run: &mut Run,
        bytes: &Bytes,
        hash: usize,
        (test, name, end): (IfTest, Range<usize>, LineEnd),
    ) -> Resume {
        let text = bytes.bytes();
        let reading = bytes.reading();
        let (value, end) = match test {
            IfTest::Expression(from) => {
                let (value, stop, junk) = self.fte_condition(run, &reading, hash, from);
                (value, skip_to_end_of_line(text, stop, junk))
            }
            IfTest::Defined | IfTest::NotDefined => {
                let name = lossy(text.get(name).unwrap_or_default());
                let defined = self.macros.contains_key(&name);
                (defined == (test == IfTest::Defined), end)
            }
        };
        let resume = end.resume(run, &reading, hash);
        if value {
            self.fte.ifs = self.fte.ifs.saturating_add(1);
            return resume;
        }
        self.fte_false_side(run, bytes, hash, end.at, Earlier::NoSideTaken)
    }

    /// `#else` or `#elif` whose `#` is at `hash` in `bytes`, on a side that is taken.
    pub(super) fn fte_else(
        &mut self,
        run: &mut Run,
        bytes: &Bytes,
        hash: usize,
        end: LineEnd,
    ) -> Resume {
        let reading = bytes.reading();
        if self.fte.ifs == 0 {
            // FTEQCC's compile stops at the error, so the line's rest is no error too.
            run.report(
                Code::E0109,
                "#else outside of #if",
                reading.place(hash..end.at.max(hash.saturating_add(1))),
            );
            return Resume::At(end.at);
        }
        self.fte.ifs = self.fte.ifs.saturating_sub(1);
        end.report_junk(run, &reading, hash);
        self.fte_false_side(run, bytes, hash, end.at, Earlier::SideTaken)
    }
}
