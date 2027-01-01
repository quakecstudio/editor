// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_Fixme, PF_setmodel_Internal
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PF_memalloc, PF_memrealloc, PF_memcpy, PF_min, PF_max, PF_externcall, PF_error
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/pr_edict.c, ED_Alloc, ED_AllocIndex
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/initlib.c, PF_memgetval, PF_memsetval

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
    /// `ED_Alloc` has no entity left (FTEBI-15.1).
    NoFreeEntity {
        /// The most entities there are.
        most: usize,
    },
    /// `ED_AllocIndex` of a number that no entity has (FTEBI-15.7).
    EntityNumber {
        /// The number.
        number: i32,
        /// The most entities there are.
        most: usize,
    },
    /// `externcall` of a function that the program has not (FTEBI-19.4).
    NoFunction(String),
    /// `error`, with the program's own text (FTEBI-14.6).
    Program(String),
    /// An entity was given a model that the list has no room for (FTEBI-31.4).
    NoPrecache(String),
    /// A builtin refused what it was given, with this message.
    Refused(&'static str),
    /// `memcpy` of fewer than 0 bytes (FTEBI-9.4).
    CopySize(i32),
    /// `memcpy` from or to bytes that are not all there (FTEBI-9.4).
    CopySpan {
        /// Which of the two pointers it is, `dest` or `source`.
        end: &'static str,
        /// The pointer.
        pointer: i32,
        /// The offset of its first byte.
        first: i32,
        /// The offset of its last byte.
        last: i32,
    },
    /// `memgetval` or `memsetval` of an address that is not in memory (FTEBI-9.6).
    WordAddress {
        /// FTE's function.
        builtin: &'static str,
    },
}

/// The numbers that MVDSV gives builtins, `binum >= 83 && binum < 105`.
const MVDSV_NUMBERS: core::ops::Range<u32> = 83..105;

/// A number as C's `%#x` writes it: 0 has no `0x`.
struct Hexadecimal(i32);

impl fmt::Display for Hexadecimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 == 0 {
            f.write_str("0")
        } else {
            write!(f, "{:#x}", self.0)
        }
    }
}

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
            Self::NoFreeEntity { most } => {
                write!(f, "ED_Alloc: no free edicts (max is {most})")
            }
            Self::EntityNumber { number, most } => write!(
                f,
                "ED_AllocIndex: index {} exceeds limit of {most}",
                number.cast_unsigned()
            ),
            Self::NoFunction(name) => write!(f, "Couldn't find function {name}"),
            Self::NoPrecache(name) => writeln!(f, "no precache: {name}"),
            Self::Program(text) => write!(f, "Program error: {text}"),
            Self::Refused(message) => f.write_str(message),
            Self::CopySize(size) => writeln!(f, "PF_memcpy: invalid size {size:#x}"),
            Self::CopySpan {
                end,
                pointer,
                first,
                last,
            } => {
                let [pointer, first, last] = [pointer, first, last].map(|n| Hexadecimal(*n));
                writeln!(f, "PF_memcpy: invalid {end} ({pointer}[{first}...{last}]")
            }
            Self::WordAddress { builtin } => writeln!(f, "{builtin}: invalid dest"),
            // `PF_max` names `PF_min` too.
            Self::TooFewNumbers => f.write_str("PF_min: must supply at least 2 floats\n"),
        }
    }
}
