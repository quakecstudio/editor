// SPDX-License-Identifier: GPL-3.0-or-later

//! What can go wrong with an edict.

use core::fmt;

use qc_progs::Game;

use crate::EdictNumber;

/// Turning an entity value into an edict failed.
///
/// Implements EDICT-1.7: id's `EDICT_NUM` and `NUM_FOR_EDICT` call `Sys_Error` with these
/// messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EdictError {
    /// id's `EDICT_NUM(n)`: `n` is negative or not less than [`LIMIT_MAX_EDICTS`].
    BadNumber {
        /// The number asked for.
        number: i32,
    },
    /// id's `NUM_FOR_EDICT`: the value is negative or names an edict at or above `num_edicts`.
    BadPointer,
    /// id's `ED_Alloc`: `num_edicts` is already the array's size and nothing qualifies, in
    /// Quake; QuakeWorld's steps on the last edict instead (QW-2.2).
    NoFreeEdicts,
    /// `maxclients` is more than the progs' game has client slots: 16 for Quake (EDICT-5.1),
    /// 32 for QuakeWorld (QW-2.1).
    BadMaxclients {
        /// The count asked for.
        maxclients: usize,
        /// The game's most.
        most: usize,
    },
    /// A store is carried to a layout of another game, whose client slots and array differ
    /// (QW-2.1): the map is loaded again instead.
    GameChanged {
        /// The store's game.
        from: Game,
        /// The new layout's game.
        to: Game,
    },
    /// A field write names an edict the array does not hold, or a slot past its fields.
    NoField {
        /// The edict.
        number: EdictNumber,
        /// The field slot.
        field: usize,
    },
}

impl fmt::Display for EdictError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadNumber { number } => write!(f, "EDICT_NUM: bad number {number}"),
            Self::BadPointer => f.write_str("NUM_FOR_EDICT: bad pointer"),
            Self::NoFreeEdicts => f.write_str("ED_Alloc: no free edicts"),
            Self::BadMaxclients { maxclients, most } => {
                write!(f, "maxclients {maxclients} is not 0 to {most}")
            }
            Self::GameChanged { from, to } => {
                write!(
                    f,
                    "the progs is for {to:?}, not {from:?}: load the map again"
                )
            }
            Self::NoField { number, field } => {
                write!(f, "edict {number} has no field slot {field}")
            }
        }
    }
}

impl core::error::Error for EdictError {}
