// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading a file from start to end: the next token from the text or an expansion, the directives on
//! the way, and each token written out.

use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use qc_lexer::{Code, Dialect, LexFlag, Punct, Span, Token, TokenKind};

use super::compiler_flags::FlagEdit;
use super::frames::{FrameFile, FrameMacros, FrameSource, LIMIT_QCC_MAX_FRAMES, frame_float};
use super::fte_directive::{
    Bytes, FileStart, Lists, Position, Resume, TextStart, first_nul, qcc_load_as,
};
use super::fte_keywords::KeywordEdit;
use super::fte_macro::ends_word;
use super::output::{FileOutput, PpToken};
use super::run::{Cursor, Guard, Item, Place, Run};
use super::source::{FileId, FileSpan, Loader, TextOrigin};
use super::token_stream::TokenStream;
use super::{Preprocessor, cond, fte_directive, fte_macro, normalize};

impl<L: Loader> Preprocessor<L> {
    /// [`Self::preprocess_file`] of the file at `path`, named `name`, that starts as `start`
    /// says, with the files of its lists read where `lists` says.
    pub(super) fn preprocess(
        &mut self,
        path: &Path,
        name: Vec<u8>,
        (start, lists): (FileStart, Lists),
    ) -> io::Result<FileOutput> {
        let (path, bytes) = self.file_rules.open(&mut self.loader, &normalize(path))?;
        let warnings = self
            .dialect
            .has_fteqcc_extensions()
            .then_some(self.fte.warnings);
        let mut run = Run {
            unit: name.clone(),
            lists,
            warnings,
            frames: FrameMacros::for_dialect(self.dialect),
            guard: Guard::for_dialect(self.dialect),
            ..Run::default()
        };
        run.out.warnings.extend(warnings.map(|w| (0, w)));
        if self.dialect.has_fteqcc_extensions() {
            run.out
                .flags
                .push((0, FlagEdit::whole(self.fte.flags.compiler_flags())));
            run.out
                .keywords
                .push((0, KeywordEdit::whole(self.fte.keywords())));
            run.out.targets.push((0, self.fte.opcodes));
            run.out.frame_rates.push((0, self.fte.frame_rate));
        }
        let file = self.add_source(&mut run, path.clone(), bytes, start);
        let cursor = self.cursor(file, path, name, start.text_start());
        run.cursors.push(cursor);
        while let Some(item) = self.next_item(&mut run) {
            let Some(item) = self.explicit_use(&mut run, item) else {
                continue;
            };
            // FTEF-12.13: `if (flag_hashonly || !QCC_PR_CheckCompConst()) QCC_PR_LexName ();`, so
            // under `hashonly` only a name after a `#` is a macro's or a built-in constant's.
            let hash_only = self.dialect.has_fteqcc_extensions() && self.fte.flags.hash_only();
            if hash_only && matches!(item.tok.kind, TokenKind::Name(_)) {
                self.emit(&mut run, item.tok);
                continue;
            }
            if let Some(item) = self.try_expand(&mut run, item) {
                self.emit(&mut run, item.tok);
            }
        }
        Ok(run.out)
    }

    /// Adds the file at `path`, of `bytes`, to the files read: in an FTEQCC dialect the text
    /// FTEQCC's `QCC_LoadFile` hands its lexer (FTEF-14.64), past a `#!` first line in a
    /// module's source (PRJ-4.10), in the vanilla dialect the bytes (QC-1.1).
    pub(super) fn add_source(
        &mut self,
        run: &mut Run,
        path: PathBuf,
        bytes: Vec<u8>,
        start: FileStart,
    ) -> FileId {
        let fteqcc = self.dialect.has_fteqcc_extensions();
        let nul = fteqcc.then(|| first_nul(&bytes)).flatten();
        let (text, origin) = if fteqcc {
            qcc_load_as(bytes, start)
        } else {
            (bytes, TextOrigin::Bytes)
        };
        let file = self.sources.add(path, text, origin);
        // FTEF-14.64: "file contains null bytes %u/%zu", once a file.
        if let Some((at, len)) = nul {
            let span = FileSpan {
                file,
                span: Span::new(at, at.saturating_add(1)),
            };
            run.report(
                Code::W0117,
                format!("file contains null bytes {at}/{len}"),
                span,
            );
        }
        file
    }

