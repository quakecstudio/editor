// SPDX-License-Identifier: GPL-3.0-or-later

//! Preprocessing one file: the files and expansions being read, what was read so far, and the
//! limits it is held to.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use qc_lexer::{Code, Dialect, Span};

use super::cond;
use super::frames::FrameMacros;
use super::fte_directive::{Lists, TextStart};
use super::fte_macro::ChunkReader;
use super::fte_warning::WarningSettings;
use super::hide::{Hide, Live};
use super::output::{Diagnostic, FileOutput, PpToken};
use super::source::{FileId, FileSpan};
use super::token_stream::TokenStream;

/// The most chunks of one macro FTEQCC has open at once, `if (c->inside >= 8)` in
/// `QCC_PR_CheckCompConst` (FTEF-14.17).
pub(super) const FTE_MAX_OPEN_CHUNKS: usize = 8;

/// The most macro expansions the preprocessor makes in one file, under either dialect
/// (FTEF-14.28, QC-9.18).
const FTE_MAX_EXPANSIONS: usize = 1 << 20;

/// The most tokens the preprocessor's macro expansions write in one file, under either dialect
/// (FTEF-14.28, QC-9.18).
pub(super) const FTE_MAX_EXPANDED_TOKENS: usize = 1 << 22;

/// A token and its hide set. It has no `Debug`: a derived one would print the hide set by
/// recursion, one frame per nested expansion (QC-9.17).
#[derive(Clone)]
pub(super) struct Item {
    pub(super) tok: PpToken,
    pub(super) hide: Hide,
    /// Where the token was read, for the text after it (FTEF-14.13, FTEF-14.22).
    pub(super) place: Place,
}

/// Where a token was read: under FTEQCC, the text a macro's name in it reads on in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// A file's text, or under the vanilla dialect anywhere.
    File,
    /// An expansion's chunk, the token ending at this offset in its text.
    Chunk(usize),
    /// A built-in constant's text, a chunk of its own that holds nothing a macro's name in it
    /// could read on in (FTEF-14.17, FTEF-14.74).
    Builtin,
}

/// One file being read: listed in `progs.src` or included.
#[derive(Debug)]
pub(super) struct Cursor {
    pub(super) file: FileId,
    pub(super) path: PathBuf,
    /// Under FTEQCC, the file's name as FTEQCC has it, `s_filen`, which `__FILE__` writes
    /// (FTEF-14.74): as its `progs.src` or `#include` wrote it, or as a `#pragma file` gave it.
    pub(super) name: Vec<u8>,
    /// The file's name as it was read, which no `#pragma file` changes: what a GMQCC
    /// `#include` and `#pragma` in it are joined to (PRJ-5.12).
    pub(super) read_as: Vec<u8>,
    pub(super) stream: TokenStream,
    /// Under the vanilla dialect, the conditionals open (QC-9.6); FTEQCC skips a side at once.
    /// The vanilla conditional blocks open in the file, each with its directive (QC-9.6).
    pub(super) conds: cond::CondStack<Span>,
    pub(super) skipped: Vec<Span>,
    pub(super) skip_start: Option<usize>,
    /// How the file starts, for a directive on its first line (FTEF-14.52).
    pub(super) start: TextStart,
    /// Under FTEQCC, the line a `#pragma line` gave the file's line starting at this offset
    /// (FTEF-14.43).
    pub(super) line_base: Option<(usize, i32)>,
    /// Under FTEQCC, the warning settings from each offset of the file on, the first at 0, so
    /// its lexical warnings are reported as the settings where FTEQCC read them say
    /// (FTEF-14.63).
    pub(super) warnings: Vec<(usize, WarningSettings)>,
}

impl Cursor {
    pub(super) fn taking(&self) -> bool {
        self.conds.taking()
    }
}

/// An `#includelist` whose files are read where it stands (PRJ-6.9).
pub(super) struct OpenList {
    /// How many files are open around the list's own.
    pub(super) depth: usize,
    /// The names not read yet, and where the list has each.
    pub(super) names: VecDeque<(Vec<u8>, FileSpan)>,
    /// The name of the file being compiled around the list, `compilingfile` again after it.
    pub(super) unit: Vec<u8>,
}

