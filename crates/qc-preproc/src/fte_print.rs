// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_Precompiler, QCC_PR_CheckCompConst

//! How FTEQCC places what it prints: `file:line:`, or under `msvcstyle` `file(line) :`
//! (FTEF-21.44); and how much it prints, `verbose` (FTEF-21.46).

use crate::FlagSettings;
use crate::fte_tables::FteFlag;

/// How a printed line names its place (FTEF-21.44).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MessageStyle {
    /// `"%s:%i: "`, the default.
    #[default]
    Gnu,
    /// `"%s(%i) : "`, under `msvcstyle`: "a format that msvc understands, to facilitate ide
    /// integration".
    Msvc,
}

impl MessageStyle {
    /// The style `flags` give: [`MessageStyle::Msvc`] while `msvcstyle` is on.
    #[must_use]
    pub fn of(flags: FlagSettings) -> Self {
        if flags.is_on(FteFlag::Msvcstyle) {
            Self::Msvc
        } else {
            Self::Gnu
        }
    }

    /// The place `file` and `line` are printed as, before the text after them: `file:line:` or
    /// `file(line) :`, with no space after.
    #[must_use]
    pub fn place(self, file: &[u8], line: i64) -> Vec<u8> {
        let mut text = file.to_vec();
        match self {
            Self::Gnu => text.extend_from_slice(format!(":{line}:").as_bytes()),
            Self::Msvc => text.extend_from_slice(format!("({line}) :").as_bytes()),
        }
        text
    }
}

/// How much FTEQCC prints, its `verbose` (FTEF-21.46): `VERBOSE_PROGRESS`, 0, by default.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Verbosity(i32);

impl Default for Verbosity {
    fn default() -> Self {
        Self::PROGRESS
    }
}

impl Verbosity {
    /// `VERBOSE_PROGRESS`: what FTEQCC prints of its progress, which this compiler does not.
    pub const PROGRESS: Self = Self(0);
    /// `VERBOSE_STANDARD`, from `-v` or the flag `verbose`: the statistics.
    pub const STANDARD: Self = Self(1);

    /// `verbose++`.
    #[must_use]
    pub const fn more(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    /// `verbose--`.
    #[must_use]
    pub const fn less(self) -> Self {
        Self(self.0.saturating_sub(1))
    }

    /// Whether `verbose >= VERBOSE_STANDARD`.
    #[must_use]
    pub fn is_standard(self) -> bool {
        self >= Self::STANDARD
    }
}
