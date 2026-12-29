// SPDX-License-Identifier: GPL-3.0-or-later

//! Frame macros: the names `$frame` lines give, and the numbers they stand for (QC-8).

use qc_lexer::{Code, Dialect, FrameCommand};

use super::output::{ExpansionId, PpToken};
use super::run::Run;
use super::source::{FileId, FileSpan, Loader};
use super::{Preprocessor, cond};

/// Most frames one source file may define.
///
/// `LIMIT_QCC_MAX_FRAMES` in `docs/spec/limits.md`, from `MAX_FRAMES` in `qcc/pr_lex.c`. More
/// is an error (QC-27.5).
pub const LIMIT_QCC_MAX_FRAMES: usize = 256;

/// Most frame macros an FTEQCC program may define, over all its files.
///
/// `MAX_FRAMES` in FTEQCC's `qcc_pr_lex.c`, `#define MAX_FRAMES 8192`: defining the last
/// one is "Too many frame macros defined" (FTEF-18.17).
pub(crate) const FTE_MAX_FRAMES: usize = 8192;

/// The longest frame macro name FTEQCC keeps: its `pr_framemacro[].name` is `char name[64]`,
/// and `QCC_PR_MacroFrame` reports a name `if (strlen(name)+1 > sizeof(pr_framemacro[0].name))`
/// (FTEF-18.29).
const FTE_MAX_FRAME_NAME: usize = 63;

/// The frame macros of the file being preprocessed, as its dialect keeps them, chosen once.
#[derive(Debug)]
pub(super) enum FrameMacros {
    /// `qcc`'s: the file's `$frame` names, each numbered by its place (QC-8.2), and whether
    /// "too many frames" was reported.
    Vanilla { names: Vec<String>, full: bool },
    /// FTEQCC's: the number the next frame name gets, `pr_macrovalue`, 0 at the start of each
    /// file (FTEF-18.17); the macros themselves are the module's
    /// ([`Preprocessor::carried_frames`], FTE-22.4).
    Fteqcc { next: i32 },
}

impl Default for FrameMacros {
    fn default() -> Self {
        Self::Vanilla {
            names: Vec::new(),
            full: false,
        }
    }
}

impl FrameMacros {
    /// The frame macros a file starts with in `dialect`.
    pub(super) fn for_dialect(dialect: Dialect) -> Self {
        if dialect.has_fteqcc_extensions() {
            Self::Fteqcc { next: 0 }
        } else {
            Self::default()
        }
    }

    /// FTEQCC's `pr_macrovalue`; 0 under the vanilla dialect, which has none.
    pub(super) const fn next(&self) -> i32 {
        match self {
            Self::Fteqcc { next } => *next,
            Self::Vanilla { .. } => 0,
        }
    }

    /// Sets FTEQCC's `pr_macrovalue`; nothing under the vanilla dialect.
    fn set_next(&mut self, value: i32) {
        if let Self::Fteqcc { next } = self {
            *next = value;
        }
    }
}

/// What FTEQCC's `s_filen` is while a frame macro is defined or used: one reading of a source
/// file, a new one for each compiled file and each `#include` of a file, or one macro
/// expansion, which `QCC_PR_IncludeChunkEx` gives a name of its own (FTEF-18.29).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FrameFile {
    file: FileId,
    expansion: Option<ExpansionId>,
}

impl FrameFile {
    pub(super) const fn of(token: &PpToken) -> Self {
        Self {
            file: token.span.file,
            expansion: token.expansion,
        }
    }
}

/// What defines an FTEQCC frame macro (FTEF-18.29): a name of a `$frame` list, or the
/// `$modelname` that a later one ends, which `QCC_PR_MacroFrame` is called for with `force`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FrameSource {
    /// A `$frame` or `$framesave` name.
    FrameList,
    /// The name of the `$modelname` before.
    ModelName,
}

/// A frame macro FTEQCC keeps from file to file (FTE-22.4): its value and the reading of a
/// file that last defined it.
#[derive(Debug)]
pub(super) struct CarriedFrame {
    value: i32,
    file: FrameFile,
    /// Where it stands in FTEQCC's `pr_framemacro` table, which is searched from the last.
    order: usize,
}

/// Where an FTEQCC frame macro is defined or used: the span to report at and the reading of a
/// file it is in.
type Here = (FileSpan, FrameFile);

impl<L: Loader> Preprocessor<L> {
    /// Records an FTEQCC frame macro (FTE-22.4), as `QCC_PR_MacroFrame` does: a name another
    /// reading of a file defined takes the new value, and a name this one already defined
    /// keeps its first value (QC-8.7) with the warning "Duplicate macro defined (NAME). Rename
    /// it." unless it is a `$modelname`'s, which FTEQCC passes with `force` (FTEF-18.29). A new
    /// name of more than 63 bytes is the error "Name for frame macro NAME is too long" and is
    /// not defined (FTEF-18.29); a new name past `FTE_MAX_FRAMES` is an error (FTEF-18.17).
    pub(super) fn carry_frame(
        &mut self,
        run: &mut Run,
        (name, source): (&str, FrameSource),
        value: i32,
        at: Here,
    ) {
        let (at, here) = at;
        match self.carried_frames.get_mut(name) {
            Some(frame) if frame.file == here && source == FrameSource::FrameList => {
                // `if (pr_framemacro[i].file == s_filen && !force) QCC_PR_ParseWarning(
                // WARN_DUPLICATEMACRO, "Duplicate macro defined (%s). Rename it.", pr_token);`
                run.report(
                    Code::W0106,
                    format!("Duplicate macro defined ({name}). Rename it."),
                    at,
                );
            }
            Some(frame) => {
                frame.value = value;
                frame.file = here;
            }
            None if name.len() > FTE_MAX_FRAME_NAME => {
                // `QCC_PR_ParseWarning(ERR_TOOMANYFRAMEMACROS, "Name for frame macro %s is
                // too long", name);`, an error code, which FTEQCC prints as an error.
                run.report(
                    Code::E0119,
                    format!("Name for frame macro {name} is too long"),
                    at,
                );
            }
            None => {
                let frame = CarriedFrame {
                    value,
                    file: here,
                    order: self.carried_frames.len(),
                };
                self.carried_frames.insert(name.to_owned(), frame);
                // `if (pr_nummacros >= MAX_FRAMES) QCC_PR_ParseError(ERR_TOOMANYFRAMEMACROS,
                // "Too many frame macros defined");`
                if self.carried_frames.len() >= FTE_MAX_FRAMES && !self.frames_full {
                    self.frames_full = true;
                    run.report(Code::E0504, "too many frames", at);
                }
            }
        }
    }

