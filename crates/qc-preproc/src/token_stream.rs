// SPDX-License-Identifier: GPL-3.0-or-later

//! The tokens of one text, read again from where they change when a directive changes how the text
//! is lexed.

use std::ops::Range;

use qc_lexer::{Dialect, LexFlag, LexFlags, Punct, Span, Token, TokenKind, lex_flagged};

use super::macros::MacroTable;

/// The tokens of the first lexing [`TokenStream::resume_at`] tries, one after another, to lex
/// again only as far as, before it lexes the rest of the text again (FTEF-14.22).
const RESYNC_TRIES: usize = 8;

/// The tokens lexed from one text, a file's or an FTEQCC expansion's, and where reading
/// stands in them.
#[derive(Debug, Default)]
pub(super) struct TokenStream {
    pub(super) tokens: Vec<Token>,
    pub(super) pos: usize,
    pub(super) diagnostics: Vec<qc_lexer::Diagnostic>,
    /// Where reading last went on after text read otherwise than as these tokens, a directive's
    /// or a use's arguments ([`Self::resume_at`]); 0 before it has.
    pub(super) read_on: usize,
    /// How the tokens from where reading stands were lexed ([`Lexing::key`]).
    pub(super) key: LexKey,
}

/// How a text is lexed: in its dialect and, under FTEQCC, with the compiler flags in force and
/// the macros a string's `#NAME` reads under `macroinstrings` (FTEF-12.12).
#[derive(Clone, Copy)]
pub(crate) struct Lexing<'a> {
    pub(super) dialect: Dialect,
    pub(super) flags: LexFlags,
    pub(super) macros: Option<&'a MacroTable>,
    /// How many times the macros have changed, which matters under `macroinstrings` only.
    pub(super) edits: u64,
}

/// What decides how [`Lexing`] lexes a text, besides the text: two lexings of one key lex it
/// alike.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct LexKey {
    flags: LexFlags,
    edits: u64,
}

impl Lexing<'_> {
    /// The lexing of `dialect` with FTEQCC's default flags and no macro.
    pub(crate) fn plain(dialect: Dialect) -> Self {
        Self {
            dialect,
            flags: LexFlags::default(),
            macros: None,
            edits: 0,
        }
    }

    pub(super) fn key(self) -> LexKey {
        LexKey {
            flags: self.flags,
            edits: if self.flags.has(LexFlag::MacroInStrings) {
                self.edits
            } else {
                0
            },
        }
    }

    /// The tokens and lexical errors of `text`.
    pub(super) fn lex(self, text: &[u8]) -> qc_lexer::Lexed {
        let macros = self.macros;
        let lookup = move |name: &[u8]| {
            let mac = macros?.get(&String::from_utf8_lossy(name))?;
            Some(mac.text().map_or_default(|text| text.bytes().to_vec()))
        };
        lex_flagged(text, self.dialect, self.flags, &lookup)
    }
}

/// `lexed`, the lexing of a text from its byte `offset`, with its spans moved to the text's.
fn shifted(lexed: qc_lexer::Lexed, offset: usize) -> qc_lexer::Lexed {
    let shift = |span: Span| {
        Span::new(
            span.start.saturating_add(offset),
            span.end.saturating_add(offset),
        )
    };
    qc_lexer::Lexed {
        tokens: lexed
            .tokens
            .into_iter()
            .map(|mut token| {
                token.span = shift(token.span);
                token.kind = moved_frames(token.kind, shift);
                token
            })
            .collect(),
        diagnostics: lexed
            .diagnostics
            .into_iter()
            .map(|mut d| {
                d.span = shift(d.span);
                d
            })
            .collect(),
    }
}

