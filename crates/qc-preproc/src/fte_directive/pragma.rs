// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_Precompiler
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_WarningForName

//! `#pragma`: what each one changes.

use qc_lexer::{Code, Pragma as PragmaName};
use qc_progs::OpcodeTarget;

use super::lossy;
use super::read::Pragma;
use super::scan::{EOF_IN_COMMENT, WhiteStop, byte_at};
use super::state::{Bytes, Resume};
use crate::compiler_flags::{FlagEdit, PragmaDefault};
use crate::forced_crc::ForcedCrc;
use crate::frame_rate::FrameRate;
use crate::fte_keywords::KeywordEdit;
use crate::fte_tables::FteFlag;
use crate::run::Run;
use crate::{FileSpan, Loader, Preprocessor, WarningSettings, cond, fte_pragma};

impl<L: Loader> Preprocessor<L> {
    /// The rest of the text from `from`, which `#pragma DONT_COMPILE_THIS_FILE` passes over a
    /// byte at a time after white space read as `QCC_PR_LexWhitespace(false)` reads it, which
    /// runs the directives at the starts of its lines (FTEF-14.70).
    fn fte_dont_compile(&mut self, run: &mut Run, bytes: &Bytes, from: usize) -> Resume {
        let mut at = from;
        loop {
            let next = match self.fte_whitespace(run, bytes, at) {
                Ok(next) => next,
                Err(WhiteStop::Ended) => return Resume::End,
                // FTEF-14.67.
                Err(WhiteStop::Unclosed(open)) => {
                    let span = bytes.reading().place(open..open.saturating_add(2));
                    run.report(Code::E0501, EOF_IN_COMMENT, span);
                    return Resume::End;
                }
            };
            if byte_at(bytes.bytes(), next).is_none() {
                return Resume::End;
            }
            at = next.saturating_add(1);
        }
    }

