// SPDX-License-Identifier: GPL-3.0-or-later

//! A place in a text as a person reads it: its line and its column.

use std::path::{Path, PathBuf};

use qc_ide::Span;
use serde::{Deserialize, Serialize};

/// Why a [`Location`] names no place in a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beyond {
    /// Its line or its column is 0; both count from 1.
    Zero,
    /// The text has fewer lines than its line: it has `lines`.
    NoLine {
        /// How many lines the text has.
        lines: usize,
    },
    /// Its line is shorter than its column: the line has `length` characters, so its last
    /// column, its end, is one more.
    PastEnd {
        /// How many characters the line has.
        length: usize,
    },
}

/// A place in a file as a person reads it: a line and a column, both from 1, the column
/// counting characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Location {
    line: u32,
    column: u32,
}

impl Location {
    /// The location of byte `offset` of `text`; an offset past the end is the end. Only LF
    /// ends a line, as the lexer reads it (QC-1.2), and text that is not UTF-8 counts one
    /// character for each replacement character a lossy decoding gives it, as the editor shows
    /// it.
    #[must_use]
    pub fn of(text: &[u8], offset: usize) -> Self {
        let before = text.get(..offset).unwrap_or(text);
        let start = before
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |newline| newline.saturating_add(1));
        let breaks = before
            .iter()
            .map(|&b| usize::from(b == b'\n'))
            .sum::<usize>();
        let chars = String::from_utf8_lossy(before.get(start..).unwrap_or_default())
            .chars()
            .count();
        Self {
            line: one_based(breaks),
            column: one_based(chars),
        }
    }

    /// Line `line`, column `column`, both from 1.
    #[must_use]
    pub const fn new(line: u32, column: u32) -> Self {
        Self { line, column }
    }

    /// The byte offset of this location in `text`, the inverse of [`Location::of`]: a column
    /// one past a line's last character is its end.
    ///
    /// # Errors
    ///
    /// [`Beyond`] when `text` has no such line, or the line no such column.
    pub fn offset_in(self, text: &[u8]) -> Result<usize, Beyond> {
        let (Some(skip), Some(column)) = (self.line.checked_sub(1), self.column.checked_sub(1))
        else {
            return Err(Beyond::Zero);
        };
        let breaks = text.iter().enumerate().filter(|&(_, &b)| b == b'\n');
        let start = core::iter::once(0)
            .chain(breaks.map(|(at, _)| at.saturating_add(1)))
            .nth(usize::try_from(skip).unwrap_or(usize::MAX))
            .ok_or_else(|| Beyond::NoLine {
                lines: text.split(|&b| b == b'\n').count(),
            })?;
        let line = text.get(start..).unwrap_or_default();
        let line = line.split(|&b| b == b'\n').next().unwrap_or(line);
        let mut left = usize::try_from(column).unwrap_or(usize::MAX);
        let mut at = start;
        let mut length = 0_usize;
        for chunk in line.utf8_chunks() {
            let invalid = (!chunk.invalid().is_empty()).then_some(chunk.invalid().len());
            let widths = chunk.valid().chars().map(char::len_utf8).chain(invalid);
            for width in widths {
                if left == 0 {
                    return Ok(at);
                }
                left = left.saturating_sub(1);
                at = at.saturating_add(width);
                length = length.saturating_add(1);
            }
        }
        if left == 0 {
            Ok(at)
        } else {
            Err(Beyond::PastEnd { length })
        }
    }

    /// The line, from 1.
    #[must_use]
    pub const fn line(self) -> u32 {
        self.line
    }

    /// The column, from 1, in characters.
    #[must_use]
    pub const fn column(self) -> u32 {
        self.column
    }
}

/// `count` plus one, as a `u32`, saturating at its largest value.
fn one_based(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX).saturating_add(1)
}

/// A file and a place in it: a span, with where it starts as a person reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// The file, as the project graph names it.
    pub path: PathBuf,
    /// The span's first byte.
    pub start: usize,
    /// The byte after the span.
    pub end: usize,
    /// Where the span starts.
    pub location: Location,
}

impl Place {
    /// Where `span` is in the file at `path`, whose text is `text`.
    pub(crate) fn of(path: &Path, text: &[u8], span: Span) -> Self {
        Self {
            path: path.to_path_buf(),
            start: span.start,
            end: span.end,
            location: Location::of(text, span.start),
        }
    }
}
