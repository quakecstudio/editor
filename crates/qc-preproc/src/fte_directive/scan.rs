// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_NewLine, QCC_PR_LexWhitespace, QCC_PR_SkipToEndOfLine

//! Reading a directive's text as bytes: white space and comments, where a line starts, and where a
//! directive's line ends.

use qc_lexer::{Code, is_fteqcc_whitespace};

use super::state::Resume;
use crate::fte_macro::Reading;
use crate::run::Run;

/// "unexpected tokens at end of line" (FTEF-14.35).
const JUNK: &str = "unexpected tokens at end of line";

/// The byte at `at` of a text FTEQCC reads, `None` at its end, which a NUL is.
pub(crate) fn byte_at(text: &[u8], at: usize) -> Option<u8> {
    text.get(at).copied().filter(|&b| b != 0)
}

/// `qcc_islineending`: a LF, or a CR not before a LF.
pub(crate) fn line_ending(byte: u8, next: Option<u8>) -> bool {
    byte == b'\n' || (byte == b'\r' && next != Some(b'\n'))
}

/// `qcc_iswhitesameline`: a space or a tab.
pub(super) const fn blank(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

/// The offset after the spaces and tabs from `at`.
pub(crate) fn skip_blanks(text: &[u8], mut at: usize) -> usize {
    while byte_at(text, at).is_some_and(blank) {
        at = at.saturating_add(1);
    }
    at
}

/// How a text starts, for a `#` at its start (FTEF-14.52).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextStart {
    /// A compiled file: `QCC_PR_CompileFile` calls `QCC_PR_NewLine` at its start, which skips
    /// spaces and tabs.
    Compiled,
    /// An `#include`d file: `QCC_PR_Precompiler` is called at its first byte, with no spaces
    /// skipped.
    Included,
    /// A macro's expansion, whose start is no line's.
    Chunk,
}

/// Whether `QCC_PR_NewLine`, or `QCC_PR_Precompiler` at a file's start, reads the `#` at
/// `hash` (FTEF-14.52, FTEF-14.53): only spaces and tabs stand between it and a line ending
/// before it that the code read from `from` does not pass over with a `\`, or, as `start` says,
/// the text's start. `from` is where the code before the `#` is read from: the end of the token
/// before it, or where reading went on after a directive.
pub(crate) fn starts_line(text: &[u8], from: usize, hash: usize, start: TextStart) -> bool {
    let before = text.get(..hash).unwrap_or_default();
    let line = before
        .iter()
        .rposition(|&b| !blank(b))
        .map(|at| (at, before.get(at).copied()));
    match line {
        Some((_, Some(b'\n' | b'\r'))) => !joined(text, from, hash),
        Some(_) => false,
        None => match start {
            TextStart::Compiled => true,
            TextStart::Included => hash == 0,
            TextStart::Chunk => false,
        },
    }
}

/// Whether the code read from `from` reaches the `#` at `hash` over a `\` and the line break
/// after it, with no line ending the white-space reader passes after them: in code
/// `QCC_PR_LexPunctuation` passes over both (`pr_file_p+=2;`, FTEF-13.2) and calls no
/// `QCC_PR_NewLine`, so the `#` starts no directive (FTEF-14.53). Only white space, comments
/// and such joins stand between `from` and `hash`.
pub(super) fn joined(text: &[u8], from: usize, hash: usize) -> bool {
    let mut at = from;
    let mut joined = false;
    loop {
        let (Gap::Text(stop) | Gap::Unclosed(stop)) = whitespace(text, at) else {
            return false;
        };
        if stop >= hash {
            return joined && stop == hash;
        }
        let Some(after) = join_end(text, stop) else {
            return false;
        };
        joined = true;
        at = after;
    }
}

/// Where `QCC_PR_LexPunctuation` reads on after a `\` at `at` that a line break follows: after a
/// CR LF (`pr_file_p+=3;`), or after a lone CR or LF (`pr_file_p+=2;`); `None` when no `\` and
/// line break are at `at` (FTEF-13.2).
fn join_end(text: &[u8], at: usize) -> Option<usize> {
    if byte_at(text, at) != Some(b'\\') {
        return None;
    }
    let next = |by: usize| text.get(at.saturating_add(by)).copied();
    match (next(1), next(2)) {
        (Some(b'\r'), Some(b'\n')) => Some(at.saturating_add(3)),
        (Some(b'\r' | b'\n'), _) => Some(at.saturating_add(2)),
        _ => None,
    }
}

/// Where `QCC_PR_LexWhitespace(false)` stops (FTEF-14.45).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gap {
    /// At this byte, which is no white space and starts no comment, or at the end of the text.
    Text(usize),
    /// At this `#`, the first byte after a line ending and the spaces and tabs after it, where
    /// `QCC_PR_NewLine` calls `QCC_PR_Precompiler`.
    LineStart(usize),
    /// At the end of the text, inside the `/* */` comment that starts at this offset: FTEQCC's
    /// "EOF inside comment" (FTEF-14.67).
    Unclosed(usize),
}

/// FTEQCC's error for a `/* */` comment the text ends in (FTEF-14.67).
pub(crate) const EOF_IN_COMMENT: &str = "EOF inside comment";

/// Why [`Preprocessor::fte_whitespace`] read no further than the white space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WhiteStop {
    /// A directive it ran ended the text (`#eof`, `#package`).
    Ended,
    /// The text ends in the `/* */` comment that starts at this offset, FTEQCC's "EOF inside
    /// comment" (FTEF-14.67).
    Unclosed(usize),
}