    /// In an FTEQCC dialect, a `#` right before the name of a macro it may expand is that
    /// macro's expansion with no `#` (FTE-23.10), as `QCC_PR_Lex` skips the `#` and
    /// `QCC_PR_CheckCompConst` expands the word after it. Returns `item` when it is not such a
    /// `#`, which the parser then reads as it is; `None` when the `#` is gone, or when it went
    /// out with the name after it. The name is the one that touches the `#` in the text FTEQCC
    /// reads, a macro's body's as FTEQCC stored it included (QC-9.16).
    /// GMQ-21.10: GMQCC's preprocessor writes such a `#` out as it is.
    fn explicit_use(&mut self, run: &mut Run, item: Item) -> Option<Item> {
        if self.dialect != Dialect::Fteqcc || item.tok.kind != TokenKind::Punct(Punct::Hash) {
            return Some(item);
        }
        // In the source a `#` before white space or a stop byte names nothing, and nothing
        // needs reading after it.
        let ends_at_hash = item.tok.expansion.is_none()
            && self
                .sources
                .file(item.tok.span.file)
                .and_then(|file| file.text.get(item.tok.span.span.end))
                .is_none_or(|&b| ends_word(b));
        if ends_at_hash {
            return Some(item);
        }
        let Some(next) = self.next_item(run) else {
            return Some(item);
        };
        // FTEF-14.13: the name touches the `#` in the text FTEQCC reads, and `try_expand` sees
        // that its word ends with it.
        let names_word =
            matches!(&next.tok.kind, TokenKind::Name(_)) && next.tok.touches(&item.tok);
        if !names_word {
            run.pending.push(next);
            return Some(item);
        }
        // A use `try_expand` refused, a function-like macro's with no or a bad argument list,
        // goes out as it is: tried again, it would report its error again.
        let next = self.try_expand(run, next)?;
        // FTEF-14.52: a `#` before a word that names no macro is FTEQCC's "Explicit precompiler
        // usage when not defined NAME", which the parser reports where it reads the `#`, as
        // E0209 in a builtin initialiser (FTE-23.10, QC-9.19).
        self.emit(run, item.tok);
        self.emit(run, next.tok);
        None
    }

    pub(super) fn cursor(
        &self,
        file: FileId,
        path: PathBuf,
        name: Vec<u8>,
        start: TextStart,
    ) -> Cursor {
        let text = self.sources.file(file).map_or(&[][..], |f| &f.text[..]);
        Cursor {
            file,
            path,
            read_as: name.clone(),
            name,
            stream: TokenStream::lex(text, self.lexing()),
            conds: cond::CondStack::default(),
            skipped: Vec::new(),
            skip_start: None,
            start,
            line_base: None,
            warnings: vec![(0, self.fte.warnings)],
        }
    }

    pub(super) fn line(&self, file: FileId, offset: usize) -> u32 {
        self.sources.file(file).map_or(0, |f| f.lines.line(offset))
    }

