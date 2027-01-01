// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The builtins: the engine's functions that a QuakeC program calls, by number (BUILTIN-1).
//!
//! Three types do the work:
//!
//! - [`EngineState`] is what the engine keeps that a builtin reads or writes, such as the settings
//!   and the clock.
//! - [`BaseBuiltins`] is every builtin that needs no map, over an [`EngineState`]. The game's
//!   server holds one, and answers the builtins that need the map itself.
//! - [`MockBuiltins`] is [`BaseBuiltins`] with fixed answers for the builtins that need a map
//!   (DIFF-7). It is for a program run on its own, in a test or by the IDE's `vm.run`.
//!
//! The last two implement [`qc_vm::Builtins`], which a [`qc_vm::Machine`] calls. [`table`] lists
//! id's builtins, 1 to 78, and [`math`] computes the ones that need no engine.
//!
//! Implements `docs/spec/builtins.md` (BUILTIN-1 to BUILTIN-16, BUILTIN-18) and the mock engine of
//! `docs/spec/differential.md` (DIFF-6, DIFF-7).
//!
//! # Layer
//!
//! L1 VM. It depends on [`qc_vm`], [`qc_edict`] (both L1) and [`qc_progs`], [`qc_types`] (both
//! L0), and nothing higher.

/// vkQuake's `STRINGTEMP_LENGTH`: a temporary string's bytes, its terminator among them.
const STRINGTEMP_LENGTH: usize = 1024;
/// A temporary string's most text, less its terminator.
const STRINGTEMP_TEXT: usize = STRINGTEMP_LENGTH - 1;
/// A decimal number's base, as `atoi`, `atof` and `strtol` read it.
const DECIMAL: u8 = 10;
/// A hexadecimal digit's bits.
const NIBBLE_BITS: u32 = 4;
mod cstring;
mod dispatch;
mod edict_text;
pub mod engine_state;
mod error;
pub mod files;
pub mod fte;
pub mod hexen2_effects;
pub mod hexen2_frames;
pub mod hexen2_math;
pub mod hexen2_objectives;
pub mod hexen2_strings;
pub mod info;
pub mod localization;
pub mod math;
pub mod moment;
pub mod music;
mod printf;
pub mod strbuf;
mod strconv;
pub mod system;
pub mod table;
pub mod tokenize;
pub mod userinfo;
pub mod vkstrings;

#[cfg(test)]
mod properties;
#[cfg(test)]
mod tests;

pub use dispatch::{BaseBuiltins, FteHost, INLINE_MODEL_PREFIX, MockBuiltins, Triggers};
pub use edict_text::EdictPrinter;
pub use engine_state::{BuiltinSet, EngineState, Precache, PrecacheRoom, Unimplemented};
pub use error::{BuiltinError, FatalError, Puzzle, RuntimeError};
pub use table::{BUILTIN_MAX_NUMBER, Builtin, BuiltinNumber, Class};
