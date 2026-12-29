// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_AddIncludePath

//! What FTEQCC keeps from file to file, and where a directive is read and leaves off.

use std::rc::Rc;

use qc_progs::{OpcodeTarget, TargetFormat};

use super::paths::include_dir_name;
use crate::frame_rate::FrameRate;
use crate::fte_keywords::Keywords;
use crate::fte_macro::{Reading, Text};
use crate::{FileId, FileSpan, FlagSettings, WarningSettings};

/// The most include directories FTEQCC keeps: `#define MAXINCLUDEDIRS 8` in `qcc_pr_lex.c`;
/// one more is "Too many include dirs. Ignoring and hoping the stars align." (FTEF-14.70).
const FTE_MAX_INCLUDE_DIRS: usize = 8;

/// `sizeof(qccincludedir)`, the size `QCC_PR_AddIncludePath` copies a name into: the whole
/// table, `char qccincludedir[MAXINCLUDEDIRS][256]` (FTEF-14.91).
const FTE_INCLUDE_TABLE_BYTES: usize = 2048;

/// What FTEQCC keeps from file to file while it compiles a module (FTEF-14.37, FTEF-14.40,
/// FTEF-14.70): its `static int ifs`, `qccincludedir`, `qccincludeonced` and
/// `qccwarningaction[WARN_EVILPREPROCESSOR]`.
#[derive(Debug, Default)]
pub(crate) struct FteState {
    /// How many conditionals are open on a side that is taken, in any file.
    pub(crate) ifs: usize,
    /// The include directories, each ending in `/` or `\`.
    pub(crate) include_dirs: Vec<Vec<u8>>,
    /// The names of the compiled files `#pragma once` marked.
    pub(crate) once: Vec<Vec<u8>>,
    /// `qccwarningaction`, the warning settings (FTEF-14.63).
    pub(crate) warnings: WarningSettings,
    /// The compiler flags and keywords on (FTEF-12.11).
    pub(crate) flags: FlagSettings,
    /// `qcc_targetformat`: the command line's, then each `#pragma TARGET`'s (FTEF-20.4).
    pub(crate) target: TargetFormat,
    /// The target and the opcodes it has (`OPF_VALID`), as the command line, `#pragma TARGET`
    /// and `#pragma opcode` set them (FTEF-25).
    pub(crate) opcodes: OpcodeTarget,
    /// `qcc_framerate`, as `QCC_SetDefaultProperties`, the command line and `#pragma framerate`
    /// set it (FTEF-14.88).
    pub(crate) frame_rate: FrameRate,
}

impl FteState {
    /// `QCC_PR_AddIncludePath(new)`: `new` added after the include directories, `.` for an empty
    /// one and a `/` after it unless it ends in `/` or `\`, unless it is there already or there
    /// are 8 (FTEF-14.70).
    ///
    /// Returns FTEQCC's warning, if any (FTEF-14.91): "Too many include dirs. Ignoring and hoping
    /// the stars align." for a ninth, and "Include path too long." for a name that with its `/`
    /// does not fit `sizeof(qccincludedir)`, which is the whole table's 2048 bytes; the name is
    /// then not kept.
    pub(crate) fn add_include_dir(&mut self, new: &[u8]) -> Option<&'static str> {
        let dirs = &mut self.include_dirs;
        let given: &[u8] = if new.is_empty() { b"." } else { new };
        if dirs.iter().any(|dir| dir.as_slice() == given) {
            return None;
        }
        if dirs.len() >= FTE_MAX_INCLUDE_DIRS {
            return Some("Too many include dirs. Ignoring and hoping the stars align.");
        }
        let dir = include_dir_name(given);
        if dir.len() >= FTE_INCLUDE_TABLE_BYTES {
            return Some("Include path too long.");
        }
        dirs.push(dir);
        None
    }

    /// The keywords the parser reads from here (FTEF-20.17): the flags', under the target.
    pub(crate) fn keywords(&self) -> Keywords {
        self.flags
            .keywords()
            .with_hexen2_target(self.target.keeps_float())
    }
}

/// The text a directive is read in: a file's, or a chunk's with the use that wrote it.
#[derive(Clone)]
pub(crate) enum Bytes {
    File(FileId, Rc<[u8]>),
    Chunk(Rc<Text>, FileSpan),
}

impl Bytes {
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Self::File(_, text) => text,
            Self::Chunk(text, _) => text.bytes(),
        }
    }

    pub(crate) fn reading(&self) -> Reading<'_> {
        match self {
            Self::File(file, text) => Reading::File(*file, text),
            Self::Chunk(text, at) => Reading::Chunk(text, *at),
        }
    }
}

/// Where reading goes on after a directive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Resume {
    /// At this offset of the text the directive was in.
    At(usize),
    /// Past the end of that text: `#eof`, `#package`, `#pragma DONT_COMPILE_THIS_FILE` or a
    /// skipped side that does not end.
    End,
}

/// Where a directive is met (FTEF-14.40, FTEF-14.96).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Position {
    /// At a line of a file or a chunk, where reading the text goes on after it.
    Line,
    /// Inside another reading that goes on after it: a use's arguments, an `#includelist` or
    /// the text `#pragma DONT_COMPILE_THIS_FILE` passes over.
    Nested,
}
