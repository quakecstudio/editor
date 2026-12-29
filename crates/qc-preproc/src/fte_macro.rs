// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_CheckCompConst, QCC_PR_ExpandPreProcessorMacro, QCC_PR_ExpandStrCatMarkup, QCC_PR_PreProcessor_Define, QCC_PR_IncludeChunkEx, QCC_PR_LexWhitespace, QCC_PR_SimpleGetToken, QCC_PR_SkipToEndOfLine
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_cmdlib.c, QCC_COM_Parse2

//! FTEQCC's macros (`docs/spec/dialect-fteqcc.md` FTEF-14.13 to FTEF-14.74, and
//! `docs/spec/language.md` QC-9.16), ported from FTEQCC's behaviour under ADR-0017's
//! clean-port policy. FTEQCC keeps a macro's body as the text `QCC_PR_PreProcessor_Define`
//! stored, finds a use's arguments by scanning the text after its `(`, writes the expansion as
//! text with the arguments copied in as the use wrote them (`QCC_PR_ExpandPreProcessorMacro`),
//! and lexes that text as a chunk of its own (`QCC_PR_IncludeChunkEx`), reading a macro used in
//! the chunk from the chunk's text. This module does the same: a [`Text`] is such a text with
//! where each byte came from, so every token lexed from it keeps its span in the source
//! (QC-9.7), and a [`ChunkReader`] reads the tokens of one expansion. The FTEQCC function each
//! function follows is named in its rustdoc.

use crate::fte_print::MessageStyle;
use crate::fte_tables::FteFlag;
use std::ops::Range;
use std::rc::Rc;

use qc_lexer::{Code, Dialect, Span, TokenKind, is_fteqcc_whitespace, is_name_char, is_name_start};

use crate::fte_directive::{
    self, Bytes, Definer, FTE_MAX_MACRO_NAME, Gap, Resume, TextStart, WORD_TOO_LONG, WhiteStop,
    byte_at, simple_get_token, skip_blanks, too_long, whitespace,
};
use crate::{
    Body, Expansion, ExpansionId, FTE_MAX_EXPANDED_TOKENS, FTE_MAX_OPEN_CHUNKS, FileId, FileSpan,
    Item, Lexing, Loader, Macro, Place, PpToken, Preprocessor, Run, TokenStream, Variadic,
    moved_frames, quote_bytes,
};

/// A block comment's `/*` and `*/`, past which its end is.
const COMMENT_MARKS: usize = 4;

/// The most parameters an FTEQCC macro has: `MAXCONSTANTPARAMS` in FTEQCC's `qcc.h`,
/// `#define MAXCONSTANTPARAMS 32` (FTEF-14.23).
const FTE_MAX_PARAMS: usize = 32;

/// The length a macro parameter's name stays under: `MAXCONSTANTPARAMLENGTH` in `qcc.h`,
/// `#define MAXCONSTANTPARAMLENGTH 32` (FTEF-14.23).
const FTE_MAX_PARAM_LENGTH: usize = 32;

/// The most bytes of a token `QCC_COM_Parse2` keeps: its `qcc_token` is `char qcc_token[1024]`
/// and it stores a byte only `if (len < sizeof(qcc_token)-1)` (FTEF-14.25).
const FTE_MAX_TOKEN: usize = 1023;

