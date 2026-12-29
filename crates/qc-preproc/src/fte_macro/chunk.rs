// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_IncludeChunkEx

//! The text of one expansion, read token by token.

use std::ops::Range;
use std::rc::Rc;

use qc_lexer::{Span, TokenKind};

use super::text::Text;
use crate::fte_directive::{Bytes, Resume, TextStart};
use crate::run::{Item, Place};
use crate::token_stream::{Lexing, TokenStream, moved_frames};
use crate::vanilla_macro::quote_bytes;
use crate::{ExpansionId, FileSpan, PpToken, fte_directive};

/// The reading of one FTEQCC expansion: the chunk `QCC_PR_IncludeChunkEx` includes, which
/// stays open until reading goes past its last token (FTEF-14.17).
pub(crate) struct ChunkReader {
    pub(super) text: Rc<Text>,
    /// The line a built-in constant read in this chunk has: `currentchunk->currentlinenumber`,
    /// the line FTEQCC was reading when it included the chunk (FTEF-14.27).
    pub(super) line: i32,
    /// The name a `#pragma file` read in the chunk gave, `s_filen` until the chunk ends
    /// (FTEF-14.74, FTEF-14.46).
    pub(super) file_name: Option<Vec<u8>>,
    /// The line a `#pragma line` read in the chunk gave the chunk's line starting at this
    /// offset (FTEF-14.43).
    pub(super) line_base: Option<(usize, i32)>,
    pub(super) id: ExpansionId,
    /// The use the chunk is the expansion of, where a token of no place stands.
    pub(super) at: FileSpan,
    /// The macro the chunk is an expansion of, `chunk->cnst`.
    pub(crate) name: String,
    pub(super) stream: TokenStream,
    /// The text a macro used in the chunk took as its arguments, whose lexical errors are
    /// not this chunk's (FTEF-14.22).
    pub(super) consumed: Vec<Span>,
    /// The offsets of the line breaks in the chunk's text, so the line a use in it ends on is
    /// found without counting them again for each use (FTEF-14.27).
    pub(super) breaks: Vec<usize>,
    /// Whether the token read last was a built-in constant, whose value is a chunk of its own,
    /// so the next token touches nothing (FTEF-14.17).
    pub(super) detached: bool,
}

/// The text a string token lexed under `macroinstrings` is written as, when its source bytes
/// hold a `#` (FTEF-12.12): its bytes, quoted, so that a reader that lexes the written text
/// again, with no macros to look up, reads the text a `#NAME` in it wrote.
pub(crate) fn macro_string_spelling(
    kind: &TokenKind,
    source: &[u8],
    macro_strings: bool,
) -> Option<String> {
    match kind {
        TokenKind::String(bytes) if macro_strings && source.contains(&b'#') => {
            Some(quote_bytes(bytes))
        }
        _ => None,
    }
}

impl ChunkReader {
    /// The next token of the chunk, written against the one before it when nothing stands
    /// between them in the chunk's text (QC-9.16).
    pub(crate) fn next_item(&mut self, macro_strings: bool) -> Option<Item> {
        let index = self.stream.pos;
        let token = self.stream.tokens.get(index)?.clone();
        self.stream.pos = index.saturating_add(1);
        let (span, verbatim) = self.place(token.span.range());
        let bytes = self.text.bytes.get(token.span.range()).unwrap_or_default();
        let spelling = macro_string_spelling(&token.kind, bytes, macro_strings)
            .or_else(|| (!verbatim).then(|| made_spelling(&token.kind, bytes)));
        let detached = std::mem::take(&mut self.detached);
        let follows = index
            .checked_sub(1)
            .and_then(|before| self.stream.tokens.get(before))
            .filter(|before| !detached && before.span.end == token.span.start)
            .map(|before| self.place(before.span.range()).0);
        let kind = moved_frames(token.kind, |name| self.place(name.range()).0.span);
        Some(Item {
            tok: PpToken {
                kind,
                span,
                expansion: Some(self.id),
                spelling,
                follows,
            },
            hide: None,
            place: Place::Chunk(token.span.end),
        })
    }

