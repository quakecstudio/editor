// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_Precompiler, QCC_PR_SkipToEndOfLine, QCC_PR_FalsePreProcessorIf, QCC_FindBestInclude, QCC_JoinPaths, QCC_PR_AddIncludePath, QCC_PR_CloseProcessor, QCC_PR_NewLine, QCC_PR_LexWhitespace, QCC_PR_SimpleGetToken, QCC_PR_SimpleGetString, QCC_PR_LexInteger, QCC_PR_DefineName, QCC_PR_UndefineName
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_cmdlib.c, QCC_COM_Parse
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_SetDefaultProperties, QCC_WarningForName

//! FTEQCC's directives (`docs/spec/dialect-fteqcc.md` FTEF-14.33 to FTEF-14.96), ported from
//! FTEQCC's behaviour under ADR-0017's clean-port policy. FTEQCC reads a directive as bytes:
//! `QCC_PR_NewLine` runs `QCC_PR_Precompiler` at the first byte after the spaces and tabs that
//! follow each line ending its white-space reader passes, which matches a directive's name by
//! its first bytes and reads the rest of the line as that directive does, ending it with
//! `QCC_PR_SkipToEndOfLine`. [`read`] and the functions it calls read a directive, which needs
//! no state; `Preprocessor::fte_directive` runs it, wherever FTEQCC meets a directive: at a line
//! of a file or of a macro's expansion, among a use's arguments, in an `#includelist` and in
//! the text `#pragma DONT_COMPILE_THIS_FILE` passes over. The FTEQCC function each function
//! follows is named in its rustdoc.

mod graph;
mod load;

pub(crate) mod conditional;
mod files;
pub(crate) mod paths;
mod pragma;
pub(crate) mod read;
pub(crate) mod scan;
mod state;
mod word;

pub(crate) use conditional::condition;
pub use paths::{include_dir_name, join_paths, pragma_include_dir};
pub(crate) use read::{Definer, Directive, IfTest, read};
pub(crate) use scan::{
    Gap, Junk, TextStart, WhiteStop, byte_at, skip_blanks, skip_to_end_of_line, starts_line,
    whitespace,
};
pub(crate) use state::{Bytes, FteState, Position, Resume};
pub use word::com_parse;
pub(crate) use word::{Fault, WORD_TOO_LONG, simple_get_token, too_long};

pub use graph::{FileStart, FteEvent, FteFileReader, Lists, ModuleState};
pub(crate) use load::first_nul;
#[cfg(test)]
pub(crate) use load::qcc_load_file;
pub use load::{qcc_cached_text, qcc_load_as, qcc_load_in_place, skip_script_line};

use crate::fte_print::MessageStyle;
use std::rc::Rc;

use qc_lexer::{Code, Dialect, Span};

use crate::compiler_flags::PragmaDefault;
use crate::fte_tables::FteFlag;
use crate::macros::{Body, Macro, Undef, Variadic};
use crate::run::Run;
use crate::{ChunkReader, FileId, FileSpan, Loader, Preprocessor};

/// The longest name `QCC_PR_DefineName` defines: `MAXCONSTANTNAMELENGTH` in FTEQCC's `qcc.h`,
/// `#define MAXCONSTANTNAMELENGTH 64`, and `if (strlen(name) >= MAXCONSTANTNAMELENGTH ||
/// !*name)` refuses one of 64 bytes or more (FTEF-14.42).
pub(crate) const FTE_MAX_MACRO_NAME: usize = 63;

/// The most directives one inside another's reading this profile runs: a deliberate divergence,
/// as FTEQCC's recursion has no bound (FTEF-14.96).
const FTE_MAX_NESTED_DIRECTIVES: usize = 64;

