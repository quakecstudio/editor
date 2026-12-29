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

mod arguments;
mod builtin;
mod chunk;
mod define;
mod gmqcc;
mod text;
mod word;
mod write;

use crate::fte_macro::arguments::Call;
use crate::fte_macro::arguments::Use;
use arguments::{CallError, Refused};
pub(crate) use builtin::builtin_text;
pub(crate) use chunk::{ChunkReader, macro_string_spelling};
pub(crate) use define::{Splices, read_define};
use gmqcc::plain_params;
use text::NO_TEXT;
pub(crate) use text::{Reading, Text};
pub(crate) use word::ends_word;
use write::{Variadics, Writer};

use crate::fte_print::MessageStyle;
use crate::fte_tables::FteFlag;
use std::rc::Rc;

use qc_lexer::{Code, Dialect, Span, TokenKind};

use crate::macros::Macro;
use crate::output::Expansion;
use crate::run::{FTE_MAX_EXPANDED_TOKENS, FTE_MAX_OPEN_CHUNKS, Item, Place, Run};
use crate::token_stream::TokenStream;
use crate::{ExpansionId, FileSpan, Loader, Preprocessor};

impl<L: Loader> Preprocessor<L> {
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
        let written = self.write_use(run, (&name, &mac), &use_, item.tok.expansion);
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

    /// The text of the use `use_` of the macro `name`, which stands in the expansion `parent`,
    /// or `None` when it is past the bound.
    fn write_use(
        &mut self,
        run: &mut Run,
        (name, mac): (&str, &Macro),
        use_: &Use,
        parent: Option<ExpansionId>,
    ) -> Option<Rc<Text>> {
        let Some(call) = use_.call.as_ref().filter(|_| mac.params.is_some()) else {
            // An object-like macro's chunk is its stored text, shared, not copied.
            let text = mac.text().map_or_else(Rc::default, Rc::clone);
            let limit = FTE_MAX_EXPANDED_TOKENS.saturating_sub(run.expanded.tokens);
            return (text.bytes.len() <= limit).then_some(text);
        };
        let file = Self::fte_file_name(run).to_vec();
        let line = use_.argument_line;
        let expanded = self.expanded_arguments(run, (name, mac), call, (use_.span, parent));
        // Taken once GMQCC's arguments are expanded, which needs the preprocessor whole.
        let builtin = |word: &[u8]| self.builtin_text(word, line, &file);
        // What the expansions inside the arguments wrote counts against the bound too.
        let limit = FTE_MAX_EXPANDED_TOKENS.saturating_sub(run.expanded.tokens);
        let writer = Writer {
            body: mac.text().map_or(&NO_TEXT, |text| text),
            params: mac.params.as_deref().unwrap_or_default(),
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

    /// GMQ-21.6: under GMQCC, each argument of `call` as it expands alone, when the parameter that
    /// takes it stands beside no `#` or `##`; another is as it is written. None under FTEQCC.
    fn expanded_arguments(
        &mut self,
        run: &mut Run,
        (name, mac): (&str, &Macro),
        call: &Call,
        (at, parent): (FileSpan, Option<ExpansionId>),
    ) -> Vec<Text> {
        if self.dialect != Dialect::Gmqcc {
            return Vec::new();
        }
        let body = mac.text().map_or(&NO_TEXT, |text| text);
        let plain = plain_params(body.bytes(), mac.params.as_deref().unwrap_or_default());
        call.args
            .iter()
            .enumerate()
            .map(|(i, arg)| {
                let expands =
                    plain.get(i).copied().unwrap_or(false) && self.names_a_macro(arg.bytes());
                if expands {
                    self.pre_expand(run, arg, (name, at), (mac, parent))
                } else {
                    arg.clone()
                }
            })
            .collect()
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