    /// Where the bytes `range` of the chunk stand ([`Text::place`]), a token of the chunk
    /// always standing somewhere.
    pub(super) fn place(&self, range: Range<usize>) -> (FileSpan, bool) {
        self.text.place(range).unwrap_or((self.at, false))
    }

    /// Marks the token read last as a built-in constant's (FTEF-14.17).
    pub(crate) fn detach(&mut self) {
        self.detached = true;
    }

    /// The offset of the next token when it is a `#` that starts a line of the chunk, which
    /// `QCC_PR_NewLine` reads as a directive (FTEF-14.46, FTEF-14.53).
    pub(crate) fn directive_at(&self) -> Option<usize> {
        let token = self.stream.tokens.get(self.stream.pos)?;
        let hash = token.span.start;
        (token.kind == TokenKind::Punct(qc_lexer::Punct::Hash)
            && fte_directive::starts_line(
                self.text.bytes(),
                self.stream.code_start(hash),
                hash,
                TextStart::Chunk,
            ))
        .then_some(hash)
    }

    /// The chunk's text from where reading stands, lexed again when it was lexed otherwise than
    /// `lexing` lexes it (FTEF-12.12).
    pub(crate) fn refresh(&mut self, lexing: Lexing<'_>) {
        self.stream.refresh(&self.text.bytes, lexing);
    }

    /// The chunk's text as a directive reads it.
    pub(crate) fn bytes(&self) -> Bytes {
        Bytes::Chunk(Rc::clone(&self.text), self.at)
    }

    /// Reading of the chunk goes on at `resume`, after the directive at `hash`, whose text is
    /// read as no code.
    pub(crate) fn resume(&mut self, hash: usize, resume: Resume, lexing: Lexing<'_>) {
        let end = match resume {
            Resume::At(end) => {
                self.stream.resume_at(&self.text.bytes, end, lexing);
                end
            }
            Resume::End => {
                self.stream.pos = self.stream.tokens.len();
                self.text.bytes.len()
            }
        };
        self.consumed.push(Span::new(hash, end));
    }

    /// Gives the chunk the name `name` from here on, as `#pragma file` does (FTEF-14.74).
    pub(crate) fn rename(&mut self, name: Vec<u8>) {
        self.file_name = Some(name);
    }

    /// The name `#pragma file` gave the chunk, if any.
    pub(crate) fn file_name(&self) -> Option<&[u8]> {
        self.file_name.as_deref()
    }

    /// Numbers the chunk's line starting at `from` as `line`, as `#pragma line` does
    /// (FTEF-14.43).
    pub(crate) fn renumber(&mut self, from: usize, line: i32) {
        self.line_base = Some((from, line));
    }

    /// FTEQCC's `pr_source_line` at the offset `at` of the chunk: 1 at its start and one more
    /// for each line break before `at`, or as the last `#pragma line` before it numbers it
    /// (FTEF-14.27, FTEF-14.43).
    pub(super) fn line_at(&self, at: usize) -> i32 {
        let count = |at: usize| {
            let breaks = self.breaks.partition_point(|&b| b < at);
            u32::try_from(breaks).unwrap_or(u32::MAX)
        };
        // As in a file (`Preprocessor::fte_line`), the base is set as the chunk's reading passes
        // the pragma, and no offset before it is asked for after that.
        match self.line_base {
            Some((from, line)) => line.wrapping_add_unsigned(count(at).saturating_sub(count(from))),
            None => 1_i32.wrapping_add_unsigned(count(at)),
        }
    }
}

/// The spelling of a token of the kind `kind` whose text `bytes` an expansion made (QC-9.16):
/// a string's value as a literal that reads back as it ([`quote_bytes`]), or the text.
pub(super) fn made_spelling(kind: &TokenKind, bytes: &[u8]) -> String {
    match kind {
        TokenKind::String(value) => quote_bytes(value),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}