/// The state of preprocessing one source file of `progs.src`.
#[derive(Default)]
pub(super) struct Run {
    /// The name of the source file of `progs.src` being preprocessed, as the caller gave it:
    /// FTEQCC's `compilingfile`, which an `#include`d file's name is joined to (FTEF-14.74).
    pub(super) unit: Vec<u8>,
    /// Where the files of an `#includelist` are read.
    pub(super) lists: Lists,
    /// The `#includelist`s whose files are being read in place, innermost last.
    pub(super) open_lists: Vec<OpenList>,
    pub(super) cursors: Vec<Cursor>,
    pub(super) pending: Vec<Item>,
    /// The file's frame macros, as its dialect keeps them.
    pub(super) frames: FrameMacros,
    /// How the dialect keeps a macro from expanding inside itself, chosen once.
    pub(super) guard: Guard,
    /// The macro expansions this file has made (FTEF-14.28, QC-9.18).
    pub(super) expanded: Expanded,
    /// Under FTEQCC, how many directives are being run inside another reading (FTEF-14.96).
    pub(super) nested_directives: usize,
    /// Under FTEQCC, how many directives have been run inside another reading, so that a
    /// macro use's scan knows whether its arguments ran any (FTEF-14.45).
    pub(super) directives_run: usize,
    /// Under FTEQCC, its warning settings now, which every warning reported goes through
    /// (FTEF-14.63); `None` under the vanilla dialect.
    pub(super) warnings: Option<WarningSettings>,
    /// The code and span of every diagnostic [`Run::report`] and [`Run::report_also`] have
    /// put in `out`, so that a rule broken at one place is reported there once (QCD-1.6,
    /// FTEF-14.79). `E0120`, given at most once a file (`Expanded::report`), is not in it.
    pub(super) reported: HashSet<(Code, FileSpan)>,
    /// The code, as reported, and span of the diagnostic the last report gave, `None` when the
    /// last report gave nothing: a directive's further warning there may follow it (QCD-1.6).
    pub(super) last_report: Option<(Code, FileSpan)>,
    pub(super) out: FileOutput,
}

/// The work a file's macro expansions have done, against the bound of FTEF-14.28 and QC-9.18.
#[derive(Debug, Default)]
pub(super) struct Expanded {
    pub(super) expansions: usize,
    pub(super) tokens: usize,
    /// `E0120` was reported, which happens once a file.
    reported: bool,
}

impl Expanded {
    pub(super) fn over_bound(&self) -> bool {
        self.expansions >= FTE_MAX_EXPANSIONS || self.tokens >= FTE_MAX_EXPANDED_TOKENS
    }

    /// Reports `E0120` at the use `span` (QCD-8.13), the first time in the file.
    pub(super) fn report(&mut self, span: FileSpan, diagnostics: &mut Vec<Diagnostic>) {
        if !std::mem::replace(&mut self.reported, true) {
            diagnostics.push(Diagnostic {
                code: Code::E0120,
                message: "macro expansion too large".to_owned(),
                span,
            });
        }
    }
}

/// How a dialect keeps a macro from expanding inside its own expansion, chosen once from the
/// dialect.
pub(super) enum Guard {
    /// `qcc`'s: each token's hide set, and for each macro name how many live hide-set nodes
    /// name it (QC-9.17).
    HideSets(HashMap<String, Live>),
    /// FTEQCC's: the chunks open where reading stands, outermost first, the expansion being
    /// read and those it was used in, and how many of them each macro has, `c->inside`
    /// (FTEF-14.17).
    Chunks {
        open: Vec<ChunkReader>,
        inside: HashMap<String, usize>,
    },
}

impl Default for Guard {
    fn default() -> Self {
        Self::HideSets(HashMap::new())
    }
}

impl Guard {
    /// The guard of `dialect`.
    pub(super) fn for_dialect(dialect: Dialect) -> Self {
        if dialect.has_fteqcc_extensions() {
            Self::Chunks {
                open: Vec::new(),
                inside: HashMap::new(),
            }
        } else {
            Self::default()
        }
    }
}

impl Run {
    /// The chunks open where reading stands, outermost first; none under `qcc`'s guard.
    pub(crate) fn chunks(&self) -> &[ChunkReader] {
        match &self.guard {
            Guard::Chunks { open, .. } => open,
            Guard::HideSets(_) => &[],
        }
    }

    /// The chunk being read, if one is open.
    pub(crate) fn chunk_mut(&mut self) -> Option<&mut ChunkReader> {
        match &mut self.guard {
            Guard::Chunks { open, .. } => open.last_mut(),
            Guard::HideSets(_) => None,
        }
    }

    /// Takes the chunk being read off the open ones.
    pub(super) fn pop_chunk(&mut self) -> Option<ChunkReader> {
        match &mut self.guard {
            Guard::Chunks { open, .. } => open.pop(),
            Guard::HideSets(_) => None,
        }
    }

    /// The open chunks, set aside so that a chunk opened now is read alone (GMQ-21.6); the
    /// count of each macro's open chunks stays, so a macro is not expanded inside itself.
    pub(crate) fn set_aside_chunks(&mut self) -> Vec<ChunkReader> {
        match &mut self.guard {
            Guard::Chunks { open, .. } => std::mem::take(open),
            Guard::HideSets(_) => Vec::new(),
        }
    }

