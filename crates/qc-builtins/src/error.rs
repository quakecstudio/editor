// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The errors a builtin raises (BUILTIN-3), each with id's message.

use core::fmt;

use qc_edict::system::{SysField, SysGlobal};

use crate::engine_state::{Precache, QW_MAX_MSGLEN};
use crate::fte::FteError;
use crate::hexen2_strings::StringsUser;
use crate::table::BUILTIN_FIXME_MESSAGE;

/// How a builtin fails, before it is turned into a VM [`RunError`](qc_vm::RunError).
///
/// The kinds mirror BUILTIN-3: a runtime error aborts the run (BUILTIN-3.1), a host error
/// stops the server without resetting the depth (BUILTIN-3.2), and a fatal error ends the run
/// with a typed message (BUILTIN-3.3).
#[derive(Clone, Debug, PartialEq)]
pub enum BuiltinError {
    /// A runtime error, id's `PR_RunError` (BUILTIN-3.1).
    Runtime(RuntimeError),
    /// A host error, id's `Host_Error ("Program error")`; the message is the joined text
    /// QuakeC gave `error` or `objerror` (BUILTIN-3.2, DIFF-8.2).
    Host(String),
    /// A fatal error, id's `Sys_Error` (BUILTIN-3.3).
    Fatal(FatalError),
    /// The error of a run the builtin started, which ends every run as it is (VM-18.4).
    Nested(qc_vm::RunError),
}

impl BuiltinError {
    /// The message the error carries, byte for byte (DIFF-8.2).
    #[must_use]
    pub fn message(&self) -> String {
        self.to_string()
    }
}

impl From<RuntimeError> for BuiltinError {
    fn from(error: RuntimeError) -> Self {
        Self::Runtime(error)
    }
}

impl From<FteError> for BuiltinError {
    fn from(error: FteError) -> Self {
        Self::from(RuntimeError::Fte(error))
    }
}

impl From<qc_vm::RunError> for BuiltinError {
    fn from(error: qc_vm::RunError) -> Self {
        Self::Nested(error)
    }
}

impl From<FatalError> for BuiltinError {
    fn from(error: FatalError) -> Self {
        Self::Fatal(error)
    }
}

impl fmt::Display for BuiltinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Runtime(error) => write!(f, "{error}"),
            Self::Host(message) => f.write_str(message),
            Self::Fatal(error) => write!(f, "{error}"),
            Self::Nested(error) => f.write_str(&error.message()),
        }
    }
}

