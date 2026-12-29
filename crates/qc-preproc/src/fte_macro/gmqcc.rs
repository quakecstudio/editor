// SPDX-License-Identifier: GPL-3.0-or-later

//! What GMQCC's build adds, where the C preprocessor runs first: arguments expanded alone, and an
//! expansion read again with the text after it (GMQ-21).

use std::rc::Rc;

use qc_lexer::{Span, is_name_char, is_name_start};

use super::chunk::ChunkReader;
use super::text::{Origin, Text};
use super::word::{Word, matching_paren, parse2};
use crate::fte_directive::Bytes;
use crate::macros::Macro;
use crate::output::Expansion;
use crate::run::{Item, Place, Run};
use crate::token_stream::TokenStream;
use crate::{ExpansionId, FileSpan, Loader, PpToken, Preprocessor};

/// GMQ-21.6: for each parameter of `params`, and last the variadic arguments, whether the body
/// `body` names it beside no `#` or `##`, where C replaces it by its argument expanded alone.
pub(super) fn plain_params(body: &[u8], params: &[Vec<u8>]) -> Vec<bool> {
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

/// What follows a use's end in the text it stands in, for a rescan (GMQ-21.3).
enum Group {
    /// Nothing but white space: the text ends.
    Ended,
    /// A parenthesised group, which ends before this offset.
    At(usize),
}

impl Group {
    /// What follows `from` in `bytes`: `None` for something other than a group.
    pub(super) fn after(bytes: &[u8], from: usize) -> Option<Self> {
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

impl<L: Loader> Preprocessor<L> {
    /// Whether `bytes` hold a word that names a macro or a built-in constant, which an expansion
    /// of them would replace (GMQ-21.6).
    pub(super) fn names_a_macro(&self, bytes: &[u8]) -> bool {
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
    pub(super) fn pre_expand(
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

    /// GMQ-21.3: under GMQCC, an expansion `text` that ends with the name of a function-like
    /// macro takes the parenthesised group that follows the use in the text it stands in, as the
    /// C preprocessor Xonotic runs first rescans the expansion with the text after it:
    /// `ORDERED(F)(a, b)` of `#define ORDERED(F) F##_UNORDERED` calls `F_UNORDERED(a, b)`.
    /// `resume` is moved past the group taken.
    pub(super) fn cpp_rescan(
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
}
