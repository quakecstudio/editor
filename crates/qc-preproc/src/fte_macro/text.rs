// SPDX-License-Identifier: GPL-3.0-or-later

//! A text made of others, which knows where each of its bytes came from.

use std::ops::Range;

use qc_lexer::Span;

use crate::{FileId, FileSpan};

/// Where a run of a [`Text`]'s bytes came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Origin {
    /// Copied from a file: the run's first byte is the file's byte `at`.
    Copied { file: FileId, at: usize },
    /// Made by an expansion (a `#` string's quotes and escapes, a built-in constant's value,
    /// `__VA_COUNT__`'s number), standing for the text at this span.
    Made(FileSpan),
}

impl Origin {
    /// The origin of the byte `offset` bytes into a run that starts with this origin.
    fn advanced(self, offset: usize) -> Self {
        match self {
            Self::Copied { file, at } => Self::Copied {
                file,
                at: at.saturating_add(offset),
            },
            Self::Made(span) => Self::Made(span),
        }
    }
}

/// Text FTEQCC reads as a macro's: a body as `QCC_PR_PreProcessor_Define` stored it, an
/// argument, or an expansion's chunk, each byte with where it came from.
#[derive(Clone, Debug, Default)]
pub(crate) struct Text {
    pub(super) bytes: Vec<u8>,
    /// Each run of `bytes`, by the offset it starts at, in order, and where it came from.
    runs: Vec<(usize, Origin)>,
}

impl Text {
    /// `bytes` made by no file's text, standing for `at`: a module's define (PRJ-5.4).
    pub(crate) fn made(bytes: &[u8], at: FileSpan) -> Self {
        let mut text = Self::default();
        text.push(bytes, Origin::Made(at));
        text
    }

    /// The text's bytes.
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Writes `bytes`, which came from `origin`, at the end.
    pub(super) fn push(&mut self, bytes: &[u8], origin: Origin) {
        if bytes.is_empty() {
            return;
        }
        let start = self.bytes.len();
        let joins = self
            .runs
            .last()
            .is_some_and(|&(run, last)| last.advanced(start.saturating_sub(run)) == origin);
        if !joins {
            self.runs.push((start, origin));
        }
        self.bytes.extend_from_slice(bytes);
    }

    /// Writes the bytes `range` of `other` at the end, each with its origin there.
    pub(super) fn push_from(&mut self, other: &Self, range: Range<usize>) {
        let mut at = range.start;
        while let Some((origin, run_end)) = other.origin(at).filter(|_| at < range.end) {
            let end = run_end.min(range.end);
            self.push(other.bytes.get(at..end).unwrap_or_default(), origin);
            at = end;
        }
    }

    /// The origin of the byte at `at` and the end of its run.
    pub(super) fn origin(&self, at: usize) -> Option<(Origin, usize)> {
        if at >= self.bytes.len() {
            return None;
        }
        let index = self
            .runs
            .partition_point(|&(start, _)| start <= at)
            .checked_sub(1)?;
        let &(start, origin) = self.runs.get(index)?;
        let end = self
            .runs
            .get(index.saturating_add(1))
            .map_or(self.bytes.len(), |&(next, _)| next);
        Some((origin.advanced(at.saturating_sub(start)), end))
    }

    /// Drops the bytes from `len` on (`*bufferlen = whitestart;`).
    pub(super) fn truncate(&mut self, len: usize) {
        self.bytes.truncate(len);
        while self.runs.last().is_some_and(|&(start, _)| start >= len) {
            self.runs.pop();
        }
    }

    /// Drops white space (spaces and tabs, `qcc_iswhitesameline`) at the end.
    pub(super) fn trim_end(&mut self) {
        let kept = self
            .bytes
            .iter()
            .rposition(|&b| b != b' ' && b != b'\t')
            .map_or(0, |last| last.saturating_add(1));
        self.truncate(kept);
    }

    /// Where the bytes `range` stand in the source, and whether they are the source's bytes
    /// there (QC-9.7): bytes of one copied run are their span; others are at where their first
    /// byte came from, through where their last did when both were copied in order from one
    /// file. A range at the end stands where the last byte does.
    pub(crate) fn place(&self, range: Range<usize>) -> Option<(FileSpan, bool)> {
        let last_byte = self.bytes.len().checked_sub(1)?;
        let start = range.start.min(last_byte);
        let (file, at, run_end) = match self.origin(start)? {
            (Origin::Copied { file, at }, run_end) => (file, at, run_end),
            (Origin::Made(span), _) => return Some((span, false)),
        };
        let len = range.end.saturating_sub(start);
        if range.end <= run_end {
            let span = Span::new(at, at.saturating_add(len));
            return Some((FileSpan { file, span }, true));
        }
        let last = range
            .end
            .checked_sub(1)
            .and_then(|i| self.origin(i.min(last_byte)));
        let end = match last {
            Some((Origin::Copied { file: f, at: a }, _)) if f == file && a >= at => {
                a.saturating_add(1)
            }
            _ => at.saturating_add(run_end.saturating_sub(start)),
        };
        Some((
            FileSpan {
                file,
                span: Span::new(at, end),
            },
            false,
        ))
    }
}

/// The body of a macro that has no stored text: under FTEQCC every macro has one.
pub(super) static NO_TEXT: Text = Text {
    bytes: Vec::new(),
    runs: Vec::new(),
};

/// Where a text FTEQCC reads is: a file, or an expansion's chunk, with the use that wrote it,
/// where a byte of no place stands.
#[derive(Clone, Copy)]
pub(crate) enum Reading<'a> {
    File(FileId, &'a [u8]),
    Chunk(&'a Text, FileSpan),
}

impl Reading<'_> {
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Self::File(_, bytes) => bytes,
            Self::Chunk(text, _) => text.bytes(),
        }
    }

    /// Where the byte at `at` came from.
    pub(super) fn origin(&self, at: usize) -> Origin {
        match self {
            Self::File(file, _) => Origin::Copied { file: *file, at },
            Self::Chunk(text, use_) => text
                .origin(at)
                .map_or(Origin::Made(*use_), |(origin, _)| origin),
        }
    }

    /// The bytes `range` as a [`Text`], each with where it came from.
    pub(super) fn copy(&self, range: Range<usize>) -> Text {
        let mut out = Text::default();
        match self {
            Self::File(file, bytes) => {
                let origin = Origin::Copied {
                    file: *file,
                    at: range.start,
                };
                out.push(bytes.get(range).unwrap_or_default(), origin);
            }
            Self::Chunk(text, _) => out.push_from(text, range),
        }
        out
    }

    /// Where the bytes `range` stand in the source: their span in a file, or in a chunk where
    /// [`Text::place`] puts them, or else the use that wrote the chunk.
    pub(crate) fn place(&self, range: Range<usize>) -> FileSpan {
        match self {
            Self::File(file, _) => FileSpan {
                file: *file,
                span: Span::new(range.start, range.end),
            },
            Self::Chunk(text, use_) => text.place(range).map_or(*use_, |(span, _)| span),
        }
    }
}