/// A builtin's runtime error (BUILTIN-3.1), with id's message where id has one.
///
/// Its `Display` is the message byte for byte, as the trace's error record holds it
/// (DIFF-8.2). The last few are this crate's own, for a progs whose globals or fields cannot
/// hold what the builtin reads or writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeError {
    /// A call to a number id fills with `PF_Fixme` (BUILTIN-1.2).
    Unimplemented,
    /// Under vkQuake's profile, a call to a number neither its table nor a ported extension
    /// has: its `PF_Fixme`'s error, with the called function's name (BUILTIN-18.2).
    UnimplementedBuiltin {
        /// The builtin number.
        number: u32,
        /// The name of the function the progs called it through.
        name: String,
    },
    /// An error of one of FTE's own builtins (FTEBI-2.4).
    Fte(FteError),
    /// `G_EDICT` on a value that does not name an edict (BUILTIN-2.7, DIFF-6.6).
    InvalidEntity,
    /// A string value outside the table and the engine strings (BUILTIN-2.8, DIFF-6.6).
    InvalidString,
    /// A field value outside the edict's fields (BUILTIN-2.8, DIFF-6.6).
    InvalidField,
    /// A lightstyle number outside 0 to 63 (DIFF-6.6).
    InvalidLightstyle,
    /// `setsize` with a minimum above its maximum (BUILTIN-9.2).
    BackwardsBounds,
    /// `setmodel` of a model that is not precached (BUILTIN-9.3).
    NoPrecache {
        /// The model name.
        name: String,
    },
    /// A precache outside the spawn functions (BUILTIN-10.1).
    PrecacheOutsideSpawn,
    /// Hexen II's `setmodel` of a model that is not precached, its message with no newline
    /// (H2-4.9).
    Hexen2NoPrecache {
        /// The model name.
        name: String,
    },
    /// Hexen II's precache outside the spawn functions, its message naming the function
    /// (H2-4.8).
    Hexen2PrecacheOutsideSpawn(Precache),
    /// Hexen II's `setpuzzlemodel` or `precache_puzzle_model` with the model list full
    /// (H2-4.27).
    Hexen2PuzzleOverflow(Puzzle),
    /// Hexen II's `precache_puzzle_model` outside the spawn functions (H2-4.27).
    Hexen2PuzzleOutsideSpawn,
    /// Hexen II's `starteffect` with every effect slot taken (H2-7.2).
    Hexen2EffectsFull,
    /// Hexen II's `starteffect` of a type no effect has, which the slot keeps (H2-7.2).
    Hexen2BadEffect {
        /// The slot that took the type.
        slot: usize,
    },
    /// Hexen II's `updateInfoPlaque` of an objective past 63 (H2-4.24).
    Hexen2BadObjective {
        /// The index, the float argument as an `unsigned int`.
        index: u32,
    },
    /// Hexen II's `plaque_draw` or `GetString` of an index `strings.txt` does not have (H2-6.3).
    Hexen2StringIndex {
        /// The builtin that read the index.
        builtin: StringsUser,
        /// The index, the float argument truncated.
        index: i32,
        /// `host_string_count`.
        count: usize,
    },
    /// A precache whose name starts with a space or below (BUILTIN-10.2).
    BadString,
    /// A `precache_sound` of a new name into a full list (LIMIT-6.2).
    SoundPrecacheOverflow,
    /// A `precache_model` of a new name into a full list (LIMIT-6.2).
    ModelPrecacheOverflow,
    /// `setspawnparms` of an edict that is not a client (BUILTIN-8.7).
    EntityNotClient,
    /// `sprint`, `centerprint` or `stuffcmd` to an edict that is not a client (BUILTIN-11.4).
    ParmNotClient,
    /// `MSG_ONE` with a `msg_entity` that is not a client (BUILTIN-13.1).
    WriteDestNotClient,
    /// A message destination other than 0 to 3 (BUILTIN-13.1).
    WriteDestBad,
    /// QuakeWorld's `MSG_INIT` once the map has loaded (QW-3.10).
    MsgInitAfterLoading,
    /// Parameter `number` has no slot, past `OFS_PARM7` (PROGS-18.1).
    NoParameter {
        /// The parameter number.
        number: u16,
    },
    /// A parameter slot past the globals.
    ParameterOutOfRange,
    /// The return slots past the globals.
    ReturnOutOfRange,
    /// A system global the progs' globals cannot hold.
    NoSystemGlobal(SysGlobal),
    /// A scalar system field the edict cannot hold.
    NoField(SysField),
    /// A vector system field the edict cannot hold.
    NoVectorField(SysField),
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unimplemented => f.write_str(BUILTIN_FIXME_MESSAGE),
            Self::UnimplementedBuiltin { number, name } => {
                write!(f, "unimplemented builtin #{number} - {name}")
            }
            Self::Fte(error) => write!(f, "{error}"),
            Self::InvalidEntity => f.write_str("invalid entity"),
            Self::InvalidString => f.write_str("invalid string"),
            Self::InvalidField => f.write_str("invalid field"),
            Self::InvalidLightstyle => f.write_str("invalid lightstyle"),
            Self::BackwardsBounds => f.write_str("backwards mins/maxs"),
            Self::NoPrecache { name } => writeln!(f, "no precache: {name}"),
            Self::PrecacheOutsideSpawn => {
                f.write_str("PF_Precache_*: Precache can only be done in spawn functions")
            }
            Self::Hexen2NoPrecache { name } => write!(f, "no precache: {name}"),
            Self::Hexen2PrecacheOutsideSpawn(kind) => write!(
                f,
                "{}: Precache can only be done in spawn functions",
                match kind {
                    Precache::Sound => "PF_precache_sound",
                    Precache::Model => "PF_precache_model",
                }
            ),
            Self::Hexen2PuzzleOverflow(puzzle) => write!(
                f,
                "{}: overflow",
                match puzzle {
                    Puzzle::Set => "PF_setpuzzlemodel",
                    Puzzle::Precache => "PF_precache_puzzle_model",
                }
            ),
            Self::Hexen2PuzzleOutsideSpawn => f.write_str(
                "PF_precache_puzzle_model: Precache can only be done in spawn functions",
            ),
            Self::Hexen2EffectsFull => f.write_str("MAX_EFFECTS reached"),
            Self::Hexen2BadEffect { .. } => f.write_str("SV_ParseEffect: bad type"),
            Self::Hexen2BadObjective { index } => {
                write!(f, "PF_updateInfoPlaque: bad objective index {index}")
            }
            Self::Hexen2StringIndex {
                builtin,
                index,
                count,
            } => write!(
                f,
                "{}: unexpected index {index} (host_string_count: {count})",
                match builtin {
                    StringsUser::PlaqueDraw => "PF_plaque_draw",
                    StringsUser::GetString => "PF_GetString",
                }
            ),
            Self::BadString => f.write_str("Bad string"),
            Self::SoundPrecacheOverflow => f.write_str("PF_precache_sound: overflow"),
            Self::ModelPrecacheOverflow => f.write_str("PF_precache_model: overflow"),
            Self::EntityNotClient => f.write_str("Entity is not a client"),
            Self::ParmNotClient => f.write_str("Parm 0 not a client"),
            Self::WriteDestNotClient => f.write_str("WriteDest: not a client"),
            Self::WriteDestBad => f.write_str("WriteDest: bad destination"),
            Self::MsgInitAfterLoading => {
                f.write_str("PF_Write_*: MSG_INIT can only be written in spawn functions")
            }
            Self::NoParameter { number } => write!(f, "no parameter {number}"),
            Self::ParameterOutOfRange => f.write_str("builtin parameter out of range"),
            Self::ReturnOutOfRange => f.write_str("return slot out of range"),
            Self::NoSystemGlobal(global) => write!(f, "no system global {}", global.name()),
            Self::NoField(field) => write!(f, "no field {}", field.name()),
            Self::NoVectorField(field) => write!(f, "no vector field {}", field.name()),
        }
    }
}