    /// The value of the FTEQCC frame macro `name`, as `QCC_PR_FindMacro` finds it: the macro
    /// of that name, or else the last one defined whose name differs only in case, with the
    /// warning "Case insensitive frame macro (using NAME)" at `at` (FTEF-18.21). A macro
    /// another reading of a file defined is the warning "Stale macro used (NAME, defined in
    /// FILE)" (FTEF-18.29).
    fn find_frame(&self, run: &mut Run, name: &str, at: Here) -> Option<i32> {
        let (at, here) = at;
        let frame = if let Some(frame) = self.carried_frames.get(name) {
            frame
        } else {
            let (found, frame) = self
                .carried_frames
                .iter()
                .filter(|(other, _)| other.eq_ignore_ascii_case(name))
                .max_by_key(|(_, frame)| frame.order)?;
            run.report(
                Code::W0104,
                format!("Case insensitive frame macro (using {found})"),
                at,
            );
            frame
        };
        // `if (pr_framemacro[i].file != s_filen) QCC_PR_ParseWarning(WARN_STALEMACRO,
        // "Stale macro used (%s, defined in %s)", pr_token, pr_framemacro[i].file);`
        if frame.file != here {
            let defined = self
                .sources
                .file(frame.file.file)
                .map_or_default(|f| f.path.display().to_string());
            run.report(
                Code::W0105,
                format!("Stale macro used ({name}, defined in {defined})"),
                at,
            );
        }
        Some(frame.value)
    }

    /// The number the FTEQCC frame macro `name` expands to, as `QCC_PR_ExpandMacro` takes it
    /// for a reference or a `$framerestore`: [`Self::find_frame`]'s value, with its warnings,
    /// when it is 0 or more, and none otherwise, as for a name with no macro (`if (i < 0)
    /// QCC_PR_ParseError (ERR_BADFRAMEMACRO, "Unknown frame macro $%s", pr_token);`,
    /// FTEF-18.30).
    pub(super) fn expand_frame(&self, run: &mut Run, name: &str, at: Here) -> Option<i32> {
        self.find_frame(run, name, at).filter(|value| *value >= 0)
    }

    /// Applies an FTEQCC `$` command to the frame numbering (FTEF-18.16).
    pub(super) fn frame_command(&mut self, run: &mut Run, command: &FrameCommand, at: Here) {
        match command {
            FrameCommand::Flush => run.frames.set_next(0),
            FrameCommand::Reset => {
                self.carried_frames.clear();
                run.frames.set_next(0);
            }
            FrameCommand::Value(word) => {
                // FTEF-14.55: `pr_macrovalue = atoi(pr_token);`, FTEQCC's `int`.
                run.frames.set_next(cond::fte_atoi(word.as_bytes()));
            }
            FrameCommand::Restore(name) => match self.expand_frame(run, name, at) {
                Some(value) => run.frames.set_next(value),
                None => run.report(Code::E0106, format!("Unknown frame macro ${name}"), at.0),
            },
            FrameCommand::ModelName(name) => {
                if !self.model_name.is_empty() {
                    let previous = std::mem::take(&mut self.model_name);
                    self.carry_frame(
                        run,
                        (&previous, FrameSource::ModelName),
                        run.frames.next(),
                        at,
                    );
                }
                // `if (!QC_strlcpy(pr_framemodelname, pr_token, sizeof(pr_framemodelname)))
                // QCC_PR_ParseWarning (WARN_STRINGTOOLONG, "$modelname name too long");`: the
                // name is cut to the 63 bytes `char pr_framemodelname[64]` holds (FTEF-18.29).
                let kept = name.floor_char_boundary(FTE_MAX_FRAME_NAME);
                if kept < name.len() {
                    run.report(Code::W0107, "$modelname name too long", at.0);
                }
                let name = name.get(..kept).unwrap_or_default();
                name.clone_into(&mut self.model_name);
                // `i = QCC_PR_FindMacro(pr_framemodelname); if (i) pr_macrovalue = i;`, where
                // a name with no macro is -1.
                let found = self.find_frame(run, name, at).unwrap_or(-1);
                if found != 0 {
                    run.frames.set_next(found);
                }
            }
        }
    }
}

/// A frame number as the float it expands to: `pr_immediate._float = (float)i;`, the integer
/// rounded to the nearest float.
pub(super) fn frame_float(value: i32) -> f32 {
    qc_lexer::int_to_f32(i64::from(value))
}