impl<L: Loader> Preprocessor<L> {
    /// `QCC_SetDefaultProperties`'s part in the directives (FTEF-14.48): no include directory,
    /// no `#pragma once` mark and F303 an error (`QCC_PR_CloseProcessor`,
    /// `qccwarningaction[WARN_EVILPREPROCESSOR] = WA_ERROR;`), the count of open sides kept, and
    /// `FTEQCC` and `__FTEQCC__` defined with empty bodies (`QCC_PR_DefineName("FTEQCC",
    /// NULL);`), which have no place in a file, so their definition is at no file's byte. Then
    /// `QCC_PR_CommandLinePrecompilerOptions` adds the module's include directories, its `-I`
    /// options, with `QCC_PR_AddIncludePath` (FTEF-14.49). Under GMQCC, whose `ftepp_create`
    /// defines neither, as the C preprocessor Xonotic is read with does not, the two are not
    /// defined (PRJ-5.15).
    pub(crate) fn fte_default_properties(&mut self) {
        // `QCC_SetDefaultProperties` sets no compiler flag: `QCC_main` set them once, before the
        // first pass, so a `#pragma flag` holds into the second (FTEF-12.11).
        // FTEF-14.72: then `QCC_PR_CommandLinePrecompilerOptions` reads the command line again.
        let defaults = FteState::default();
        // FTEF-21.4: `QCC_PrioritiseOpcodes` runs once, before the first pass, so the priorities
        // a pragma set hold into the second too.
        let priorities = self.fte.flags.priorities();
        // FTEF-21.14: `defaultstatic = 0;`, while `defaultnoref` and `defaultnosave` hold.
        self.fte.flags.set_default(PragmaDefault::Static, false);
        // FTEF-22.4: its `QCC_OPCodeSetTarget` of the standard target clears
        // `flag_undefwordsize` before the command line is read.
        self.fte.flags.set(FteFlag::Undefwordsize, false);
        self.fte.flags.set(FteFlag::Pointerrelocs, false);
        self.fte = FteState {
            ifs: self.fte.ifs,
            warnings: self.command_line.warnings(defaults.warnings),
            flags: self
                .command_line
                .flags(self.fte.flags)
                .with_priorities(priorities),
            target: self.command_line.target(),
            frame_rate: self.command_line.frame_rate(),
            ..defaults
        };
        // FTEF-14.91: FTEQCC prints a `-I` option's warning against no file, "cmdline".
        for dir in &self.command_line_dirs {
            let _ = self.fte.add_include_dir(dir);
        }
        let names: &[&str] = match self.dialect {
            Dialect::Fteqcc => &["FTEQCC", "__FTEQCC__"],
            Dialect::Gmqcc | Dialect::Vanilla => &[],
        };
        for &name in names {
            let mac = Macro {
                params: None,
                variadic: Variadic::No,
                body: Body::Text(Rc::default()),
                file: FileId::new(u32::MAX),
                name_span: Span::new(0, 0),
                evil: false,
                spelled: None,
            };
            self.macros.insert_builtin(name, Rc::new(mac));
            self.macros_changed();
        }
    }

    /// FTEQCC's `pr_source_line` at `at` in the file `file` (FTEF-14.43): the line it is on, or
    /// as the last `#pragma line` before it in the file numbers it.
    pub(crate) fn fte_line(&self, run: &Run, file: FileId, at: usize) -> i32 {
        let line = |at: usize| self.line(file, at);
        let base = run
            .cursors
            .iter()
            .rev()
            .find(|c| c.file == file)
            .and_then(|c| c.line_base);
        // A file's base is set as its reading passes the pragma, and no offset before it is
        // asked for after that: tokens are read in order, and a use whose scan ran a directive
        // is refused with reading going on after its arguments, none read again (FTEF-14.45).
        match base {
            Some((from, value)) => value.wrapping_add_unsigned(line(at).saturating_sub(line(from))),
            None => i32::try_from(line(at)).unwrap_or(i32::MAX),
        }
    }

    /// `s_filen` as `__FILE__` writes it (FTEF-14.74): the name the innermost `#pragma file`
    /// of an open chunk gave, or else the name of the file being read.
    pub(crate) fn fte_file_name(run: &Run) -> &[u8] {
        run.chunks()
            .iter()
            .rev()
            .find_map(ChunkReader::file_name)
            .or_else(|| run.cursors.last().map(|c| c.name.as_slice()))
            .unwrap_or_default()
    }