    /// The next token after directives and skipped blocks: from the pushed-back tokens first,
    /// then under FTEQCC from the chunk being read, each chunk closed when reading goes past
    /// its last token (FTEF-14.17), then from the file. Under FTEQCC a `#` that starts a line
    /// of the chunk or the file is a directive there (FTEF-14.52, FTEF-14.46).
    pub(super) fn next_item(&mut self, run: &mut Run) -> Option<Item> {
        if let Some(item) = run.pending.pop() {
            return Some(item);
        }
        let fte = self.dialect.has_fteqcc_extensions();
        while let Some(mut chunk) = run.pop_chunk() {
            chunk.refresh(self.lexing());
            if fte && let Some(hash) = chunk.directive_at() {
                let bytes = chunk.bytes();
                run.push_chunk(chunk);
                let resume = self.fte_directive(run, &bytes, hash, Position::Line);
                chunk = run.pop_chunk()?;
                if let Some(resume) = resume {
                    chunk.resume(hash, resume, self.lexing());
                    run.push_chunk(chunk);
                    continue;
                }
            }
            if let Some(item) = chunk.next_item(self.macro_strings()) {
                run.push_chunk(chunk);
                return Some(item);
            }
            Self::close_chunk(run, &chunk);
        }
        loop {
            let cursor = run.cursors.last_mut()?;
            if let Some(file) = self.sources.file(cursor.file) {
                cursor.stream.refresh(&file.text, self.lexing());
            }
            let Some(token) = cursor.stream.tokens.get(cursor.stream.pos).cloned() else {
                self.finish_cursor(run);
                self.next_listed(run);
                continue;
            };
            let file = cursor.file;
            if fte {
                // An `#include` reads the file it names next, in a cursor of its own above
                // this one, so this one is found by its place.
                let index = run.cursors.len().saturating_sub(1);
                if let Some(resume) = self.fte_file_directive(run, file, &token) {
                    self.resume_cursor(run, index, token.span.start, resume);
                    continue;
                }
                let cursor = run.cursors.last_mut()?;
                cursor.stream.pos = cursor.stream.pos.saturating_add(1);
                return Some(self.fte_file_item(file, token));
            }
            if let Some(end) = self.directive_end(cursor) {
                let stream = &mut cursor.stream;
                let line: Vec<Token> = stream
                    .tokens
                    .get(stream.pos..end)
                    .unwrap_or_default()
                    .to_vec();
                stream.pos = end;
                self.directive(run, &line);
                continue;
            }
            cursor.stream.pos = cursor.stream.pos.saturating_add(1);
            if !cursor.taking() {
                continue;
            }
            return Some(Self::file_item(file, token));
        }
    }

    /// Whether strings are lexed under `macroinstrings` from here (FTEF-12.12).
    fn macro_strings(&self) -> bool {
        self.lexing().flags.has(LexFlag::MacroInStrings)
    }

    /// [`Self::file_item`] under FTEQCC, with the spelling of a string a `#NAME` in it wrote
    /// to under `macroinstrings` (FTEF-12.12).
    fn fte_file_item(&self, file: FileId, token: Token) -> Item {
        let source = self
            .sources
            .file(file)
            .and_then(|f| f.text.get(token.span.range()))
            .unwrap_or_default();
        let spelling = fte_macro::macro_string_spelling(&token.kind, source, self.macro_strings());
        let mut item = Self::file_item(file, token);
        item.tok.spelling = spelling;
        item
    }

    /// The token `token` of the file `file`, as the file's text has it.
    fn file_item(file: FileId, token: Token) -> Item {
        Item {
            tok: PpToken {
                kind: token.kind,
                span: FileSpan {
                    file,
                    span: token.span,
                },
                expansion: None,
                spelling: None,
                follows: None,
            },
            hide: None,
            place: Place::File,
        }
    }

    /// Under FTEQCC, the directive `token` starts in the file `file` the top cursor reads, when
    /// it is a `#` that starts a line there (FTEF-14.52, FTEF-14.53), run; where reading goes on
    /// after it.
    fn fte_file_directive(&mut self, run: &mut Run, file: FileId, token: &Token) -> Option<Resume> {
        if token.kind != TokenKind::Punct(Punct::Hash) {
            return None;
        }
        let cursor = run.cursors.last()?;
        let start = cursor.start;
        let hash = token.span.start;
        let from = cursor.stream.code_start(hash);
        let text = Rc::clone(&self.sources.file(file)?.text);
        if !fte_directive::starts_line(&text, from, hash, start) {
            return None;
        }
        self.fte_directive(run, &Bytes::File(file, text), hash, Position::Line)
    }

    /// Reading of the file of the cursor `index` goes on at `resume`, after the directive whose
    /// `#` is at `hash`; the directive's text is read as no code.
    fn resume_cursor(&self, run: &mut Run, index: usize, hash: usize, resume: Resume) {
        let Some(cursor) = run.cursors.get_mut(index) else {
            return;
        };
        let Some(text) = self.sources.file(cursor.file).map(|f| Rc::clone(&f.text)) else {
            return;
        };
        let end = match resume {
            Resume::At(end) => {
                cursor.stream.resume_at(&text, end, self.lexing());
                end
            }
            Resume::End => {
                cursor.stream.pos = cursor.stream.tokens.len();
                text.len()
            }
        };
        cursor.skipped.push(Span::new(hash, end));
    }