/// Where a run of a [`Text`]'s bytes came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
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
    bytes: Vec<u8>,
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
    fn push(&mut self, bytes: &[u8], origin: Origin) {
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
    fn push_from(&mut self, other: &Self, range: Range<usize>) {
        let mut at = range.start;
        while let Some((origin, run_end)) = other.origin(at).filter(|_| at < range.end) {
            let end = run_end.min(range.end);
            self.push(other.bytes.get(at..end).unwrap_or_default(), origin);
            at = end;
        }
    }

    /// The origin of the byte at `at` and the end of its run.
    fn origin(&self, at: usize) -> Option<(Origin, usize)> {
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
    fn truncate(&mut self, len: usize) {
        self.bytes.truncate(len);
        while self.runs.last().is_some_and(|&(start, _)| start >= len) {
            self.runs.pop();
        }
    }

    /// Drops white space (spaces and tabs, `qcc_iswhitesameline`) at the end.
    fn trim_end(&mut self) {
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
    fn origin(&self, at: usize) -> Origin {
        match self {
            Self::File(file, _) => Origin::Copied { file: *file, at },
            Self::Chunk(text, use_) => text
                .origin(at)
                .map_or(Origin::Made(*use_), |(origin, _)| origin),
        }
    }

    /// The bytes `range` as a [`Text`], each with where it came from.
    fn copy(&self, range: Range<usize>) -> Text {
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

/// The reading of one FTEQCC expansion: the chunk `QCC_PR_IncludeChunkEx` includes, which
/// stays open until reading goes past its last token (FTEF-14.17).
pub(crate) struct ChunkReader {
    text: Rc<Text>,
    /// The line a built-in constant read in this chunk has: `currentchunk->currentlinenumber`,
    /// the line FTEQCC was reading when it included the chunk (FTEF-14.27).
    line: i32,
    /// The name a `#pragma file` read in the chunk gave, `s_filen` until the chunk ends
    /// (FTEF-14.74, FTEF-14.46).
    file_name: Option<Vec<u8>>,
    /// The line a `#pragma line` read in the chunk gave the chunk's line starting at this
    /// offset (FTEF-14.43).
    line_base: Option<(usize, i32)>,
    id: ExpansionId,
    /// The use the chunk is the expansion of, where a token of no place stands.
    at: FileSpan,
    /// The macro the chunk is an expansion of, `chunk->cnst`.
    pub(crate) name: String,
    stream: TokenStream,
    /// The text a macro used in the chunk took as its arguments, whose lexical errors are
    /// not this chunk's (FTEF-14.22).
    consumed: Vec<Span>,
    /// The offsets of the line breaks in the chunk's text, so the line a use in it ends on is
    /// found without counting them again for each use (FTEF-14.27).
    breaks: Vec<usize>,
    /// Whether the token read last was a built-in constant, whose value is a chunk of its own,
    /// so the next token touches nothing (FTEF-14.17).
    detached: bool,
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
    fn place(&self, range: Range<usize>) -> (FileSpan, bool) {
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
    fn line_at(&self, at: usize) -> i32 {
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
fn made_spelling(kind: &TokenKind, bytes: &[u8]) -> String {
    match kind {
        TokenKind::String(value) => quote_bytes(value),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// The body of a macro that has no stored text: under FTEQCC every macro has one.
static NO_TEXT: Text = Text {
    bytes: Vec::new(),
    runs: Vec::new(),
};

/// The size of the buffer `QCC_PR_CheckBuiltinCompConst` writes a built-in constant's text in,
/// `char retbuf[256]`, of which `QC_snprintfz` fills at most 255 bytes (FTEF-14.74).
const FTE_BUILTIN_TEXT: usize = 256;

/// The text `QCC_PR_CheckBuiltinCompConst` writes for the built-in constant `name`, which FTEQCC
/// then reads as a chunk of its own (FTEF-14.82, FTEF-14.74), at the line `line` (FTEF-14.27) in
/// the file named `file`; `None` when `name` is none. `__FILE__` is `"%s"` of the name, kept to
/// 255 bytes and ended at its first `:` (`erk = strchr(retbuf, ':'); if (erk) { erk[0] = '\"';
/// erk[1] = 0; }`), nothing in it escaped.
pub(crate) fn builtin_text(name: &[u8], line: i32, file: &[u8]) -> Option<Vec<u8>> {
    Some(match name {
        b"__NULL__" => b"0i".to_vec(),
        b"__FILE__" => {
            let mut text = Vec::with_capacity(file.len().saturating_add(2));
            text.push(b'"');
            text.extend_from_slice(file);
            text.push(b'"');
            text.truncate(FTE_BUILTIN_TEXT.saturating_sub(1));
            if let Some(colon) = text.iter().position(|&b| b == b':') {
                text.truncate(colon);
                text.push(b'"');
            }
            text
        }
        b"__LINE__" => line.to_string().into_bytes(),
        b"__LINESTR__" => format!("\"{line}\"").into_bytes(),
        _ => return None,
    })
}

/// Where the skip over a string that `QCC_PR_ExpandPreProcessorMacro` makes from the `"` at `at`
/// stops: `do { pr_file_p++; } while( (pr_file_p[-1] == '\\' || pr_file_p[0] != '\"') &&
/// *pr_file_p && *pr_file_p != '\n' );`, at the next `"` with no `\` right before it (a `\\`
/// before it included), at a line break, or at the end of the text (FTEF-14.22).
fn string_end(text: &[u8], mut at: usize) -> usize {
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
fn copied_string_end(text: &[u8], at: usize) -> usize {
    let end = string_end(text, at);
    if byte_at(text, end) == Some(b'"') {
        end.saturating_add(1)
    } else {
        end.min(text.len())
    }
}

/// A token as `QCC_COM_Parse2` reads it.
struct Word {
    /// `qcc_token`: the token's bytes, a string's with its escapes read and no quotes.
    token: Vec<u8>,
    /// Where the token starts.
    start: usize,
    /// Where reading goes on.
    next: usize,
    /// Whether `token` is the text's bytes from `start`: every token but a string.
    verbatim: bool,
}

/// `QCC_COM_Parse2`: after white space and `//` comments from `at`, a string (its escapes
/// `\"`, `\\` and `\n` read, reading going on one byte past its closing `"`), a number (digits
/// and `.`, or `0x` and hex digits and `.`), a word (a letter or `_`, then letters, digits and
/// `_`), or one byte; each token kept to its first 1023 bytes (FTEF-14.25). `None` at the end of
/// the text.
fn parse2(text: &[u8], mut at: usize) -> Option<Word> {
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

/// A `#define` or `#append` as `QCC_PR_PreProcessor_Define` reads it.
pub(crate) struct Definition {
    /// The macro's name.
    pub(crate) name: Range<usize>,
    /// The parameters of a function-like macro, as written.
    pub(crate) params: Option<Vec<Vec<u8>>>,
    /// Whether the last parameter is `...`.
    pub(crate) variadic: Variadic,
    /// The body as stored.
    pub(crate) value: Text,
    /// The first `#` that starts a continued line of the body, "preprocessor directive within
    /// preprocessor macro" (FTEF-14.46).
    evil: Option<usize>,
    /// The first `/*` of the body with no `*/`, "EOF inside quote in define" (FTEF-14.58).
    unclosed: Option<usize>,
}

/// Why a `#define` defines nothing.
pub(crate) enum DefineError {
    /// "No name defined for compiler constant".
    NoName,
    /// A name of 64 bytes or more, "Compiler constant name length is too long or short"
    /// (FTEF-14.42).
    NameTooLong,
    /// A name past the 1023 bytes `QCC_PR_SimpleGetToken` reads, "token exceeds 1023 chars"
    /// (FTEF-14.66).
    WordTooLong,
    /// A parameter list FTEQCC refuses (FTEF-14.23), and FTEQCC's error for it.
    BadParams(ParamError),
}

/// A parameter list `QCC_PR_PreProcessor_Define` takes (FTEF-14.23).
struct ParamList {
    /// The parameters' names, `...` not among them.
    params: Vec<Vec<u8>>,
    /// Whether the last is `...`.
    variadic: Variadic,
    /// The offset after the `)`.
    after: usize,
}

/// Why `QCC_PR_PreProcessor_Define` refuses a parameter list (FTEF-14.23), each with FTEQCC's
/// text (FTEF-14.58).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ParamError {
    /// "May not have more than 32 parameters to a macro".
    TooMany,
    /// "parameter name is too long (max 32)".
    NameTooLong,
    /// "varadic argument must be last".
    VariadicNotLast,
    /// "duplicate macro paramter name 'NAME'".
    Duplicate(Vec<u8>),
    /// "missing ) in macro parameter list".
    MissingParen,
}

impl ParamError {
    /// FTEQCC's text for the error.
    pub(crate) fn message(&self) -> String {
        match self {
            Self::TooMany => {
                format!("May not have more than {FTE_MAX_PARAMS} parameters to a macro")
            }
            Self::NameTooLong => format!("parameter name is too long (max {FTE_MAX_PARAM_LENGTH})"),
            Self::VariadicNotLast => "varadic argument must be last".to_owned(),
            Self::Duplicate(name) => format!(
                "duplicate macro paramter name '{}'",
                String::from_utf8_lossy(name)
            ),
            Self::MissingParen => "missing ) in macro parameter list".to_owned(),
        }
    }
}

/// GMQ-21.6: for each parameter of `params`, and last the variadic arguments, whether the body
/// `body` names it beside no `#` or `##`, where C replaces it by its argument expanded alone.
fn plain_params(body: &[u8], params: &[Vec<u8>]) -> Vec<bool> {
    let mut words: Vec<Word> = Vec::new();
    let mut at = 0_usize;
    while let Some(word) = parse2(body, at) {
        at = word.next;
        words.push(word);
    }
    let hash = |word: Option<&Word>| word.is_some_and(|w| w.verbatim && w.token == b"#");
    let mut plain = vec![false; params.len().saturating_add(1)];
    for (i, word) in words.iter().enumerate() {
        if !word.verbatim {
            continue;
        }
        let slot = if word.token == b"__VA_ARGS__" {
            Some(params.len())
        } else {
            params.iter().position(|p| *p == word.token)
        };
        let Some(slot) = slot else {
            continue;
        };
        let before = i.checked_sub(1).and_then(|b| words.get(b));
        let after = (
            words.get(i.saturating_add(1)),
            words.get(i.saturating_add(2)),
        );
        let pasted_after = hash(after.0) && hash(after.1);
        if !hash(before)
            && !pasted_after
            && let Some(flag) = plain.get_mut(slot)
        {
            *flag = true;
        }
    }
    plain
}

/// How a `#define`'s parameter list reads a `\` before a line break (GMQ-21.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Splices {
    /// FTEQCC's: as bytes of the name.
    Kept,
    /// The C preprocessor's: the lines joined first.
    Joined,
}

/// GMQ-21.5: a parameter's name as C reads it, each `\` before a line break taken out with the
/// line break, then its white space at either end.
fn spliced_name(param: &[u8]) -> Vec<u8> {
    // A `\` and the line break after it, `\n` or `\r\n`.
    const SPLICE: usize = 2;
    const CRLF_SPLICE: usize = 3;
    let mut out = Vec::with_capacity(param.len());
    let mut at = 0_usize;
    while let Some(&byte) = param.get(at) {
        let next = param.get(at.saturating_add(1)).copied();
        match (byte, next) {
            (b'\\', Some(b'\n')) => at = at.saturating_add(SPLICE),
            (b'\\', Some(b'\r')) if param.get(at.saturating_add(SPLICE)) == Some(&b'\n') => {
                at = at.saturating_add(CRLF_SPLICE);
            }
            _ => {
                out.push(byte);
                at = at.saturating_add(1);
            }
        }
    }
    out.trim_ascii().to_vec()
}

/// The parameter list of a `#define` whose `(` is at `open`, as `QCC_PR_PreProcessor_Define`
/// reads it (FTEF-14.23): each parameter runs from after the spaces and tabs that follow the
/// `(` or a `,` to the next `,` or `)`, its trailing spaces and tabs dropped; the first byte of
/// every parameter after the first is passed over before a delimiter is looked for. The
/// parameters, whether the last is `...`, and the offset after the `)`; `Err` with where reading
/// stopped for a list FTEQCC refuses.
fn read_params(
    text: &[u8],
    open: usize,
    splices: Splices,
) -> Result<ParamList, (ParamError, usize)> {
    let same_line = |b: u8| b == b' ' || b == b'\t';
    let skip = |mut at: usize| {
        while byte_at(text, at).is_some_and(same_line) {
            at = at.saturating_add(1);
        }
        at
    };
    let mut params: Vec<Vec<u8>> = Vec::new();
    let mut variadic = Variadic::No;
    let mut at = skip(open.saturating_add(1));
    let mut start = at;
    loop {
        let byte = byte_at(text, at);
        if let Some(delimiter @ (b',' | b')')) = byte {
            let mut param = text.get(start..at).unwrap_or_default().to_vec();
            while param.last().copied().is_some_and(same_line) {
                param.pop();
            }
            // GMQ-21.5: the name as written across the lines a `\` continues.
            if splices == Splices::Joined {
                param = spliced_name(&param);
            }
            if params.len() >= FTE_MAX_PARAMS {
                return Err((ParamError::TooMany, at));
            }
            if param.len() >= FTE_MAX_PARAM_LENGTH {
                return Err((ParamError::NameTooLong, at));
            }
            if param == b"..." {
                if delimiter != b')' {
                    return Err((ParamError::VariadicNotLast, at));
                }
                variadic = Variadic::Yes;
            } else if params.contains(&param) {
                return Err((ParamError::Duplicate(param), at));
            } else {
                params.push(param);
            }
            at = at.saturating_add(1);
            if delimiter == b')' {
                return Ok(ParamList {
                    params,
                    variadic,
                    after: at,
                });
            }
            at = skip(at);
            start = at;
        }
        // `if(!*pr_file_p++)`: "missing ) in macro parameter list".
        if byte_at(text, at).is_none() {
            return Err((ParamError::MissingParen, at));
        }
        at = at.saturating_add(1);
    }
}

/// `QCC_PR_PreProcessor_Define`: the `#define` whose name starts after `at` in `reading`, and
/// the offset where it stopped reading, from which `QCC_PR_SkipToEndOfLine` reads to the end
/// of its line. The name is a word `QCC_PR_SimpleGetToken` reads, of at most 63 bytes
/// (`QCC_PR_DefineName`, FTEF-14.42). The body runs from after the spaces and tabs that follow
/// the name or the `)` to a line break, to the end of the text, or to a `//` outside a quote
/// (the quote flag flipping at every `"`, an escaped one included); each `/* */` comment outside
/// a quote and each `\` before a line break is dropped, the line break with it, and the spaces
/// and tabs at its end are dropped (FTEF-14.24).
pub(crate) fn read_define(
    reading: &Reading<'_>,
    at: usize,
    splices: Splices,
) -> (Result<Definition, DefineError>, usize) {
    let text = reading.bytes();
    let (name, stop) = simple_get_token(text, at);
    let Some(name) = name else {
        return (Err(DefineError::NoName), stop);
    };
    if too_long(Some(&name)) {
        return (Err(DefineError::WordTooLong), stop);
    }
    if name.len() > FTE_MAX_MACRO_NAME {
        let end = name.end;
        return (Err(DefineError::NameTooLong), end);
    }
    let mut at = name.end;
    let mut params = None;
    let mut variadic = Variadic::No;
    if text.get(at) == Some(&b'(') {
        match read_params(text, at, splices) {
            Ok(list) => {
                params = Some(list.params);
                variadic = list.variadic;
                at = list.after;
            }
            Err((error, stop)) => return (Err(DefineError::BadParams(error)), stop),
        }
    }
    let (value, end, evil, unclosed) = read_body(reading, at, splices);
    let definition = Definition {
        name,
        params,
        variadic,
        value,
        evil,
        unclosed,
    };
    (Ok(definition), end)
}

/// The body of a `#define` from `at`, as `QCC_PR_PreProcessor_Define` stores it, where it
/// stopped reading, and the first `#` that starts a continued line (FTEF-14.24, FTEF-14.46).
/// After a `\` and a line break, a line that starts with `#` (after spaces and tabs) keeps the
/// line break, and so does the next continued line: "#define hacks however, require that it
/// becomes foo\nbar\nmoo". Under [`Splices::Joined`] the byte after a continued line ends the
/// body as any other does, so an empty line after a `\` ends it (GMQ-21.9).
fn read_body(
    reading: &Reading<'_>,
    mut at: usize,
    splices: Splices,
) -> (Text, usize, Option<usize>, Option<usize>) {
    let text = reading.bytes();
    while matches!(text.get(at), Some(b' ' | b'\t')) {
        at = at.saturating_add(1);
    }
    let mut value = Text::default();
    let mut quote = false;
    let mut directive_lines = false;
    let mut evil = None;
    let mut unclosed = None;
    loop {
        let next = text.get(at.saturating_add(1)).copied();
        match byte_at(text, at) {
            Some(b'\\') if matches!(next, Some(b'\n' | b'\r')) => {
                at = at.saturating_add(1);
                if text.get(at..at.saturating_add(2)) == Some(b"\r\n") {
                    at = at.saturating_add(1);
                }
                let line_break = at;
                at = at.saturating_add(1);
                let mut first = at;
                while matches!(text.get(first), Some(b' ' | b'\t')) {
                    first = first.saturating_add(1);
                }
                let kept = if text.get(first) == Some(&b'#') {
                    directive_lines = true;
                    evil.get_or_insert(first);
                    true
                } else {
                    std::mem::take(&mut directive_lines)
                };
                // FTEQCC's `#define` hack; C has joined the lines (GMQ-21.9).
                if kept && splices == Splices::Kept {
                    value.push(b"\n", reading.origin(line_break));
                }
                // GMQ-21.9: C joins the lines first, so the next line's own line break ends
                // the directive.
                if splices == Splices::Joined {
                    continue;
                }
            }
            None | Some(b'\r' | b'\n') => break,
            Some(_) => {}
        }
        // The byte after a continued line is read without looking for the body's end first.
        let Some(byte) = byte_at(text, at) else {
            break;
        };
        let rest = text.get(at..).unwrap_or_default();
        if !quote && rest.starts_with(b"//") {
            break;
        }
        if !quote && rest.starts_with(b"/*") {
            let body = at.saturating_add(2);
            let close = text
                .get(body..)
                .and_then(|rest| rest.windows(2).position(|pair| pair == b"*/"));
            at = match close {
                Some(len) => body.saturating_add(len).saturating_add(2),
                // "EOF inside quote in define %s" (FTEF-14.58).
                None => {
                    unclosed.get_or_insert(at);
                    text.len()
                }
            };
            continue;
        }
        if byte == b'"' {
            quote = !quote;
        }
        value.push(&[byte], reading.origin(at));
        at = at.saturating_add(1);
    }
    value.trim_end();
    (value, at, evil, unclosed)
}

/// A use's arguments as `QCC_PR_ExpandPreProcessorMacro` finds them in the text after its `(`
/// (FTEF-14.22).
struct Scanned {
    /// Each argument's bytes, `paramoffset[p]`: from after the white space and comments that
    /// follow its `(` or `,` to its `,` or `)`, in pieces around the directives run inside it
    /// (GMQ-21.4).
    args: Vec<Vec<Range<usize>>>,
    /// `extraparam`: the commas of a variadic macro's arguments after its named ones.
    extra: usize,
    /// Whether a comma came after more arguments than FTEQCC takes, "Too many parameters in
    /// macro call" (FTEF-14.9).
    too_many: bool,
    /// The offset of the `)`.
    close: usize,
}

/// A function-like macro's use, read from the text its name stands in.
struct Call {
    /// Each argument's text; the one after the named ones is the variadic argument.
    args: Vec<Text>,
    /// `extraparam` ([`Scanned::extra`]).
    extra: usize,
    /// [`Scanned::too_many`].
    too_many: bool,
    /// The offset after the `)` in the text the name stands in.
    after: usize,
}

/// Where a use's name is read and where reading goes on after it, with the lines FTEQCC gives
/// a built-in constant there (FTEF-14.27).
struct Use {
    call: Option<Call>,
    /// The use, from its name to its `)`.
    span: FileSpan,
    /// The line a built-in constant an argument copies has: the chunk the use stands in's own,
    /// or for a use in a file the line its `)` is on.
    argument_line: i32,
    /// The line of the expansion's chunk: where reading was when the use ended.
    chunk_line: i32,
    /// Where reading goes on if the use is refused.
    refused: Refused,
}

/// Why a use of a function-like macro is not expanded.
enum CallError {
    /// No `(` follows the name after spaces and tabs (FTEF-14.29).
    NoCall,
    /// The text ends before the `)`, "EOF on macro call" (FTEF-14.29); `refused` is where
    /// reading goes on.
    Unterminated { refused: Refused },
    /// The text ends in a `/* */` comment in the arguments, whose "EOF inside comment" is the
    /// compile's error (FTEF-14.67): the use is read again as written, and the lexer reports the
    /// comment there.
    Unclosed { refused: Refused },
}

/// Why [`Preprocessor::fte_scan_arguments`] found no `)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScanEnd {
    /// The text ended, or a directive ended it: "EOF on macro call".
    Eof,
    /// The text ends in a `/* */` comment after the `(` or a `,` (FTEF-14.67).
    Unclosed,
}

/// Where reading goes on after a use of a function-like macro that is refused, an error where
/// FTEQCC's compile stops (FTEF-14.45).
#[derive(Clone, Copy)]
enum Refused {
    /// After the name: the use is read again as it is written.
    AsWritten,
    /// At this offset, the end of the text its arguments were scanned in, as directives ran
    /// there, and none may run twice.
    After(usize),
}

/// How a variadic macro's body reads `#__VA_ARGS__` and `__VA_OPT__`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Variadics {
    /// FTEQCC's: `#__VA_ARGS__` is `#` and the token, `__VA_ARGS__` naming no parameter
    /// (FTEF-14.78), and `__VA_OPT__` is a plain name.
    Fteqcc,
    /// The C preprocessor's, which Xonotic's GMQCC build runs first: `#__VA_ARGS__` is the
    /// variadic arguments' text as one string (GMQ-21.1), and `__VA_OPT__(x)` is `x` when they
    /// are given and nothing when not (GMQ-21.2).
    Cpp,
}

/// The text of an expansion as `QCC_PR_ExpandPreProcessorMacro` writes it.
struct Writer<'a> {
    body: &'a Text,
    params: &'a [Vec<u8>],
    variadic: Variadic,
    call: &'a Call,
    /// The value of a built-in constant by its name, `QCC_PR_CheckBuiltinCompConst`.
    builtin: &'a dyn Fn(&[u8]) -> Option<Vec<u8>>,
    /// The most bytes the expansion may write (FTEF-14.28).
    limit: usize,
    /// The use, where text that stands nowhere else stands.
    at: FileSpan,
    /// Each word after a `#` that names no parameter, and where it is (FTEF-14.78).
    strays: std::cell::RefCell<Vec<(Vec<u8>, FileSpan)>>,
    /// What `#__VA_ARGS__` writes.
    variadics: Variadics,
    /// GMQ-21.6: each argument macro-expanded alone, as C replaces a parameter by, where the
    /// C preprocessor runs; empty under FTEQCC, which writes an argument as it is.
    expanded: &'a [Text],
    /// GMQ-21.10: each `__VA_ARGS__##[N]` GMQCC refuses, and where it is.
    subscripts: std::cell::RefCell<Vec<(SubscriptError, FileSpan)>>,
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

impl Writer<'_> {
    /// GMQ-21.6: the argument `index` as it expands alone, when the C preprocessor's rule
    /// holds.
    fn expanded(&self, index: usize) -> Option<&Text> {
        self.expanded.get(index)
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
    fn place(&self, text: &Text, range: Range<usize>) -> FileSpan {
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
    fn write(&self) -> Option<Text> {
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
                    let hash = at;
                    let Some(word) = parse2(bytes, at.saturating_add(1)) else {
                        break;
                    };
                    at = word.next;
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
                            self.copy_token(&word, &mut out);
                        }
                    }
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
            let pasted = noargexpand || bytes.get(after..after.saturating_add(2)) == Some(b"##");
            let index = self.params.iter().position(|p| p.as_slice() == word.token);
            if let Some(arg) = self.argument_of(&word.token) {
                match index.and_then(|i| self.expanded(i)).filter(|_| !pasted) {
                    Some(expanded) => out.push_from(expanded, 0..expanded.bytes.len()),
                    None if pasted => out.push_from(arg, 0..arg.bytes.len()),
                    None => self.argument(arg, &mut out),
                }
            } else if self.is_subscript(&word, at) {
                at = self.write_subscript(&word, at, &mut out);
            } else if self.variadic == Variadic::Yes && word.token == b"__VA_ARGS__" {
                // GMQ-21.8 reads the arguments as written; their expansion is written.
                let rest = self.rest().map(|raw| {
                    let given = self.given_len(raw);
                    let arg = self
                        .expanded(self.params.len())
                        .filter(|_| !pasted)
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
                } else if noargexpand && out.bytes.last() == Some(&b',') {
                    out.truncate(out.bytes.len().saturating_sub(1));
                }
            } else if self.variadics == Variadics::Cpp
                && self.variadic == Variadic::Yes
                && word.token == b"__VA_OPT__"
                && let Some(open) = (at..bytes.len())
                    .find(|&i| !byte_at(bytes, i).is_some_and(is_fteqcc_whitespace))
                    .filter(|&i| byte_at(bytes, i) == Some(b'('))
                && let Some(close) = matching_paren(bytes, open)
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
                // `QC_snprintfz(tmp, sizeof(tmp), "%i", param-1+extraparam);`; GMQ-21.8: under
                // GMQCC a last argument left empty after its comma is none.
                let count = self
                    .call
                    .args
                    .len()
                    .saturating_sub(1)
                    .saturating_add(self.call.extra)
                    .saturating_sub(usize::from(self.rest().is_some_and(|arg| {
                        let given = self.given_len(arg);
                        given == 0 || given < arg.bytes.len()
                    })));
                let span = self.place(self.body, word.start..word.next);
                out.push(count.to_string().as_bytes(), Origin::Made(span));
            } else {
                self.copy_token(&word, &mut out);
            }
        }
        Some(out)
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

/// GMQ-21.7: the end of the comment at `at` in `bytes`: a line comment's line break, which a
/// directive after it may follow, or the byte after a block comment's `*/`; `None` for a block
/// comment that is not closed.
fn comment_end(bytes: &[u8], at: usize) -> Option<usize> {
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
fn no_tokens(bytes: &[u8]) -> bool {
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

/// What follows a use's end in the text it stands in, for a rescan (GMQ-21.3).
enum Group {
    /// Nothing but white space: the text ends.
    Ended,
    /// A parenthesised group, which ends before this offset.
    At(usize),
}

impl Group {
    /// What follows `from` in `bytes`: `None` for something other than a group.
    fn after(bytes: &[u8], from: usize) -> Option<Self> {
        let Some(open) =
            (from..bytes.len()).find(|&at| !bytes.get(at).is_some_and(u8::is_ascii_whitespace))
        else {
            return Some(Self::Ended);
        };
        if bytes.get(open) != Some(&b'(') {
            return None;
        }
        matching_paren(bytes, open).map(|close| Self::At(close.saturating_add(1)))
    }
}

/// The offset of the `)` that closes the `(` at `open` in `bytes`, past the strings and
/// comments between.
fn matching_paren(bytes: &[u8], open: usize) -> Option<usize> {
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

impl<L: Loader> Preprocessor<L> {
    /// `#define` and `#append` under FTEQCC (FTEF-14.23, FTEF-14.24, FTEF-14.39, FTEF-14.42), as
    /// `QCC_PR_PreProcessor_Define` reads them in `bytes` from after `word_end`, the end of the
    /// word the directive's `#` at `hash` starts: the macro is stored with its body's text, and
    /// the offset where reading stopped is returned, from which the directive's line is read to
    /// its end, as `Err` when FTEQCC refuses the definition and stops; the text is never lexed
    /// as code. An `#append` whose parameters differ from the macro's defines it again with the
    /// warning W0102. A body with a continued line that starts with `#` is reported as
    /// `#pragma warning` sets F303 (FTEF-14.46).
    pub(crate) fn fte_define(
        &mut self,
        run: &mut Run,
        bytes: &Bytes,
        (hash, word_end): (usize, usize),
        definer: Definer,
    ) -> Result<usize, usize> {
        let reading = bytes.reading();
        let text = reading.bytes();
        let splices = if self.dialect == Dialect::Gmqcc {
            Splices::Joined
        } else {
            Splices::Kept
        };
        let (read, end) = read_define(&reading, word_end, splices);
        let whole = reading.place(hash..end);
        let definition = match read {
            Ok(definition) => definition,
            Err(DefineError::NoName) => {
                run.report(Code::E0114, "No name defined for compiler constant", whole);
                return Err(end);
            }
            Err(DefineError::NameTooLong) => {
                let message = "Compiler constant name length is too long or short";
                run.report(Code::E0121, message, whole);
                return Err(end);
            }
            Err(DefineError::WordTooLong) => {
                run.report(Code::E0121, WORD_TOO_LONG, whole);
                return Err(end);
            }
            Err(DefineError::BadParams(error)) => {
                run.report(Code::E0115, error.message(), whole);
                return Err(end);
            }
        };
        let name_bytes = text.get(definition.name.clone()).unwrap_or_default();
        let name = String::from_utf8_lossy(name_bytes).into_owned();
        let at_name = reading.place(definition.name.clone());
        if let Some(evil) = definition.evil {
            // `QCC_PR_ParseWarning(WARN_EVILPREPROCESSOR, "preprocessor directive within
            // preprocessor macro %s", cnst->name);`, an error unless a pragma says otherwise.
            let message = format!("preprocessor directive within preprocessor macro {name}");
            let at = reading.place(evil..evil.saturating_add(1));
            // F303 is an error unless a `#pragma warning` made it otherwise (FTEF-14.63).
            run.report(Code::W0109, message, at);
        }
        if let Some(open) = definition.unclosed {
            let message = format!("EOF inside quote in define {name}");
            run.report(
                Code::W0115,
                message,
                reading.place(open..open.saturating_add(2)),
            );
        }
        let params = definition.params;
        let variadic = definition.variadic;
        let mut value = definition.value;
        // PRJ-5.19: a fixed name's definition changes nothing, and is no redefinition.
        if self.macros.is_fixed(&name) {
            return Ok(end);
        }
        let old = self.macros.get(&name).cloned();
        // FTEF-14.58: `#append` keeps the old body only when the counts and the names of the
        // parameters are the same, else it warns and defines the macro anew.
        let mismatch = match old.as_deref() {
            Some(old) if definer == Definer::Append => {
                let count = |params: &Option<Vec<Vec<u8>>>| params.as_ref().map(Vec::len);
                if count(&old.params) != count(&params) || old.variadic != variadic {
                    Some("different number of macro arguments in macro append")
                } else if old.params != params {
                    Some("arguments differ in macro append")
                } else {
                    None
                }
            }
            // "append with no previous define is treated as just a regular define".
            Some(_) | None => None,
        };
        if let Some(message) = mismatch {
            run.report(Code::W0115, message, at_name);
        }
        let append = definer == Definer::Append && old.is_some() && mismatch.is_none();
        match old.as_deref().and_then(Macro::text) {
            Some(old_value) if append => {
                let mut joined = Text::clone(old_value);
                joined.push(b" ", Origin::Made(at_name));
                joined.push_from(&value, 0..value.bytes.len());
                joined.trim_end();
                value = joined;
            }
            // "we always warn if it was already defined": F315 for another body, F316, ignored
            // unless a pragma says otherwise, for the same one; the parameters are not compared.
            Some(old_value) if old_value.bytes() != value.bytes() => {
                let message = format!(
                    "Alternate precompiler definition of {name} ({} -> {})",
                    String::from_utf8_lossy(old_value.bytes()),
                    String::from_utf8_lossy(value.bytes())
                );
                // FTEF-14.58: after an append's mismatch, the second F315 at the name.
                if mismatch.is_some() {
                    run.report_also(Code::W0115, message, at_name);
                } else {
                    run.report(Code::W0115, message, at_name);
                }
            }
            Some(_) => {
                let message = format!("Identical precompiler definition of {name}");
                run.report(Code::W0116, message, at_name);
            }
            None => {}
        }
        let mac = Macro {
            params,
            variadic,
            body: Body::Text(Rc::new(value)),
            file: at_name.file,
            name_span: at_name.span,
            evil: definition.evil.is_some(),
            spelled: None,
        };
        self.macros.insert(name, Rc::new(mac));
        self.macros_changed();
        Ok(end)
    }

    /// Expands `item` under FTEQCC if it is the name of a macro `QCC_PR_CheckCompConst`
    /// expands there, or of a built-in constant (FTEF-14.82); returns the item when it is not
    /// replaced. The name's word must end with it (FTEF-14.13), the macro must not be stopped
    /// by FTEQCC's recursion rule (FTEF-14.17), and a function-like macro needs a `(` after
    /// spaces and tabs in the text it stands in, whose arguments are found there
    /// ([`scan_arguments`]); the expansion's text is written ([`Writer::write`]) and read as a
    /// chunk of its own, and reading the text the use stood in goes on after its `)`
    /// (FTEF-14.22).
    pub(crate) fn fte_try_expand(&mut self, run: &mut Run, item: Item) -> Option<Item> {
        let TokenKind::Name(name) = &item.tok.kind else {
            return Some(item);
        };
        if !self.word_ends_after(run, &item) {
            return Some(item);
        }
        let Some(mac) = self.macros.get(name).cloned() else {
            let replaced = self.fte_builtin(run, &item, name);
            return (!replaced).then_some(item);
        };
        if self.fte_recursion_stops(run, &item, (name, &mac)) {
            return Some(item);
        }
        let name = name.clone();
        let stored = mac.text();
        let body: &Text = stored.map_or(&NO_TEXT, |text| text);
        let use_ = match self.read_use(run, &item, &mac) {
            Ok(use_) => use_,
            Err(CallError::NoCall) => return Some(item),
            Err(CallError::Unterminated { refused }) => {
                let message = format!("unterminated argument list for macro {name}");
                run.report(Code::E0117, message, item.tok.span);
                return self.refuse(run, item, refused);
            }
            Err(CallError::Unclosed { refused }) => return self.refuse(run, item, refused),
        };
        let named = mac.params.as_ref().map_or(0, Vec::len);
        if let Some(call) = &use_.call
            && (call.too_many || call.args.len() < named)
        {
            let found = call.args.len();
            let message = format!("macro {name} expects {named} arguments, found {found}");
            run.report(Code::E0116, message, use_.span);
            return self.refuse(run, item, use_.refused);
        }
        if run.expanded.over_bound() {
            run.expanded.report(use_.span, &mut run.out.diagnostics);
            return self.refuse(run, item, use_.refused);
        }
        let limit = FTE_MAX_EXPANDED_TOKENS.saturating_sub(run.expanded.tokens);
        let written = match (&use_.call, &mac.params) {
            (Some(call), Some(params)) => {
                let file = Self::fte_file_name(run).to_vec();
                let line = use_.argument_line;
                // GMQ-21.6: under GMQCC each argument a parameter that stands beside no `#` or
                // `##` takes is expanded alone first; another is written as it is.
                let expanded: Vec<Text> = if self.dialect == Dialect::Gmqcc {
                    let parent = (mac.as_ref(), item.tok.expansion);
                    let plain = plain_params(body.bytes(), params);
                    call.args
                        .iter()
                        .enumerate()
                        .map(|(i, arg)| {
                            let expands = plain.get(i).copied().unwrap_or(false)
                                && self.names_a_macro(arg.bytes());
                            if expands {
                                self.pre_expand(run, arg, (&name, use_.span), parent)
                            } else {
                                arg.clone()
                            }
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                // Taken once GMQCC's arguments are expanded, which needs the preprocessor whole.
                let builtin = |word: &[u8]| self.builtin_text(word, line, &file);
                // What the expansions inside the arguments wrote counts against the bound too.
                let limit = FTE_MAX_EXPANDED_TOKENS.saturating_sub(run.expanded.tokens);
                let writer = Writer {
                    body,
                    params,
                    variadic: mac.variadic,
                    call,
                    builtin: &builtin,
                    limit,
                    at: use_.span,
                    strays: std::cell::RefCell::default(),
                    variadics: if self.dialect == Dialect::Gmqcc {
                        Variadics::Cpp
                    } else {
                        Variadics::Fteqcc
                    },
                    expanded: &expanded,
                    subscripts: std::cell::RefCell::default(),
                };
                let written = writer.write().map(Rc::new);
                for (error, at) in writer.subscripts.take() {
                    run.report(Code::E0116, error.message(), at);
                }
                // FTEF-14.78: `if (!c->evil) QCC_PR_ParseWarning(0, "'#%s' is not a macro
                // parameter in %s", qcc_token, c->name);`
                if !mac.evil {
                    for (token, at) in writer.strays.take() {
                        let token = String::from_utf8_lossy(&token);
                        let message = format!("'#{token}' is not a macro parameter in {name}");
                        run.report(Code::W0117, message, at);
                    }
                }
                written
            }
            // An object-like macro's chunk is its stored text, shared, not copied.
            _ => (body.bytes.len() <= limit).then(|| stored.map_or_else(Rc::default, Rc::clone)),
        };
        let Some(text) = written else {
            run.expanded.tokens = FTE_MAX_EXPANDED_TOKENS;
            run.expanded.report(use_.span, &mut run.out.diagnostics);
            return self.refuse(run, item, use_.refused);
        };
        run.expanded.expansions = run.expanded.expansions.saturating_add(1);
        let mut resume = use_.call.as_ref().map(|call| call.after);
        let text = if self.dialect == Dialect::Gmqcc {
            self.cpp_rescan(run, &item, text, &mut resume)
        } else {
            text
        };
        if let Some(after) = resume {
            if mac.params.is_some() && self.fte.flags.is_on(FteFlag::Debugmacros) {
                self.print_expansion(run, &item, (&name, use_.chunk_line), after);
            }
            self.resume_after(run, &item, after);
        }
        let id = ExpansionId::new(self.expansions.len());
        self.expansions.push(Expansion {
            name: name.clone(),
            use_span: use_.span,
            definition: FileSpan {
                file: mac.file,
                span: mac.name_span,
            },
            parent: item.tok.expansion,
        });
        // `if (*c->value) QCC_PR_IncludeChunkEx(...)`: an empty expansion includes nothing.
        if text.bytes.is_empty() {
            return None;
        }
        let stream = TokenStream::lex(text.bytes(), self.lexing());
        let breaks = (0..text.bytes.len())
            .filter(|&at| text.bytes.get(at) == Some(&b'\n'))
            .collect();
        run.expanded.tokens = run.expanded.tokens.saturating_add(stream.tokens.len());
        run.open_chunk(ChunkReader {
            text,
            line: use_.chunk_line,
            file_name: None,
            line_base: None,
            id,
            at: use_.span,
            name,
            stream,
            consumed: Vec::new(),
            breaks,
            detached: false,
        });
        None
    }

    /// Whether `bytes` hold a word that names a macro or a built-in constant, which an expansion
    /// of them would replace (GMQ-21.6).
    fn names_a_macro(&self, bytes: &[u8]) -> bool {
        let mut at = 0_usize;
        while let Some(word) = parse2(bytes, at) {
            if word.verbatim
                && (word.token.starts_with(b"__")
                    || self
                        .macros
                        .contains_key(&String::from_utf8_lossy(&word.token)))
            {
                return true;
            }
            at = word.next;
        }
        false
    }

    /// GMQ-21.6: the argument `arg` of the use `use_span` of the macro `name` as C replaces a
    /// parameter by: "each argument's preprocessing tokens are completely macro replaced as if
    /// they formed the rest of the preprocessing file" (C11 6.10.3.1). It is read as a chunk of
    /// its own with nothing after it, the text it stands in set aside, and each macro in it
    /// expanded; the tokens left are its text, a space between two that do not touch.
    fn pre_expand(
        &mut self,
        run: &mut Run,
        arg: &Text,
        (name, use_span): (&str, FileSpan),
        (mac, parent): (&Macro, Option<ExpansionId>),
    ) -> Text {
        if arg.bytes.trim_ascii().is_empty() {
            return arg.clone();
        }
        let outer = run.set_aside_chunks();
        let cursors = std::mem::take(&mut run.cursors);
        let pending = std::mem::take(&mut run.pending);
        let id = ExpansionId::new(self.expansions.len());
        self.expansions.push(Expansion {
            name: name.to_owned(),
            use_span,
            definition: FileSpan {
                file: mac.file,
                span: mac.name_span,
            },
            parent,
        });
        let stream = TokenStream::lex(arg.bytes(), self.lexing());
        let breaks = (0..arg.bytes.len())
            .filter(|&at| arg.bytes.get(at) == Some(&b'\n'))
            .collect();
        run.open_chunk(ChunkReader {
            text: Rc::new(arg.clone()),
            line: 0,
            file_name: None,
            line_base: None,
            id,
            at: use_span,
            name: String::new(),
            stream,
            consumed: Vec::new(),
            breaks,
            detached: false,
        });
        let mut tokens: Vec<PpToken> = Vec::new();
        while let Some(item) = self.next_item(run) {
            if let Some(item) = self.fte_try_expand(run, item) {
                tokens.push(item.tok);
            }
        }
        run.restore_chunks(outer);
        run.cursors = cursors;
        run.pending = pending;
        let mut out = Text::default();
        let mut last: Option<&PpToken> = None;
        for tok in &tokens {
            if last.is_some_and(|last| !tok.touches(last)) {
                out.push(b" ", Origin::Made(tok.span));
            }
            match &tok.spelling {
                Some(spelling) => out.push(spelling.as_bytes(), Origin::Made(tok.span)),
                None => {
                    let bytes = self
                        .sources
                        .file(tok.span.file)
                        .and_then(|file| file.text.get(tok.span.span.range()))
                        .unwrap_or_default();
                    let origin = Origin::Copied {
                        file: tok.span.file,
                        at: tok.span.span.start,
                    };
                    out.push(bytes, origin);
                }
            }
            last = Some(tok);
        }
        out
    }

    /// The built-in constant the name `item` is, when no macro has its name (FTEF-14.82): the text
    /// `QCC_PR_CheckBuiltinCompConst` writes for it ([`builtin_text`]), read as a chunk of its
    /// own (`QCC_PR_IncludeChunkEx(tok, true, NULL, NULL);`) before the text after the name, so
    /// its tokens touch nothing beside them (FTEF-14.17), and its lexical errors reported at the
    /// name (FTEF-14.74). Whether `name`, the name of `item`, is one, and was replaced.
    fn fte_builtin(&self, run: &mut Run, item: &Item, name: &str) -> bool {
        // `if (constname[0] != '_' || constname[1] != '_') return NULL;`: most names are none,
        // and are known before their line is looked for.
        if !name.starts_with("__") {
            return false;
        }
        let line = match item.place {
            Place::Chunk(_) => run.chunks().last().map_or(0, |chunk| chunk.line),
            Place::File | Place::Builtin => {
                self.fte_line(run, item.tok.span.file, item.tok.span.span.start)
            }
        };
        let Some(text) = self.builtin_text(name.as_bytes(), line, Self::fte_file_name(run)) else {
            return false;
        };
        if let Some(chunk) = run
            .chunk_mut()
            .filter(|_| matches!(item.place, Place::Chunk(_)))
        {
            chunk.detach();
        }
        let lexed = self.lexing().lex(&text);
        for d in lexed.diagnostics {
            run.report(d.code, d.message, item.tok.span);
        }
        let mut items = Vec::with_capacity(lexed.tokens.len());
        let mut end = None;
        for token in lexed.tokens {
            let bytes = text.get(token.span.range()).unwrap_or_default();
            let follows = (item.tok.expansion.is_some() && end == Some(token.span.start))
                .then_some(item.tok.span);
            end = Some(token.span.end);
            items.push(Item {
                tok: PpToken {
                    spelling: Some(made_spelling(&token.kind, bytes)),
                    kind: token.kind,
                    span: item.tok.span,
                    expansion: item.tok.expansion,
                    follows,
                },
                hide: item.hide.clone(),
                place: Place::Builtin,
            });
        }
        run.pending.extend(items.into_iter().rev());
        true
    }

    /// GMQ-21.3: under GMQCC, an expansion `text` that ends with the name of a function-like
    /// macro takes the parenthesised group that follows the use in the text it stands in, as the
    /// C preprocessor Xonotic runs first rescans the expansion with the text after it:
    /// `ORDERED(F)(a, b)` of `#define ORDERED(F) F##_UNORDERED` calls `F_UNORDERED(a, b)`.
    /// `resume` is moved past the group taken.
    fn cpp_rescan(
        &self,
        run: &mut Run,
        item: &Item,
        text: Rc<Text>,
        resume: &mut Option<usize>,
    ) -> Rc<Text> {
        let written = text.bytes.trim_ascii_end();
        let start = written
            .iter()
            .rposition(|&b| !is_name_char(b))
            .map_or(0, |at| at.saturating_add(1));
        let last = written.get(start..).unwrap_or_default();
        let function_like = last.first().is_some_and(|&b| is_name_start(b))
            && self
                .macros
                .get(&String::from_utf8_lossy(last))
                .is_some_and(|mac| mac.params.is_some());
        if !function_like {
            return text;
        }
        let Some((bytes, name_end)) = self.use_text(run, item) else {
            return text;
        };
        let from = resume.unwrap_or(name_end);
        let outer = bytes.bytes();
        let Some(group) = Group::after(outer, from) else {
            return text;
        };
        let taken = match group {
            Group::At(after) => {
                *resume = Some(after);
                bytes.reading().copy(from..after)
            }
            // The text ends after the use: the group is looked for in the text around it.
            Group::Ended if matches!(item.place, Place::Chunk(_)) => match self.group_below(run) {
                Some(taken) => taken,
                None => return text,
            },
            Group::Ended => return text,
        };
        let mut joined = (*text).clone();
        joined.push_from(&taken, 0..taken.bytes.len());
        Rc::new(joined)
    }

    /// GMQ-21.3: the parenthesised group that follows the end of the chunk being read, in the
    /// first text below it that goes on, a chunk's or the file's, read on past it; `None` when
    /// what follows is no group.
    fn group_below(&self, run: &mut Run) -> Option<Text> {
        let lexing = self.lexing();
        let below = run.chunks().len().saturating_sub(1);
        for k in (0..below).rev() {
            let chunk = run.chunks().get(k)?;
            let text = chunk.text.bytes();
            let from = chunk
                .stream
                .tokens
                .get(chunk.stream.pos)
                .map_or(text.len(), |t| t.span.start);
            match Group::after(text, from)? {
                Group::Ended => {}
                Group::At(after) => {
                    let taken = chunk.bytes().reading().copy(from..after);
                    let chunk = run.chunk_at_mut(k)?;
                    chunk.stream.resume_at(&chunk.text.bytes, after, lexing);
                    chunk.consumed.push(Span::new(from, after));
                    return Some(taken);
                }
            }
        }
        let cursor = run.cursors.last()?;
        let file = self.sources.file(cursor.file)?;
        let from = cursor
            .stream
            .tokens
            .get(cursor.stream.pos)
            .map_or(file.text.len(), |t| t.span.start);
        let Group::At(after) = Group::after(&file.text, from)? else {
            return None;
        };
        let taken = Bytes::File(cursor.file, Rc::clone(&file.text))
            .reading()
            .copy(from..after);
        let cursor = run.cursors.last_mut()?;
        cursor.stream.resume_at(&file.text, after, lexing);
        cursor.skipped.push(Span::new(from, after));
        Some(taken)
    }

    /// The text the name `item` stands in and the offset after the name: the innermost chunk
    /// for a name read from a chunk, which is the chunk being read, and otherwise the file the
    /// name is in.
    fn use_text(&self, run: &Run, item: &Item) -> Option<(Bytes, usize)> {
        match item.place {
            Place::Chunk(end) => Some((run.chunks().last()?.bytes(), end)),
            Place::File => {
                let file = item.tok.span.file;
                let text = Rc::clone(&self.sources.file(file)?.text);
                Some((Bytes::File(file, text), item.tok.span.span.end))
            }
            Place::Builtin => None,
        }
    }

    /// The use of the macro `mac` whose name is `item`: for a function-like macro its `(`,
    /// found after spaces and tabs (`while(*pr_file_p == ' ' || *pr_file_p == '\t')`), and its
    /// arguments ([`Self::fte_scan_arguments`]), with the lines FTEQCC gives a built-in constant
    /// (FTEF-14.27).
    fn read_use(&mut self, run: &mut Run, item: &Item, mac: &Macro) -> Result<Use, CallError> {
        let (bytes, name_end) = self.use_text(run, item).ok_or(CallError::NoCall)?;
        let text = bytes.bytes();
        let mut call = None;
        let mut end = name_end;
        let mut refused = Refused::AsWritten;
        if let Some(params) = &mac.params {
            let mut open = name_end;
            while matches!(text.get(open), Some(b' ' | b'\t')) {
                open = open.saturating_add(1);
            }
            if text.get(open) != Some(&b'(') {
                return Err(CallError::NoCall);
            }
            let before = run.directives_run;
            let scanned = self.fte_scan_arguments(run, &bytes, open, (params.len(), mac.variadic));
            let ran = run.directives_run != before;
            let scanned = match scanned {
                Ok(scanned) => scanned,
                Err(end) => {
                    let refused = if ran {
                        Refused::After(text.len())
                    } else {
                        Refused::AsWritten
                    };
                    return Err(match end {
                        ScanEnd::Eof => CallError::Unterminated { refused },
                        ScanEnd::Unclosed => CallError::Unclosed { refused },
                    });
                }
            };
            end = scanned.close.saturating_add(1);
            if ran {
                refused = Refused::After(end);
            }
            let reading = bytes.reading();
            call = Some(Call {
                args: scanned
                    .args
                    .iter()
                    .map(|pieces| {
                        let mut arg = Text::default();
                        for piece in pieces {
                            let copied = reading.copy(piece.clone());
                            arg.push_from(&copied, 0..copied.bytes.len());
                        }
                        arg
                    })
                    .collect(),
                extra: scanned.extra,
                too_many: scanned.too_many,
                after: end,
            });
        }
        let reading = bytes.reading();
        let mut span = item.tok.span;
        if let Some(close) = end
            .checked_sub(1)
            .map(|at| reading.place(at..at.saturating_add(1)))
            && close.file == span.file
            && close.span.end >= span.span.start
        {
            span.span.end = close.span.end;
        }
        let (argument_line, chunk_line) = match &bytes {
            Bytes::File(file, _) => {
                let close = end.saturating_sub(1).max(item.tok.span.span.start);
                let line = self.fte_line(run, *file, close);
                (line, line)
            }
            Bytes::Chunk(..) => run
                .chunks()
                .last()
                .map_or((0, 1), |chunk| (chunk.line, chunk.line_at(end))),
        };
        Ok(Use {
            call,
            span,
            argument_line,
            chunk_line,
            refused,
        })
    }

    /// The arguments of a use of a macro with `named` named parameters, `variadic` or not, whose
    /// `(` is at `open` in `bytes` (FTEF-14.22): a `"` string is passed over as [`string_end`]
    /// passes over it, `(` and `)` nest, and a `,` or `)` outside them ends an argument, every
    /// other byte (a character constant's, a comment's) being part of it. The white space after
    /// the `(` and each `,` is read as `QCC_PR_LexWhitespace(false)` reads it, which runs the
    /// directives at the starts of its lines (FTEF-14.45); under GMQCC a directive at a line's
    /// start inside an argument is run too (GMQ-21.4). [`ScanEnd::Eof`] when the text ends
    /// first, "EOF on macro call", or a directive ends it; [`ScanEnd::Unclosed`] when it ends in a
    /// comment there (FTEF-14.67).
    fn fte_scan_arguments(
        &mut self,
        run: &mut Run,
        bytes: &Bytes,
        open: usize,
        (named, variadic): (usize, Variadic),
    ) -> Result<Scanned, ScanEnd> {
        let text = bytes.bytes();
        let white = |stop: WhiteStop| match stop {
            WhiteStop::Ended => ScanEnd::Eof,
            WhiteStop::Unclosed(_) => ScanEnd::Unclosed,
        };
        let mut at = self
            .fte_whitespace(run, bytes, open.saturating_add(1))
            .map_err(white)?;
        let mut start = at;
        // The pieces of the argument being read before a directive inside it.
        let mut pieces = Vec::new();
        let mut args = Vec::new();
        let mut extra = 0_usize;
        let mut too_many = false;
        let mut level = 0_usize;
        loop {
            let mut byte = byte_at(text, at).ok_or(ScanEnd::Eof)?;
            if byte == b'"' {
                at = string_end(text, at);
                byte = byte_at(text, at).ok_or(ScanEnd::Eof)?;
            }
            // GMQ-21.7: under GMQCC a comment inside an argument is white space, as the C
            // preprocessor takes comments out first, so a `,` or `)` in it ends nothing.
            if self.dialect == Dialect::Gmqcc
                && byte == b'/'
                && matches!(byte_at(text, at.saturating_add(1)), Some(b'/' | b'*'))
            {
                at = comment_end(text, at).ok_or(ScanEnd::Unclosed)?;
                continue;
            }
            // GMQ-21.4: under GMQCC a directive at the start of a line inside an argument is
            // run, as the C preprocessor Xonotic runs first runs it; the argument is its text
            // around the directive and what it skips.
            if self.dialect == Dialect::Gmqcc
                && byte == b'\n'
                && byte_at(text, skip_blanks(text, at.saturating_add(1))) == Some(b'#')
            {
                // The line break ends a line comment before it, as it does in the file.
                pieces.push(start..at.saturating_add(1));
                // From the line break, which the directive's line starts after.
                at = self.fte_whitespace(run, bytes, at).map_err(white)?;
                start = at;
                continue;
            }
            match byte {
                b'(' => level = level.saturating_add(1),
                b',' | b')' if level == 0 => {
                    if byte == b',' && variadic == Variadic::Yes && args.len() >= named {
                        extra = extra.saturating_add(1);
                    } else {
                        pieces.push(start..at);
                        args.push(std::mem::take(&mut pieces));
                        if byte == b')' {
                            return Ok(Scanned {
                                args,
                                extra,
                                too_many,
                                close: at,
                            });
                        }
                        at = self
                            .fte_whitespace(run, bytes, at.saturating_add(1))
                            .map_err(white)?;
                        start = at;
                        too_many |= args.len() == FTE_MAX_PARAMS || args.len() > named;
                        continue;
                    }
                }
                b')' => level = level.saturating_sub(1),
                _ => {}
            }
            at = at.saturating_add(1);
        }
    }

    /// The name `item` of a refused use, read as itself, reading going on where `refused` says.
    fn refuse(&self, run: &mut Run, item: Item, refused: Refused) -> Option<Item> {
        if let Refused::After(at) = refused {
            self.resume_after(run, &item, at);
        }
        Some(item)
    }

    /// Reading of the text the name `item` stood in goes on at `after`, the byte after its use's
    /// `)`, where `QCC_PR_ExpandPreProcessorMacro` leaves `pr_file_p`; the lexical errors of
    /// the text its arguments took are not reported there (FTEF-14.22).
    /// FTEF-21.45: under `debugmacros` a use of a macro with parameters prints `"%s:%i: macro
    /// %s: %s\n"` of `s_filen`, the line its arguments end on, its name and `pr_file_p`, the
    /// rest of the text being read after its `)`: a file's with the line feed `QCC_LoadFile`
    /// writes after it, or a chunk's.
    fn print_expansion(&self, run: &mut Run, item: &Item, (name, line): (&str, i32), after: usize) {
        let rest = match item.place {
            Place::Chunk(_) => run
                .chunks()
                .last()
                .and_then(|chunk| chunk.text.bytes.get(after..))
                .unwrap_or_default()
                .to_vec(),
            Place::File => {
                let file = self.sources.file(item.tok.span.file);
                let mut rest = file
                    .and_then(|file| file.text.get(after..))
                    .unwrap_or_default()
                    .to_vec();
                rest.push(b'\n');
                rest
            }
            Place::Builtin => return,
        };
        let style = MessageStyle::of(self.fte.flags);
        let mut printed = style.place(Self::fte_file_name(run), i64::from(line));
        printed.extend_from_slice(format!(" macro {name}: ").as_bytes());
        printed.extend_from_slice(rest.split(|&b| b == 0).next().unwrap_or_default());
        printed.push(b'\n');
        run.out.printed.push((run.out.tokens.len(), printed));
    }

    fn resume_after(&self, run: &mut Run, item: &Item, after: usize) {
        match item.place {
            Place::Chunk(end) => {
                if let Some(chunk) = run.chunk_mut() {
                    chunk
                        .stream
                        .resume_at(&chunk.text.bytes, after, self.lexing());
                    chunk.consumed.push(Span::new(end, after));
                }
            }
            Place::Builtin => {}
            Place::File => {
                let file = self.sources.file(item.tok.span.file);
                if let (Some(cursor), Some(file)) = (run.cursors.last_mut(), file) {
                    cursor.stream.resume_at(&file.text, after, self.lexing());
                    let consumed = Span::new(item.tok.span.span.end, after);
                    cursor.skipped.push(consumed);
                }
            }
        }
    }

    /// Closes the chunk `chunk`, whose last token has been read (`QCC_PR_UnInclude`, and its
    /// `currentchunk->cnst->inside--`), and reports its lexical errors outside the text a macro used in it took
    /// as arguments, each where its first byte came from, a stored body's or a use's, and once
    /// at that place (FTEF-14.77).
    ///
    /// FTEQCC reads the stored body anew at every use (`QCC_PR_IncludeChunkEx`), so a lexical
    /// error in it is given at every use, located by `s_filen`, the file and line of the use
    /// and the macro's name (FTEF-14.74). This profile places the error at the byte it came
    /// from, the stored body's, the same place for every use, and QCD-1.6 makes a rule broken
    /// at one place one report there: a use whose chunk gives an error already reported at its
    /// place adds nothing. The same holds for an argument's bytes written twice into one
    /// expansion.
    pub(crate) fn close_chunk(run: &mut Run, chunk: &ChunkReader) {
        run.closed_chunk(&chunk.name);
        for d in &chunk.stream.diagnostics {
            let consumed = chunk
                .consumed
                .iter()
                .any(|s| s.start <= d.span.start && d.span.start < s.end);
            if consumed {
                continue;
            }
            // `Run::report` gives nothing for an error already reported at its place.
            let (span, _) = chunk.place(d.span.range());
            run.report(d.code, d.message.clone(), span);
        }
    }

    /// Whether the word `QCC_PR_CheckCompConst` reads at the name `item` ends with the name
    /// (FTEF-14.13): the byte after it in the text FTEQCC reads, a file's or a chunk's, is one
    /// [`ends_word`] names, or there is none.
    pub(crate) fn word_ends_after(&self, run: &Run, item: &Item) -> bool {
        let next = match item.place {
            Place::Chunk(end) => run
                .chunks()
                .last()
                .and_then(|chunk| chunk.text.bytes.get(end).copied()),
            Place::Builtin => None,
            Place::File => self
                .sources
                .file(item.tok.span.file)
                .and_then(|file| file.text.get(item.tok.span.span.end).copied()),
        };
        next.is_none_or(ends_word)
    }

    /// Whether FTEQCC leaves the name `item` of the macro `name` as it is because the macro is
    /// already being expanded (FTEF-14.17): `QCC_PR_CheckCompConst` expands no macro in the
    /// chunk of its own expansion (`currentchunk->cnst != c`), no object-like macro with 8
    /// chunks of it open (`if (c->inside >= 8)`) and no function-like one with more than 8
    /// (`if (c->inside>8) return false;`).
    fn fte_recursion_stops(&self, run: &Run, item: &Item, (name, mac): (&str, &Macro)) -> bool {
        let own_chunk = matches!(item.place, Place::Chunk(_))
            && run.chunks().last().is_some_and(|chunk| chunk.name == name);
        let open = run.chunks_of(name);
        own_chunk
            || if mac.params.is_some() {
                open > FTE_MAX_OPEN_CHUNKS
            } else {
                open >= FTE_MAX_OPEN_CHUNKS
            }
    }
}

/// Whether `byte` ends the word `QCC_PR_CheckCompConst` reads as a macro's name
/// (FTEF-14.13): a NUL, white space (`qcc_iswhite`: space, CR, LF, tab and vertical tab) or
/// one of `)(+-*/|&=^~[]"{};:<>,.#`.
pub(crate) fn ends_word(byte: u8) -> bool {
    const STOPS: &[u8] = b")(+-*/|&=^~[]\"{};:<>,.#";
    byte == 0 || is_fteqcc_whitespace(byte) || STOPS.contains(&byte)
}
