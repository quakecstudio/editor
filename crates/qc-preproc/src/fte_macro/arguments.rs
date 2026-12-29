// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_CheckCompConst, QCC_PR_LexWhitespace

//! The arguments of a macro's use, found in the text after its `(`.

use std::ops::Range;
use std::rc::Rc;

use qc_lexer::Dialect;

use super::define::FTE_MAX_PARAMS;
use super::text::Text;
use super::word::{comment_end, string_end};
use crate::fte_directive::{Bytes, WhiteStop, byte_at, skip_blanks};
use crate::macros::{Macro, Variadic};
use crate::run::{Item, Place, Run};
use crate::{FileSpan, Loader, Preprocessor};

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
pub(super) struct Call {
    /// Each argument's text; the one after the named ones is the variadic argument.
    pub(super) args: Vec<Text>,
    /// `extraparam` ([`Scanned::extra`]).
    pub(super) extra: usize,
    /// [`Scanned::too_many`].
    pub(super) too_many: bool,
    /// The offset after the `)` in the text the name stands in.
    pub(super) after: usize,
}

/// Where a use's name is read and where reading goes on after it, with the lines FTEQCC gives
/// a built-in constant there (FTEF-14.27).
pub(super) struct Use {
    pub(super) call: Option<Call>,
    /// The use, from its name to its `)`.
    pub(super) span: FileSpan,
    /// The line a built-in constant an argument copies has: the chunk the use stands in's own,
    /// or for a use in a file the line its `)` is on.
    pub(super) argument_line: i32,
    /// The line of the expansion's chunk: where reading was when the use ended.
    pub(super) chunk_line: i32,
    /// Where reading goes on if the use is refused.
    pub(super) refused: Refused,
}

/// Why a use of a function-like macro is not expanded.
pub(super) enum CallError {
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
pub(super) enum Refused {
    /// After the name: the use is read again as it is written.
    AsWritten,
    /// At this offset, the end of the text its arguments were scanned in, as directives ran
    /// there, and none may run twice.
    After(usize),
}

impl<L: Loader> Preprocessor<L> {
    /// The text the name `item` stands in and the offset after the name: the innermost chunk
    /// for a name read from a chunk, which is the chunk being read, and otherwise the file the
    /// name is in.
    pub(super) fn use_text(&self, run: &Run, item: &Item) -> Option<(Bytes, usize)> {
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
    pub(super) fn read_use(
        &mut self,
        run: &mut Run,
        item: &Item,
        mac: &Macro,
    ) -> Result<Use, CallError> {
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
}