    /// `QCC_PR_LexWhitespace(false)` from `at` in `bytes` (FTEF-14.45): the offset of the first
    /// byte that is no white space and in no comment, running each directive at a line's start
    /// on the way; [`WhiteStop`] when one ends the text or the text ends in a comment
    /// (FTEF-14.67), which the caller reports.
    pub(crate) fn fte_whitespace(
        &mut self,
        run: &mut Run,
        bytes: &Bytes,
        mut at: usize,
    ) -> Result<usize, WhiteStop> {
        loop {
            match whitespace(bytes.bytes(), at) {
                Gap::Text(at) => return Ok(at),
                Gap::Unclosed(open) => return Err(WhiteStop::Unclosed(open)),
                Gap::LineStart(hash) => {
                    match self.fte_directive(run, bytes, hash, Position::Nested) {
                        Some(Resume::At(end)) => at = end,
                        Some(Resume::End) => return Err(WhiteStop::Ended),
                        None => return Ok(hash),
                    }
                }
            }
        }
    }

    /// `QCC_PR_Precompiler` at the `#` at `hash` in `bytes`, met at `position` (FTEF-14.52 to
    /// FTEF-14.96): runs the directive and says where reading goes on, or `None` when the `#`
    /// starts no directive and is read as code.
    pub(crate) fn fte_directive(
        &mut self,
        run: &mut Run,
        bytes: &Bytes,
        hash: usize,
        position: Position,
    ) -> Option<Resume> {
        let directive = read(bytes.bytes(), hash)?;
        if position == Position::Line {
            return Some(self.fte_run(run, bytes, hash, directive, position));
        }
        run.directives_run = run.directives_run.wrapping_add(1);
        if run.nested_directives >= FTE_MAX_NESTED_DIRECTIVES {
            let at = bytes.reading().place(hash..hash.saturating_add(1));
            run.report(Code::E0121, "directives nested too deeply", at);
            return Some(Resume::End);
        }
        run.nested_directives = run.nested_directives.saturating_add(1);
        let resume = self.fte_run(run, bytes, hash, directive, position);
        run.nested_directives = run.nested_directives.saturating_sub(1);
        Some(resume)
    }

    /// FTEF-21.44: `#message`'s `externs->Printf ("%s:%i: #message: %s\n", s_filen,
    /// pr_source_line, msg);`, or `"%s(%i) : ..."` under `msvcstyle`, for the directive at
    /// `place`.
    fn print_message(&self, run: &mut Run, place: FileSpan, message: &[u8]) {
        let line = self.fte_line(run, place.file, place.span.start);
        let style = MessageStyle::of(self.fte.flags);
        let mut printed = style.place(Self::fte_file_name(run), i64::from(line));
        printed.extend_from_slice(b" #message: ");
        printed.extend_from_slice(message);
        printed.push(b'\n');
        run.out.printed.push((run.out.tokens.len(), printed));
    }