/// A builtin's fatal error, id's `Sys_Error` (BUILTIN-3.3), with id's message.
///
/// Its `Display` is id's message as `Sys_Error` formats it, byte for byte (DIFF-8.2).
#[derive(Clone, Debug, PartialEq)]
pub enum FatalError {
    /// The `break` builtin (BUILTIN-16.3).
    BreakStatement,
    /// `NUM_FOR_EDICT` of a number at or above `num_edicts` (BUILTIN-2.4, EDICT-1.7).
    BadPointer,
    /// `spawn` with every edict in use (EDICT-6.2).
    NoFreeEdicts,
    /// `makestatic` of a model that is not precached (BUILTIN-12.8).
    ModelNotPrecached {
        /// The model name.
        name: String,
    },
    /// A `sound` volume outside 0 to 255 (BUILTIN-12.1).
    SoundVolume {
        /// The volume, `vol * 255` as an integer.
        volume: i32,
    },
    /// A `sound` attenuation outside 0 to 4 (BUILTIN-12.1).
    SoundAttenuation {
        /// The attenuation.
        atten: f32,
    },
    /// A `sound` channel outside 0 to 7 (BUILTIN-12.1).
    SoundChannel {
        /// The channel.
        channel: i32,
    },
    /// A message write past the buffer, id's `SZ_GetSpace` (BUILTIN-13.3, DIFF-6.5).
    MessageOverflow,
    /// vkQuake's `SV_AddSignonBuffer overflow`: a 257th signon buffer (BUILTIN-18.40).
    SignonBuffers,
    /// A QuakeWorld message write past a buffer without `allowoverflow` (QW-3.10).
    QuakeWorldOverflow,
    /// A QuakeWorld message write longer than a whole buffer (QW-3.10).
    QuakeWorldLarger {
        /// The bytes written.
        length: usize,
    },
    /// QuakeWorld's `SV_FlushSignon` with seven signon buffers in use (QW-3.10).
    QuakeWorldSignonBuffers,
    /// QuakeWorld's `WriteDest` of `MSG_ONE`, reached when the destination is not exactly 1
    /// but truncates to it (QW-3.10).
    MsgOne,
    /// QuakeWorld's `multicast` with a kind other than 0 to 5 (QW-3.10).
    MulticastTo {
        /// The kind.
        to: i32,
    },
}

impl fmt::Display for FatalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BreakStatement => f.write_str("break statement"),
            Self::BadPointer => f.write_str("NUM_FOR_EDICT: bad pointer"),
            Self::NoFreeEdicts => f.write_str("ED_Alloc: no free edicts"),
            Self::ModelNotPrecached { name } => {
                write!(f, "SV_ModelIndex: model {name} not precached")
            }
            Self::SoundVolume { volume } => write!(f, "SV_StartSound: volume = {volume}"),
            // id's "SV_StartSound: attenuation = %f": the float promoted to double, six
            // decimals.
            Self::SoundAttenuation { atten } => {
                write!(f, "SV_StartSound: attenuation = {:.6}", f64::from(*atten))
            }
            Self::SoundChannel { channel } => write!(f, "SV_StartSound: channel = {channel}"),
            Self::MessageOverflow => f.write_str("SZ_GetSpace: overflow without allowoverflow set"),
            Self::SignonBuffers => f.write_str("SV_AddSignonBuffer overflow"),
            Self::QuakeWorldOverflow => write!(
                f,
                "SZ_GetSpace: overflow without allowoverflow set ({QW_MAX_MSGLEN})"
            ),
            Self::QuakeWorldLarger { length } => {
                write!(f, "SZ_GetSpace: {length} is > full buffer size")
            }
            Self::QuakeWorldSignonBuffers => {
                f.write_str("sv.num_signon_buffers == MAX_SIGNON_BUFFERS-1")
            }
            Self::MsgOne => f.write_str("Shouldn't be at MSG_ONE"),
            Self::MulticastTo { to } => write!(f, "SV_Multicast: bad to:{to}"),
        }
    }
}

impl core::error::Error for BuiltinError {}

/// The two builtins that name a puzzle piece's model (H2-4.27).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Puzzle {
    /// `setpuzzlemodel`, 87.
    Set,
    /// `precache_puzzle_model`, 90.
    Precache,
}