/// The tokens and lexical errors of the bytes `range` of `text`, their spans from the range's
/// start, as reading on at that byte reads them (FTEF-14.22): it starts a line only where only
/// white space comes before it on its line, so in the middle of a line a `#` there starts no
/// directive and a `#warning` after it no raw text. In the middle of a line the bytes are lexed
/// after a `;`, a token of its own that changes nothing after it, which is then dropped.
pub(super) fn lex_from(text: &[u8], range: Range<usize>, lexing: Lexing<'_>) -> qc_lexer::Lexed {
    let part = text.get(range.clone()).unwrap_or_default();
    let line_start = text
        .get(..range.start)
        .unwrap_or_default()
        .iter()
        .rev()
        .take_while(|&&b| b != b'\n')
        .all(|&b| lexing.dialect.is_whitespace(b));
    if line_start {
        return lexing.lex(part);
    }
    let mut after_token = Vec::with_capacity(part.len().saturating_add(1));
    after_token.push(b';');
    after_token.extend_from_slice(part);
    let lexed = lexing.lex(&after_token);
    let back = |span: Span| Span::new(span.start.saturating_sub(1), span.end.saturating_sub(1));
    qc_lexer::Lexed {
        tokens: lexed
            .tokens
            .into_iter()
            .skip(1)
            .map(|mut token| {
                token.span = back(token.span);
                token.kind = moved_frames(token.kind, back);
                token
            })
            .collect(),
        diagnostics: lexed
            .diagnostics
            .into_iter()
            .map(|mut d| {
                d.span = back(d.span);
                d
            })
            .collect(),
    }
}

/// `kind` with the spans of the frame names it holds, if any, moved by `place`: a token lexed
/// from part of a text stands where `place` says its bytes are (FTEF-14.22, QC-9.7).
pub(super) fn moved_frames(kind: TokenKind, place: impl Fn(Span) -> Span) -> TokenKind {
    match kind {
        TokenKind::Frames(names) => TokenKind::Frames(
            names
                .into_iter()
                .map(|mut name| {
                    name.span = place(name.span);
                    name
                })
                .collect(),
        ),
        other => other,
    }
}

impl TokenStream {
    /// The tokens of `text` as `lexing` lexes it, read from the first.
    pub(super) fn lex(text: &[u8], lexing: Lexing<'_>) -> Self {
        let lexed = lexing.lex(text);
        Self {
            tokens: lexed.tokens,
            pos: 0,
            diagnostics: lexed.diagnostics,
            read_on: 0,
            key: lexing.key(),
        }
    }

    /// Under FTEQCC, the text `text` from where reading stands lexed again when its tokens were
    /// lexed otherwise than `lexing` lexes it (FTEF-12.12): since a `#pragma flag` changed the
    /// flags the lexer reads, or under `macroinstrings` the macros changed. FTEQCC lexes each
    /// token as it reads it, with the flags and macros of that moment.
    pub(super) fn refresh(&mut self, text: &[u8], lexing: Lexing<'_>) {
        let key = lexing.key();
        if key == self.key {
            return;
        }
        // A change of the macros alone matters only to a string with a `#` in it.
        let macros_only = key.flags == self.key.flags;
        self.key = key;
        let hashed = |t: &Token| match t.kind {
            TokenKind::String(_) => text.get(t.span.range()).is_some_and(|b| b.contains(&b'#')),
            _ => false,
        };
        if macros_only
            && !self
                .tokens
                .get(self.pos..)
                .unwrap_or_default()
                .iter()
                .any(hashed)
        {
            return;
        }
        let offset = self.read_offset().min(text.len());
        let rest = shifted(lex_from(text, offset..text.len(), lexing), offset);
        // The tokens not read yet are those from `pos`, which start at or after where reading
        // stands, so they are the ones lexed again.
        self.tokens.truncate(self.pos);
        self.tokens.extend(rest.tokens);
        self.diagnostics.retain(|d| d.span.start < offset);
        self.diagnostics.extend(rest.diagnostics);
    }

    /// Where reading stands: after the last token read, or where reading went on after a
    /// directive or a use's arguments when that is later.
    pub(super) fn read_offset(&self) -> usize {
        let token_end = self
            .pos
            .checked_sub(1)
            .and_then(|before| self.tokens.get(before))
            .map_or(0, |token| token.span.end);
        token_end.max(self.read_on)
    }