    /// Puts back the chunks [`Run::set_aside_chunks`] set aside, under any still open.
    pub(crate) fn restore_chunks(&mut self, mut outer: Vec<ChunkReader>) {
        if let Guard::Chunks { open, .. } = &mut self.guard {
            outer.append(open);
            *open = outer;
        }
    }

    /// The open chunk `k`, from the first opened.
    pub(crate) fn chunk_at_mut(&mut self, k: usize) -> Option<&mut ChunkReader> {
        match &mut self.guard {
            Guard::Chunks { open, .. } => open.get_mut(k),
            Guard::HideSets(_) => None,
        }
    }

    /// Puts `chunk` back as the one being read.
    pub(super) fn push_chunk(&mut self, chunk: ChunkReader) {
        if let Guard::Chunks { open, .. } = &mut self.guard {
            open.push(chunk);
        }
    }

    /// Opens `chunk`, one more of its macro's (`cnst->inside++`).
    pub(crate) fn open_chunk(&mut self, chunk: ChunkReader) {
        if let Guard::Chunks { open, inside } = &mut self.guard {
            let count = inside.entry(chunk.name.clone()).or_default();
            *count = count.saturating_add(1);
            open.push(chunk);
        }
    }

    /// Counts a chunk of the macro `name` closed (`currentchunk->cnst->inside--`).
    pub(crate) fn closed_chunk(&mut self, name: &str) {
        if let Guard::Chunks { inside, .. } = &mut self.guard
            && let Some(count) = inside.get_mut(name)
        {
            *count = count.saturating_sub(1);
        }
    }

    /// How many chunks of the macro `name` are open.
    pub(crate) fn chunks_of(&self, name: &str) -> usize {
        match &self.guard {
            Guard::Chunks { inside, .. } => inside.get(name).copied().unwrap_or(0),
            Guard::HideSets(_) => 0,
        }
    }

    /// Reports a diagnostic, under FTEQCC as its warning settings now say (FTEF-14.63), unless
    /// one with its code at its span was reported before (QCD-1.6, FTEF-14.79).
    pub(super) fn report(&mut self, code: Code, message: impl Into<String>, span: FileSpan) {
        let settings = self.warnings;
        self.report_under(settings.as_ref(), code, message, span);
    }

    /// Reports a directive's further warning at a span it has just warned at, as FTEQCC gives
    /// it: the second `W0115` of an `#append` that defines the macro anew (FTEF-14.58), and a
    /// pragma's warning for each further NAME (FTEF-12.11). It is given only right after the
    /// directive's first warning there was, its code as the warning settings make it, and not
    /// when it repeats a text of that run; otherwise it is reported as [`Run::report`] reports,
    /// so a directive in a body used again gives nothing more at the body's span (QCD-1.6,
    /// ADR-0022, FTEF-14.79).
    pub(super) fn report_also(&mut self, code: Code, message: impl Into<String>, span: FileSpan) {
        let settings = self.warnings;
        let Some(reported) = settings.map_or(Some(code), |s| s.reported_code(code)) else {
            return;
        };
        if self.last_report != Some((reported, span)) {
            self.report(code, message, span);
            return;
        }
        let message = message.into();
        let repeat = self
            .out
            .diagnostics
            .iter()
            .rev()
            .take_while(|d| d.code == reported && d.span == span)
            .any(|d| d.message == message);
        if !repeat {
            self.out.diagnostics.push(Diagnostic {
                code: reported,
                message,
                span,
            });
        }
    }

    /// Reports the warnings `messages` of one directive, all at `span`: the first as
    /// [`Run::report`] does, the rest as [`Run::report_also`].
    pub(super) fn report_each(&mut self, code: Code, messages: Vec<String>, span: FileSpan) {
        let mut first = true;
        for message in messages {
            if std::mem::replace(&mut first, false) {
                self.report(code, message, span);
            } else {
                self.report_also(code, message, span);
            }
        }
    }

    /// Reports a diagnostic as the warning settings `settings` say, if any (FTEF-14.63).
    pub(super) fn report_under(
        &mut self,
        settings: Option<&WarningSettings>,
        code: Code,
        message: impl Into<String>,
        span: FileSpan,
    ) {
        let Some(code) = settings.map_or(Some(code), |s| s.reported_code(code)) else {
            self.last_report = None;
            return;
        };
        // QCD-1.6, FTEF-14.79: a diagnostic already given with this code at this span adds
        // nothing, as when a stored macro body holding an unknown `$name` is used twice.
        if !self.reported.insert((code, span)) {
            self.last_report = None;
            return;
        }
        self.last_report = Some((code, span));
        self.out.diagnostics.push(Diagnostic {
            code,
            message: message.into(),
            span,
        });
    }
}
