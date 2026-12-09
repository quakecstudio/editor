// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQCC's digraphs and trigraphs (GMQ-29): `lex_getch` reads each character of the source
//! through `lex_try_trigraph` and `lex_try_digraph`, so `??(` is `[` everywhere and `<:` is `[`
//! outside a string. Here the text is translated before it is lexed, with the offset in the
//! source of each translated byte, so every span still points into the source.

use qc_diag::Span;

/// The bytes of a trigraph: `??` and its last.
const TRIGRAPH_LEN: usize = 3;

/// The three bytes `??` and one of these is the byte after it (`lex_try_trigraph`).
const TRIGRAPHS: [(u8, u8); 9] = [
    (b'=', b'#'),
    (b'/', b'\\'),
    (b'\'', b'^'),
    (b'(', b'['),
    (b')', b']'),
    (b'!', b'|'),
    (b'<', b'{'),
    (b'>', b'}'),
    (b'-', b'~'),
];

/// The two bytes of each digraph and the byte it is (`lex_try_digraph`).
const DIGRAPHS: [([u8; 2], u8); 5] = [
    (*b"<:", b'['),
    (*b":>", b']'),
    (*b"<%", b'{'),
    (*b"%>", b'}'),
    (*b"%:", b'#'),
];

/// Where the lexer is, as far as the translation cares: digraphs are not read in a string
/// (`lex->flags.nodigraphs = true;` around `lex_finish_string(lex, '"')`), and a `"` in a
/// comment or a character constant opens none.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Code,
    /// After `/`, which may open a comment.
    Slash,
    LineComment,
    BlockComment,
    /// In a block comment after `*`, which may close it.
    BlockStar,
    /// In a string; `Escaped` after its `\`.
    String,
    StringEscaped,
    /// In a character constant or vector, `'...'`; `Escaped` after its `\`.
    Quoted,
    QuotedEscaped,
}

impl Place {
    /// Whether a digraph is read here: not in a string, its escapes included (GMQ-29.2).
    const fn digraphs(self) -> bool {
        !matches!(self, Self::String | Self::StringEscaped)
    }

    /// Where the lexer is after the translated byte `b`.
    const fn after(self, b: u8) -> Self {
        match (self, b) {
            (Self::Code | Self::Slash, b'"') => Self::String,
            (Self::Code | Self::Slash, b'\'') => Self::Quoted,
            (Self::Code, b'/') => Self::Slash,
            (Self::Slash, b'/') => Self::LineComment,
            (Self::Slash, b'*') => Self::BlockComment,
            (Self::LineComment, b'\n')
            | (Self::String, b'"')
            | (Self::Quoted, b'\'')
            | (Self::Code | Self::Slash, _) => Self::Code,
            (Self::BlockComment | Self::BlockStar, b'*') => Self::BlockStar,
            (Self::BlockStar, b'/') => Self::Code,
            (Self::BlockComment | Self::BlockStar, _) => Self::BlockComment,
            (Self::String, b'\\') => Self::StringEscaped,
            (Self::StringEscaped, _) => Self::String,
            (Self::Quoted, b'\\') => Self::QuotedEscaped,
            (Self::QuotedEscaped, _) => Self::Quoted,
            (place, _) => place,
        }
    }
}

/// A text with its digraphs and trigraphs translated, and the offset in the source each of its
/// bytes starts at.
pub(crate) struct Translated {
    /// The translated text.
    pub(crate) text: Vec<u8>,
    /// For each byte of `text`, and one past its end, the offset in the source it starts at.
    starts: Vec<usize>,
}

impl Translated {
    /// `source` translated as GMQCC's `lex_getch` reads it (GMQ-29.1 to GMQ-29.3), or `None`
    /// when it has no `??` and no digraph, and reads as it is.
    pub(crate) fn of(source: &[u8]) -> Option<Self> {
        let any = source.windows(2).any(|pair| {
            pair == b"??"
                || DIGRAPHS
                    .iter()
                    .any(|(digraph, _)| pair == digraph.as_slice())
        });
        if !any {
            return None;
        }
        let mut out = Self {
            text: Vec::with_capacity(source.len()),
            starts: Vec::with_capacity(source.len().saturating_add(1)),
        };
        let mut place = Place::Code;
        let mut at = 0;
        while let Some(&byte) = source.get(at) {
            let next = source.get(at.saturating_add(1)).copied();
            let third = source.get(at.saturating_add(2)).copied();
            // GMQ-29.1: `??` and a byte of the table is that byte; else every byte read ahead
            // goes back (`lex_ungetch`) and is read again as it is, with no translation.
            let (read, consumed): (u8, usize) = match (byte, next, third) {
                (b'?', Some(b'?'), Some(c)) => {
                    match TRIGRAPHS.iter().find(|(from, _)| *from == c) {
                        Some(&(_, to)) => (to, TRIGRAPH_LEN),
                        None => (byte, 0),
                    }
                }
                (b'<' | b':' | b'%', Some(c), _) if place.digraphs() => {
                    let pair = [byte, c];
                    match DIGRAPHS.iter().find(|(digraph, _)| *digraph == pair) {
                        Some(&(_, to)) => (to, 2),
                        None => (byte, 0),
                    }
                }
                _ => (byte, 0),
            };
            if consumed > 0 {
                out.push(read, at, &mut place);
                at = at.saturating_add(consumed);
                continue;
            }
            out.push(byte, at, &mut place);
            // The bytes `lex_try_trigraph` or `lex_try_digraph` read ahead and put back are
            // read again with no translation (GMQ-29.3).
            let ahead = match (byte, next) {
                (b'?', Some(b'?')) if third.is_some() => 2,
                (b'?', Some(_)) => 1,
                (b'<' | b':' | b'%', Some(_)) if place.digraphs() => 1,
                _ => 0,
            };
            for back in 1..=ahead {
                let from = at.saturating_add(back);
                if let Some(&b) = source.get(from) {
                    out.push(b, from, &mut place);
                }
            }
            at = at.saturating_add(ahead).saturating_add(1);
        }
        out.starts.push(source.len());
        Some(out)
    }

    /// Writes `byte`, read from the source at `from`, and moves `place` past it.
    fn push(&mut self, byte: u8, from: usize, place: &mut Place) {
        self.text.push(byte);
        self.starts.push(from);
        *place = place.after(byte);
    }

    /// The span of the source that `span` of the translated text was read from.
    pub(crate) fn source_span(&self, span: Span) -> Span {
        let at = |offset: usize| {
            self.starts
                .get(offset)
                .or_else(|| self.starts.last())
                .copied()
                .unwrap_or(0)
        };
        Span::new(at(span.start), at(span.end))
    }

    /// The offset in the translated text of the first byte read at or after `offset` in the
    /// source.
    pub(crate) fn translated_offset(&self, offset: usize) -> usize {
        self.starts.partition_point(|&start| start < offset)
    }
}