    /// Runs `directive`, read at the `#` at `hash` in `bytes`.
    fn fte_run(
        &mut self,
        run: &mut Run,
        bytes: &Bytes,
        hash: usize,
        directive: Directive,
        position: Position,
    ) -> Resume {
        let text = bytes.bytes();
        let reading = bytes.reading();
        let at = |end: usize| reading.place(hash..end.max(hash.saturating_add(1)));
        match directive {
            Directive::Hanging(end) => {
                run.report(Code::E0121, "Hanging # with no directive", at(end.at));
                Resume::At(end.at)
            }
            // FTEF-14.66: `QCC_Error` stops the compile, so nothing more of the text is read.
            Directive::Fatal { fault, at: stop } => {
                run.report(Code::E0121, fault.message(), at(stop));
                Resume::End
            }
            Directive::Define { definer, word_end } => {
                match self.fte_define(run, bytes, (hash, word_end), definer) {
                    Ok(stop) => {
                        let end = skip_to_end_of_line(text, stop, Junk::Checked);
                        end.resume(run, &reading, hash)
                    }
                    // FTEQCC's compile stops at the error, so the line's rest is no error too.
                    Err(stop) => Resume::At(skip_to_end_of_line(text, stop, Junk::Ignored).at),
                }
            }
            Directive::Undef { name, end } => {
                let name = lossy(text.get(name).unwrap_or_default());
                self.fte_undef(run, &name, at(end.at));
                end.resume(run, &reading, hash)
            }
            Directive::If { test, name, end } => self.fte_if(run, bytes, hash, (test, name, end)),
            Directive::NotIf { word } => {
                // FTEF-14.57: FTEQCC names its last `QCC_COM_Parse` word; this profile the word.
                let name = lossy(text.get(word.clone()).unwrap_or_default());
                run.report(
                    Code::W0113,
                    format!("Unknown pragma '{name}'"),
                    at(word.end),
                );
                Resume::At(word.end)
            }
            Directive::Else { end } => self.fte_else(run, bytes, hash, end),
            Directive::Endif { end } => {
                let resume = end.resume(run, &reading, hash);
                if self.fte.ifs == 0 {
                    run.report(Code::E0109, "unmatched #endif", at(end.at));
                }
                self.fte.ifs = self.fte.ifs.saturating_sub(1);
                resume
            }
            Directive::Eof => Resume::End,
            Directive::Error { message, end } => {
                let message = format!("#Error: {}", lossy(&message));
                run.report(Code::E0118, message, at(end.at));
                Resume::At(end.at)
            }
            Directive::Warning { message, end } => {
                let message = format!("#warning: {}", lossy(&message));
                run.report(Code::W0103, message, at(end.at));
                Resume::At(end.at)
            }
            Directive::Build { message, end } => {
                if let Some(message) = message {
                    self.print_message(run, at(hash), &message);
                }
                end.resume(run, &reading, hash)
            }
            Directive::Output { end, .. } => end.resume(run, &reading, hash),
            Directive::ForceCrc { crc, end } => {
                // `ForcedCRC = QCC_PR_LexInteger();`
                run.out.forced_crcs.push((run.out.tokens.len(), crc));
                end.resume(run, &reading, hash)
            }
            Directive::Merge { name, end } => match self.merge(run, name, at(end.at)) {
                Some(()) => end.resume(run, &reading, hash),
                None => Resume::End,
            },
            Directive::DataFile { name, end } => match self.data_file(run, name, at(end.at)) {
                Some(()) => end.resume(run, &reading, hash),
                None => Resume::End,
            },
            Directive::Pack { end, too_many } => {
                if let Some(number) = too_many {
                    // QCD-8.14, QCD-1.6: at the number's own text, not the whole line, so this
                    // error and any "unexpected tokens at end of line" for the line's junk keep
                    // distinct spans.
                    let message = "No more than 5 packs are allowed";
                    run.report(Code::E0121, message, reading.place(number));
                }
                end.resume(run, &reading, hash)
            }
            Directive::Package { end } => {
                end.report_junk(run, &reading, hash);
                Resume::End
            }
            Directive::IncludeList { end } => {
                end.report_junk(run, &reading, hash);
                self.fte_include_list(run, bytes, hash, (end.at, position))
            }
            Directive::Include { name, end } => {
                self.fte_include_line(run, bytes, hash, (name, end), position)
            }
            Directive::Pragma { pragma, end } => self.fte_pragma(run, bytes, hash, &pragma, end),
        }
    }

    /// `#undef` of `name`, whose line is `at`.
    fn fte_undef(&mut self, run: &mut Run, name: &str, at: FileSpan) {
        // FTEF-14.57: `QCC_PR_ParseWarning(WARN_UNDEFNOTDEFINED, "Precompiler constant %s
        // was not defined", name);`
        match self.macros.remove(name) {
            Undef::Removed => self.macros_changed(),
            Undef::Kept => {}
            Undef::Absent => {
                let message = format!("Precompiler constant {name} was not defined");
                run.report(Code::W0114, message, at);
            }
        }
    }
}

/// `bytes` as text, each byte that is no UTF-8 replaced.
fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}
