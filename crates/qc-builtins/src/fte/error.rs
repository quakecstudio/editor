// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_Fixme
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_memalloc, PF_memrealloc, PF_min, PF_max

//! The errors of FTE's builtins, each with FTE's message.

use core::fmt;

use qc_progs::Game;

use super::Function;

/// An error of a builtin of FTE's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FteError {
    /// `PF_Fixme`: the program calls a number that has no builtin (FTEBI-1.5).
    NotImplemented {
        /// The builtin's number.
        number: u32,
        /// The function that the program called it through.
        function: String,
        /// The program's game.
        game: Game,
    },
    /// FTE has the builtin, and this project does not have it yet.
    NotPorted {
        /// The builtin's number.
        number: u32,
        /// The builtin.
        function: Function,
    },
    /// `memalloc` or `memrealloc` got no memory (FTEBI-9.1).
    NoMemory {
        /// FTE's function.
        builtin: &'static str,
        /// The bytes asked for.
        size: i32,
    },
    /// `min` or `max` of fewer than two numbers (FTEBI-4.8).
    TooFewNumbers,
}

/// The numbers that MVDSV gives builtins, `binum >= 83 && binum < 105`.
const MVDSV_NUMBERS: core::ops::Range<u32> = 83..105;

impl fmt::Display for FteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotImplemented {
                number,
                function,
                game,
            } => {
                write!(f, "\nBuiltin {number}:{function} not implemented.\n")?;
                let is_mvdsvs = match game {
                    Game::QuakeWorld => MVDSV_NUMBERS.contains(number),
                    Game::Quake | Game::Hexen2 => false,
                };
                f.write_str(if is_mvdsvs {
                    "Mods designed for mvdsv may need pr_imitatemvdsv to be enabled."
                } else {
                    "Mod is not compatible."
                })
            }
            Self::NotPorted { number, function } => write!(
                f,
                "builtin {number}, {}, is one of FTEQW's that QuakeC Studio does not have yet",
                function.name()
            ),
            Self::NoMemory { builtin, size } => writeln!(f, "{builtin}: failure (size {size})"),
            // `PF_max` names `PF_min` too.
            Self::TooFewNumbers => f.write_str("PF_min: must supply at least 2 floats\n"),
        }
    }
}