    /// `#pragma` (FTEF-14.43, FTEF-14.70), whose `#` is at `hash` and whose line ends at `end`
    /// in `bytes`: `DONT_COMPILE_THIS_FILE`, `once`, `file`, `line`, `includedir`, `noref`,
    /// `nosave`, `defaultstatic`, `autoproto`, `flag`, `keyword`, `TARGET` and `warning` change
    /// what is read; the others change only the build.
    pub(super) fn fte_pragma(
        &mut self,
        run: &mut Run,
        bytes: &Bytes,
        hash: usize,
        pragma: &Pragma,
        end: usize,
    ) -> Resume {
        let message = pragma.message.as_slice();
        let at = bytes.reading().place(hash..end.max(hash.saturating_add(1)));
        let Some(known) = PragmaName::from_word(&pragma.name) else {
            let name = lossy(&pragma.name);
            run.report(Code::W0113, format!("Unknown pragma '{name}'"), at);
            return Resume::At(end);
        };
        if let Some(default) = PragmaDefault::of_pragma(known) {
            // FTEF-12.6, FTEF-21.14: `defaultnoref = !!atoi(msg);`, and so `defaultnosave` and
            // `defaultstatic`.
            let on = cond::fte_atoi(message) != 0;
            self.fte.flags.set_default(default, on);
            run.out
                .flags
                .push((run.out.tokens.len(), FlagEdit::of_default(default, on)));
            return Resume::At(end);
        }
        match known {
            PragmaName::DontCompileThisFile => return self.fte_dont_compile(run, bytes, end),
            PragmaName::Once => {
                let marked = self.pragma_base(run, bytes);
                let marked = self.once_name(marked);
                self.fte.once.push(marked);
            }
            PragmaName::File if !self.fte.flags.no_file_line() => {
                Self::pragma_file(run, bytes, pragma.file_name());
            }
            PragmaName::Line if !self.fte.flags.no_file_line() => {
                Self::pragma_line(run, bytes, end.saturating_add(1), pragma.line());
            }
            PragmaName::IncludeDir => {
                let base = self.pragma_base(run, bytes);
                let dir = pragma.include_dir(&base);
                if let Some(warning) = self.fte.add_include_dir(&dir) {
                    run.report(Code::W0117, warning, at);
                }
            }
            PragmaName::ForceCrc => {
                // FTEF-12.5: `ForcedCRC = atoi(msg);`
                let crc = ForcedCrc::new(cond::fte_atoi(message));
                run.out.forced_crcs.push((run.out.tokens.len(), crc));
            }
            PragmaName::Autoproto => {
                // FTEF-12.18: `autoprototype = *msg?!!atoi(msg):true;`
                let on = message.is_empty() || cond::fte_atoi(message) != 0;
                let index = run.out.tokens.len();
                run.out.autoproto.push((index, on, at));
            }
            PragmaName::Keyword | PragmaName::Flag => self.pragma_flag(run, message, at),
            PragmaName::Optimise | PragmaName::Optimize => {
                let warnings = fte_pragma::optimise_warnings(&pragma.name, message);
                run.report_each(Code::W0113, warnings, at);
            }
            PragmaName::Opcode => self.pragma_opcode(run, message, at),
            PragmaName::Target => self.fte_target(run, message, at),
            // FTEF-14.88: `qcc_framerate = atof(msg); if (qcc_framerate < 0) qcc_framerate = 0;`.
            PragmaName::Framerate => {
                self.fte.frame_rate = FrameRate::of_pragma(message);
                run.out
                    .frame_rates
                    .push((run.out.tokens.len(), self.fte.frame_rate));
            }
            PragmaName::Warning => {
                let (settings, warnings) = self.fte.warnings.after_pragma(message);
                for (text, now) in warnings {
                    run.report_under(Some(&now), Code::W0113, text, at);
                }
                self.set_warnings(run, bytes, end, settings);
            }
            // Known, and read for nothing this profile keeps, or the `file` and `line` pragmas
            // under `nofilelinepragmas` (FTEF-12.11).
            PragmaName::File
            | PragmaName::Line
            | PragmaName::Noref
            | PragmaName::Nosave
            | PragmaName::DefaultStatic
            | PragmaName::Copyright
            | PragmaName::Compress
            | PragmaName::Wrasm
            | PragmaName::SourceFile
            | PragmaName::ProgsSrc
            | PragmaName::ProgsDat => {}
        }
        Resume::At(end)
    }

    /// `#pragma file`: the file or the chunk being read is named `name` from here.
    fn pragma_file(run: &mut Run, bytes: &Bytes, name: Vec<u8>) {
        match bytes {
            Bytes::File(file, _) => {
                if let Some(cursor) = run.cursors.iter_mut().rev().find(|c| c.file == *file) {
                    cursor.name = name;
                }
            }
            Bytes::Chunk(..) => {
                if let Some(chunk) = run.chunk_mut() {
                    chunk.rename(name);
                }
            }
        }
    }

    /// `#pragma line`: the line that starts at `from` in the text being read is numbered `line`.
    fn pragma_line(run: &mut Run, bytes: &Bytes, from: usize, line: i32) {
        match bytes {
            Bytes::File(file, _) => {
                if let Some(cursor) = run.cursors.iter_mut().rev().find(|c| c.file == *file) {
                    cursor.line_base = Some((from, line));
                }
            }
            Bytes::Chunk(..) => {
                if let Some(chunk) = run.chunk_mut() {
                    chunk.renumber(from, line);
                }
            }
        }
    }

    /// `#pragma flag` or `#pragma keyword` with the operands `message`: the flags and keywords it
    /// turns on or off.
    fn pragma_flag(&mut self, run: &mut Run, message: &[u8], at: FileSpan) {
        let (warnings, set) = self.fte.flags.apply_pragma(message);
        run.report_each(Code::W0113, warnings, at);
        // FTEF-21.1: the flags it names, which an `extern "C"` block may have changed
        // since.
        let edit = FlagEdit::of_flags(&set, self.fte.flags.compiler_flags());
        if !edit.is_empty() {
            run.out.flags.push((run.out.tokens.len(), edit));
        }
        // FTEF-20.17: the keywords it names, which a definition may have turned off since.
        let edit = KeywordEdit::of_flags(&set, self.fte.keywords());
        if !edit.is_empty() {
            run.out.keywords.push((run.out.tokens.len(), edit));
        }
    }