    /// Where the code before the token at `hash`, the next to be read, is read from: the end of
    /// the token before it, or where reading went on after a directive or a use's arguments
    /// when that is later (FTEF-14.53).
    pub(super) fn code_start(&self, hash: usize) -> usize {
        let token_end = self
            .pos
            .checked_sub(1)
            .and_then(|before| self.tokens.get(before))
            .map_or(0, |token| token.span.end);
        token_end.max(self.read_on).min(hash)
    }

    /// Reading goes on at the byte `offset` of `text`, the text these tokens were lexed from,
    /// where FTEQCC's reading goes on after a use's arguments or a `#define` (FTEF-14.22,
    /// FTEF-14.24): from the first token at or after it, and the text from `offset` lexed
    /// again unless only white space stands between the token before it and `offset`, so
    /// that no token or comment of the text as first lexed stands across it, and its tokens
    /// and lexical errors are those of the text from there. The text is lexed again only as far
    /// as a token of the first lexing that the new lexing reaches as that one did
    /// ([`Relexed`]), so a file of many such uses is not lexed again whole for each.
    /// Returns how many bytes were lexed again.
    pub(super) fn resume_at(&mut self, text: &[u8], offset: usize, lexing: Lexing<'_>) -> usize {
        let lexed_from = core::mem::replace(&mut self.read_on, offset);
        let next = self.tokens.partition_point(|t| t.span.start < offset);
        // The tokens from `read` on are those not read yet, or read again from here.
        let read = self.pos.min(next);
        self.pos = next;
        let Some(relexed) = Relexed::from(&self.tokens, text, offset, lexed_from, lexing) else {
            return 0;
        };
        let Relexed {
            kept,
            resumed,
            tokens,
            diagnostics,
        } = relexed;
        // The new tokens go in the places before `kept` that hold tokens read or replaced, so
        // the tokens after them do not move; places left over between hold a token of no text
        // at `offset`, which keeps the tokens in order and is never read.
        match kept.checked_sub(tokens.len()).filter(|&at| at >= read) {
            Some(at) => {
                let unread = Token {
                    kind: TokenKind::Punct(Punct::Semicolon),
                    span: Span::new(offset, offset),
                    line_start: false,
                };
                let places = self.tokens.get_mut(next..at).unwrap_or_default();
                places.fill(unread);
                let places = self.tokens.get_mut(at..kept).unwrap_or_default();
                for (place, token) in places.iter_mut().zip(tokens) {
                    *place = token;
                }
                self.pos = at;
            }
            None => {
                self.tokens.splice(next..kept, tokens);
            }
        }
        merge_errors(&mut self.diagnostics, offset, resumed, diagnostics);
        resumed.min(text.len()).saturating_sub(offset)
    }
}

/// The tokens and lexical errors of a text from a byte where reading goes on, lexed again as
/// [`TokenStream::resume_at`] lexes them: in place of the tokens of the first lexing from the
/// one that ends after that byte up to the token `kept`, which starts at `resumed`.
pub(super) struct Relexed {
    pub(super) kept: usize,
    pub(super) resumed: usize,
    pub(super) tokens: Vec<Token>,
    pub(super) diagnostics: Vec<qc_lexer::Diagnostic>,
}