/// `QCC_PR_LexWhitespace(false)` from `at`: past white space (`qcc_iswhite`), `//` comments to
/// their line break and `/* */` comments, up to the first other byte or a `#` at a line's
/// start ([`Gap`]). A `/* */` comment that does not end runs to the end of the text, where
/// FTEQCC reports "EOF inside comment" ([`Gap::Unclosed`]).
pub(crate) fn whitespace(text: &[u8], mut at: usize) -> Gap {
    let new_line = |at: usize| {
        let at = skip_blanks(text, at);
        (byte_at(text, at) == Some(b'#')).then_some(Gap::LineStart(at))
    };
    loop {
        while let Some(b) = byte_at(text, at).filter(|&b| is_fteqcc_whitespace(b)) {
            at = at.saturating_add(1);
            if line_ending(b, text.get(at).copied()) {
                if let Some(gap) = new_line(at) {
                    return gap;
                }
                at = skip_blanks(text, at);
            }
        }
        let next = text.get(at.saturating_add(1)).copied();
        match (byte_at(text, at), next) {
            (Some(b'/'), Some(b'/')) => {
                while let Some(b) = byte_at(text, at) {
                    if line_ending(b, text.get(at.saturating_add(1)).copied()) {
                        break;
                    }
                    at = at.saturating_add(1);
                }
                if byte_at(text, at).is_some() {
                    at = at.saturating_add(1);
                }
                if let Some(gap) = new_line(at) {
                    return gap;
                }
            }
            (Some(b'/'), Some(b'*')) => {
                let open = at;
                at = at.saturating_add(1);
                loop {
                    at = at.saturating_add(1);
                    if byte_at(text, at.saturating_add(1)).is_none() {
                        return Gap::Unclosed(open);
                    }
                    if text.get(at..at.saturating_add(2)) == Some(b"*/") {
                        break;
                    }
                }
                at = at.saturating_add(2);
            }
            _ => return Gap::Text(at.min(text.len())),
        }
    }
}

/// Where `QCC_PR_SkipToEndOfLine` ends a directive's line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineEnd {
    /// The offset of the line break, or the end of the text.
    pub(crate) at: usize,
    /// Whether it was asked to check the line and found a byte that is no white space, outside
    /// a comment, before any `//`: "unexpected tokens at end of line", an error (FTEF-14.35).
    pub(crate) junk: bool,
}

impl LineEnd {
    /// Reading goes on at this end of the line of the directive whose `#` is at `hash` in
    /// `reading`; its junk is "unexpected tokens at end of line" (FTEF-14.35).
    pub(super) fn resume(self, run: &mut Run, reading: &Reading<'_>, hash: usize) -> Resume {
        self.report_junk(run, reading, hash);
        Resume::At(self.at)
    }

    /// Reports this line's junk, for a directive whose reading goes on elsewhere than its end.
    pub(super) fn report_junk(self, run: &mut Run, reading: &Reading<'_>, hash: usize) {
        if self.junk {
            let at = reading.place(hash..self.at.max(hash.saturating_add(1)));
            run.report(Code::E0121, JUNK, at);
        }
    }
}

/// Whether `QCC_PR_SkipToEndOfLine` is called with `errorifnonwhite` (FTEF-14.35).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Junk {
    /// The line's junk is "unexpected tokens at end of line".
    Checked,
    /// The line is read with no check.
    Ignored,
}

/// `QCC_PR_SkipToEndOfLine(errorifnonwhite)` from `at` (FTEF-14.35): to the line break or the
/// end of the text, passing over `/* */` comments, strings before any `//`, and each `\` and
/// line break, in a `//` comment too. With [`Junk::Checked`] the first byte that is no white
/// space, outside a comment and before a `//`, a string's `"` included, is junk.
pub(crate) fn skip_to_end_of_line(text: &[u8], mut at: usize, junk_is: Junk) -> LineEnd {
    let check = junk_is == Junk::Checked;
    let mut comments = true;
    let mut junk = false;
    loop {
        let Some(byte) = byte_at(text, at).filter(|&b| b != b'\n') else {
            return LineEnd {
                at: at.min(text.len()),
                junk,
            };
        };
        let rest = text.get(at..).unwrap_or_default();
        if comments && rest.starts_with(b"/*") {
            at = at.saturating_add(2);
            while byte_at(text, at).is_some() {
                if text.get(at..at.saturating_add(2)) == Some(b"*/") {
                    at = at.saturating_add(2);
                    break;
                }
                at = at.saturating_add(1);
            }
        } else if comments && rest.starts_with(b"//") {
            comments = false;
            at = at.saturating_add(2);
        } else if rest.starts_with(b"\\\r\n") {
            at = at.saturating_add(3);
        } else if comments && byte == b'"' {
            junk |= check;
            at = at.saturating_add(1);
            while let Some(b) = byte_at(text, at) {
                let next = text.get(at.saturating_add(1)).copied();
                match (b, next) {
                    (b'\n', _) => break,
                    (b'"', _) => {
                        at = at.saturating_add(1);
                        break;
                    }
                    (b'\\', Some(b'"' | b'\\')) => at = at.saturating_add(2),
                    _ => at = at.saturating_add(1),
                }
            }
        } else if rest.starts_with(b"\\\n") {
            at = at.saturating_add(2);
        } else {
            junk |= check && comments && !is_fteqcc_whitespace(byte);
            at = at.saturating_add(1);
        }
    }
}