    /// `#pragma opcode` with the operands `message`: the opcodes the target has or has not.
    fn pragma_opcode(&mut self, run: &mut Run, message: &[u8], at: FileSpan) {
        let (edits, warnings) = fte_pragma::opcode_pragma(message);
        run.report_each(Code::W0113, warnings, at);
        // FTEF-25.3: `pr_opcodes[f].flags |= OPF_VALID` or `&= ~OPF_VALID`, in order.
        if !edits.is_empty() {
            for (op, on) in edits {
                if on {
                    self.fte.opcodes.enable(op);
                } else {
                    self.fte.opcodes.disable(op);
                }
            }
            run.out
                .targets
                .push((run.out.tokens.len(), self.fte.opcodes));
        }
    }

    /// `#pragma TARGET` (FTEF-20.4, FTEF-25.1): the target `message` names, with its warnings at
    /// `at`, and what it changes from here on.
    fn fte_target(&mut self, run: &mut Run, message: &[u8], at: FileSpan) {
        let (target, warnings) = fte_pragma::target_warnings(message);
        for warning in warnings {
            run.report(Code::W0117, warning, at);
        }
        // FTEF-20.4: `QCC_OPCodeSetTargetName` sets `qcc_targetformat`, which a definition
        // named `float` reads.
        if let Some((target, revision)) = target {
            // FTEF-25.1: `QCC_OPCodeSetTarget` makes every opcode valid or not again.
            self.fte.opcodes = OpcodeTarget::new(target, revision);
            run.out
                .targets
                .push((run.out.tokens.len(), self.fte.opcodes));
            let was = self.fte.target.keeps_float();
            self.fte.target = target;
            if target.keeps_float() != was {
                let edit = KeywordEdit::hexen2_target(target.keeps_float());
                run.out.keywords.push((run.out.tokens.len(), edit));
            }
            // FTEF-22.4: `QCC_OPCodeSetTarget` sets `flag_undefwordsize` by the format,
            // which the casts read.
            // FTEF-21.36: and `flag_pointerrelocs` by the format and revision.
            self.fte
                .flags
                .set(FteFlag::Undefwordsize, target.undefined_word_size());
            self.fte
                .flags
                .set(FteFlag::Pointerrelocs, self.fte.opcodes.pointer_relocs());
            let edit = FlagEdit::of_flags(
                &[FteFlag::Undefwordsize, FteFlag::Pointerrelocs],
                self.fte.flags.compiler_flags(),
            );
            run.out.flags.push((run.out.tokens.len(), edit));
        }
    }

    /// Makes `settings` FTEQCC's warning settings from the end `end` of a `#pragma warning` in
    /// `bytes` on (FTEF-14.63): for the rest of the module, for the warnings of the files being
    /// read from where each reads on, and for the tokens the parser reads after it.
    fn set_warnings(
        &mut self,
        run: &mut Run,
        bytes: &Bytes,
        end: usize,
        settings: WarningSettings,
    ) {
        self.fte.warnings = settings;
        run.warnings = Some(settings);
        let index = run.out.tokens.len();
        run.out.warnings.push((index, settings));
        let holding = match bytes {
            Bytes::File(file, _) => Some(*file),
            Bytes::Chunk(..) => None,
        };
        let innermost = run.cursors.len().saturating_sub(1);
        for (at, cursor) in run.cursors.iter_mut().enumerate() {
            let from = if at == innermost && holding == Some(cursor.file) {
                end
            } else {
                cursor.stream.read_offset()
            };
            cursor.warnings.push((from, settings));
        }
    }
}
