// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/pr_bgcmd.c, PR_BIError
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/pr_cmds.c, PF_Fixme

//! The errors of FTE's builtins, each with FTE's message.

use core::fmt;

use qc_progs::Game;

use super::ProgramKind;

/// What an [`FteError`] ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// `prinst->RunError`: the program's run (FTEVM-17.1).
    Run(FteError),
    /// `prinst->parms->Abort`: the server (FTEBI-2.4).
    Abort(FteError),
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Run(error) | Self::Abort(error) => write!(f, "{error}"),
        }
    }
}

/// An error of a builtin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FteError {
    /// `min` or `max` of fewer than two numbers (FTEBI-4.8).
    TooFewNumbers,
    /// An error whose message is always the same.
    Refused(&'static str),
    /// `error`, with the program's own message (FTEBI-14.6).
    Program(String),
    /// `multicast` to a number that says nothing (FTEBI-24.6).
    BadMulticast(i32),
    /// An entity is given a model that the list has no room for (FTEBI-31.4).
    NoPrecache(String),
    /// `externcall` of a function there is none of (FTEBI-19.4).
    NoFunction(String),
    /// `memalloc` or `memrealloc` got no memory (FTEBI-9.1).
    NoMemory { builtin: &'static str, size: i32 },
    /// An array of brushes, or of their parts, of too many.
    BrushCount(u32),
    /// `memcpy` of fewer than 0 bytes.
    CopySize(i32),
    /// `memcpy` from or to bytes that are not all in memory (FTEBI-9.2).
    CopySpan {
        /// Which of its two pointers, as FTE says it.
        end: &'static str,
        pointer: i32,
        first: i32,
        last: i32,
    },
    /// `memgetval` or `memsetval` past the memory (FTEBI-9.6).
    WordAddress { builtin: &'static str },
    /// There is no entity left to spawn (FTEBI-15.1).
    NoFreeEntity {
        /// How many there may be.
        most: usize,
    },
    /// An entity number past the last there may be (FTEBI-15.7).
    EntityNumber { number: i32, most: usize },
    /// `PF_Fixme`: the program's kind has no such builtin (FTEBI-1.5).
    NotImplemented {
        /// The builtin's number.
        number: u32,
        /// The function the program called it through.
        function: String,
        /// What the program is.
        kind: ProgramKind,
    },
    /// `PF_NoCSQC`: a builtin that only a server can answer (CSM-10.3).
    NoSense { number: u32, function: String },
    /// `PF_crash`: a menu's program asked for its own end, through the function of this name
    /// (CSM-31.8).
    Crash(String),
    /// `pointerstat` of an address that is not in memory (FTENET-5.4).
    BadAddress(i32),
    /// `setkeydest` with a place that keys do not go to (CSM-31.9).
    KeyDestination(i32),
}

/// C's `%#x`, which writes no `0x` before 0.
struct Hex(i32);

impl fmt::Display for Hex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            0 => f.write_str("0"),
            number => write!(f, "{number:#x}"),
        }
    }
}

/// The numbers MVDSV gives builtins that FTE has under `pr_imitatemvdsv`.
const MVDSV_NUMBERS: core::ops::Range<u32> = 83..105;

impl fmt::Display for FteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooFewNumbers => f.write_str("PF_min: must supply at least 2 floats\n"),
            Self::Refused(message) => f.write_str(message),
            Self::BadMulticast(to) => write!(f, "SV_Multicast: bad to:{to}"),
            Self::NoPrecache(name) => writeln!(f, "no precache: {name}"),
            Self::NoFunction(name) => write!(f, "Couldn't find function {name}"),
            Self::Program(message) => write!(f, "Program error: {message}"),
            Self::NoMemory { builtin, size } => writeln!(f, "{builtin}: failure (size {size})"),
            Self::BrushCount(count) => {
                writeln!(f, "brush: elementcount {count} is too large")
            }
            Self::BadAddress(address) => {
                write!(f, "QCVM address {} is not valid.", Hex(*address))
            }
            Self::CopySize(size) => writeln!(f, "PF_memcpy: invalid size {}", Hex(*size)),
            Self::CopySpan {
                end,
                pointer,
                first,
                last,
            } => writeln!(
                f,
                "PF_memcpy: invalid {end} ({}[{}...{}]",
                Hex(*pointer),
                Hex(*first),
                Hex(*last)
            ),
            Self::WordAddress { builtin } => writeln!(f, "{builtin}: invalid dest"),
            Self::NoFreeEntity { most } => {
                write!(f, "ED_Alloc: no free edicts (max is {most})")
            }
            Self::EntityNumber { number, most } => write!(
                f,
                "ED_AllocIndex: index {} exceeds limit of {most}",
                number.cast_unsigned()
            ),
            Self::NotImplemented {
                number,
                function,
                kind,
            } => {
                write!(f, "\nBuiltin {number}:{function} not implemented.\n")?;
                match kind {
                    ProgramKind::Server(Game::QuakeWorld) if MVDSV_NUMBERS.contains(number) => f
                        .write_str(
                            "Mods designed for mvdsv may need pr_imitatemvdsv to be enabled.",
                        ),
                    ProgramKind::Server(Game::Quake | Game::QuakeWorld | Game::Hexen2) => {
                        f.write_str("Mod is not compatible.")
                    }
                    ProgramKind::Client => f.write_str("CSQC is not compatible."),
                    ProgramKind::Menu => f.write_str("Menu is not compatible."),
                }
            }
            Self::NoSense { number, function } => write!(
                f,
                "\nBuiltin {number}:{function} does not make sense in csqc.\n\
                 CSQC is not compatible."
            ),
            Self::Crash(function) => write!(f, "\n{function} called"),
            Self::KeyDestination(to) => {
                writeln!(f, "PF_setkeydest: wrong destination {to} !")
            }
        }
    }
}