impl Relexed {
    /// The text from `offset` of `text`, whose first lexing under `dialect` is `tokens`,
    /// lexed again (FTEF-14.22): `None` when only white space stands between the token before
    /// `offset` and `offset`, as then no token or comment of the first lexing stands across
    /// it. Otherwise only as far as a token of the first lexing that the new lexing reaches as
    /// that one did ([`Relexed::window`]), so a text of many such places is not lexed again
    /// whole for each. `lexed_from` is where reading last went on: the tokens after it were
    /// lexed from there, so a token of an earlier lexing that stands across it ends no gap.
    pub(super) fn from(
        tokens: &[Token],
        text: &[u8],
        offset: usize,
        lexed_from: usize,
        lexing: Lexing<'_>,
    ) -> Option<Self> {
        let dialect = lexing.dialect;
        let next = tokens.partition_point(|t| t.span.start < offset);
        let before = next.checked_sub(1).and_then(|last| tokens.get(last));
        let gap_start = before.map_or(0, |t| {
            if t.span.start < lexed_from && lexed_from < t.span.end {
                lexed_from
            } else {
                t.span.end
            }
        });
        // FTEF-13.18: under FTEQCC a line ending in the gap was read by `QCC_PR_LexComment`,
        // which reading on reads otherwise, so the text after it is lexed again.
        let clean = gap_start <= offset
            && text.get(gap_start..offset).is_some_and(|gap| {
                gap.iter().all(|&b| dialect.is_whitespace(b))
                    && !(dialect.has_fteqcc_extensions()
                        && gap.iter().any(|&b| b == b'\n' || b == b'\r'))
            });
        if clean {
            return None;
        }
        let window = (next..tokens.len())
            .take(RESYNC_TRIES)
            .find_map(|kept| Some(kept).zip(Self::window(tokens, text, offset, kept, lexing)));
        let (kept, rest) =
            window.unwrap_or_else(|| (tokens.len(), lex_from(text, offset..text.len(), lexing)));
        let rest = shifted(rest, offset);
        Some(Self {
            kept,
            resumed: tokens.get(kept).map_or(usize::MAX, |t| t.span.start),
            tokens: rest.tokens,
            diagnostics: rest.diagnostics,
        })
    }

    /// The text from `offset` to the token `kept` of `tokens`, the first lexing, lexed again,
    /// when lexing the whole text from `offset` would reach that token as the first lexing did,
    /// so the tokens from it on stand: the new tokens end before it with only white space after
    /// them, none is a string (which may join the next, QC-13) or a `#` that may start a
    /// directive (whose `#warning` text is read raw, FTEF-14.38), nor is the kept token a
    /// string. A lexical error then needs no check of its own: one in a token ends with the
    /// token, and one outside any token (an unclosed comment, a stray byte) is no white space
    /// after the last token, so none runs on into the kept token.
    fn window(
        tokens: &[Token],
        text: &[u8],
        offset: usize,
        kept: usize,
        lexing: Lexing<'_>,
    ) -> Option<qc_lexer::Lexed> {
        let dialect = lexing.dialect;
        let resume = tokens
            .get(kept)
            .filter(|t| !matches!(t.kind, TokenKind::String(_)))?
            .span
            .start;
        let window = text.get(offset..resume)?;
        let lexed = lex_from(text, offset..resume, lexing);
        let last_end = lexed.tokens.last().map_or(0, |t| t.span.end);
        let lands = lexed.tokens.last().is_none_or(|last| {
            !matches!(last.kind, TokenKind::String(_)) && last.span.end < window.len()
        }) && window
            .get(last_end..)
            .is_some_and(|after| after.iter().all(|&b| dialect.is_whitespace(b)))
            && !lexed
                .tokens
                .iter()
                .any(|t| t.kind == TokenKind::Punct(Punct::Hash) && t.line_start);
        lands.then_some(lexed)
    }
}

/// The lexical errors after the text from `offset` was lexed again up to the byte `resumed`
/// ([`Relexed`]): the first lexing's errors before `offset` and from `resumed` on stand; those
/// between are `again`, the new lexing's.
pub(super) fn merge_errors(
    errors: &mut Vec<qc_lexer::Diagnostic>,
    offset: usize,
    resumed: usize,
    again: Vec<qc_lexer::Diagnostic>,
) {
    let mut after = Vec::new();
    for d in std::mem::take(errors) {
        if d.span.start < offset {
            errors.push(d);
        } else if d.span.start >= resumed {
            after.push(d);
        }
    }
    errors.extend(again);
    errors.extend(after);
}