    /// Ends the innermost file: open blocks are reported and closed (QC-9.6, QC-9.12), and
    /// its lexical diagnostics outside skipped blocks are reported.
    fn finish_cursor(&self, run: &mut Run) {
        let Some(mut cursor) = run.cursors.pop() else {
            return;
        };
        let len = self.sources.file(cursor.file).map_or(0, |f| f.text.len());
        if let Some(start) = cursor.skip_start.take() {
            cursor.skipped.push(Span::new(start, len));
        }
        for d in cursor.stream.diagnostics {
            let skipped = cursor
                .skipped
                .iter()
                .any(|s| s.start <= d.span.start && d.span.start < s.end);
            if !skipped {
                // FTEF-14.63: as the settings where FTEQCC read the bytes say.
                let settings = run.warnings.and_then(|_| {
                    cursor
                        .warnings
                        .iter()
                        .rev()
                        .find(|(from, _)| *from <= d.span.start)
                        .map(|&(_, settings)| settings)
                });
                run.report_under(
                    settings.as_ref(),
                    d.code,
                    d.message,
                    FileSpan {
                        file: cursor.file,
                        span: d.span,
                    },
                );
            }
        }
        for opened in cursor.conds.into_open() {
            let span = FileSpan {
                file: cursor.file,
                span: opened,
            };
            run.report(Code::E0110, "#ifdef or #ifndef without #endif", span);
        }
    }

    /// Adds a token to the output, applying the frame macros of QC-8, and in an FTEQCC
    /// dialect those carried from earlier files (FTE-22.4) and its further `$` commands
    /// (FTEF-18.16, FTEF-18.17).
    fn emit(&mut self, run: &mut Run, mut tok: PpToken) {
        match &tok.kind {
            TokenKind::Frames(names) => {
                let here = FrameFile::of(&tok);
                for frame in names {
                    let at = FileSpan {
                        file: tok.span.file,
                        span: frame.span,
                    };
                    match &mut run.frames {
                        FrameMacros::Fteqcc { next } => {
                            let value = *next;
                            *next = next.wrapping_add(1);
                            self.carry_frame(
                                run,
                                (&frame.name, FrameSource::FrameList),
                                value,
                                (at, here),
                            );
                        }
                        FrameMacros::Vanilla { names, full } => {
                            if names.len() < LIMIT_QCC_MAX_FRAMES {
                                names.push(frame.name.clone());
                            } else if !*full {
                                *full = true;
                                run.report(Code::E0504, "too many frames", at);
                            }
                        }
                    }
                }
                return;
            }
            TokenKind::FrameCommand(command) => {
                let command = command.clone();
                self.frame_command(run, &command, (tok.span, FrameFile::of(&tok)));
                return;
            }
            TokenKind::FrameRef(word) => {
                let value = match &run.frames {
                    FrameMacros::Fteqcc { .. } => {
                        self.expand_frame(run, word, (tok.span, FrameFile::of(&tok)))
                    }
                    FrameMacros::Vanilla { names, .. } => {
                        let index = names.iter().position(|f| f == word);
                        index.map(|i| i32::try_from(i).unwrap_or(i32::MAX))
                    }
                };
                if let Some(value) = value {
                    tok.kind = TokenKind::Float(frame_float(value));
                } else {
                    run.report(
                        Code::E0106,
                        format!("Unknown frame macro ${word}"),
                        tok.span,
                    );
                }
            }
            TokenKind::Name(_)
            | TokenKind::Float(_)
            | TokenKind::Vector(_)
            | TokenKind::String(_)
            | TokenKind::Punct(_) => {}
        }
        // FTEF-14.32, FTEF-14.43: under FTEQCC a token from a file keeps the name and line its
        // messages give.
        if self.dialect.has_fteqcc_extensions() && tok.expansion.is_none() {
            let at = tok.span.span.start;
            let name = Self::fte_file_name(run).to_vec();
            let line = i64::from(self.fte_line(run, tok.span.file, at));
            let delta = line.saturating_sub(i64::from(self.line(tok.span.file, at)));
            if run
                .out
                .places
                .last()
                .is_none_or(|(_, known, by)| *known != name || *by != delta)
            {
                run.out.places.push((run.out.tokens.len(), name, delta));
            }
        }
        run.out.tokens.push(tok);
    }
}
