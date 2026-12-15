// SPDX-License-Identifier: GPL-3.0-or-later

//! The play test (L-203, AGT-11): a script, not a model, that plays a level by discovery through
//! the workbench's `game.state`, `game.go_to` and `game.act`, as an agent calls them over MCP.
//! It never reads the map: it goes where `game.state`'s view (AGPLAY-5) and the entities the
//! player's client was sent (AGPLAY-2.6) show it, takes what it sees, tries the doors it finds,
//! shoots the monsters that find it, and is done when a level loads after it walked into the
//! exit.
//!
//! [`Play`] opens a project and plays it on a game run in this process, as the app runs it in
//! its own window (ADR-0028), headless; [`Explorer`] is the script. The cross-crate test plays
//! generated levels with it, and `cargo xtask agent-play` LibreQuake's first level.
//!
//! It is never part of the shipped app: only the cross-crate tests and `cargo xtask` use it.

mod explorer;
mod host;

use core::fmt;

use qs_commands::{CommandError, RegisterError};
use qs_workbench::WorkbenchError;
use serde_json::Value;

pub use explorer::{Explorer, Finished, Rules};
pub use host::{Play, PlayContext};

/// Why a play test did not finish its level.
#[derive(Debug)]
pub enum PlayError {
    /// The project did not open.
    Open(WorkbenchError),
    /// The workbench's commands could not be registered.
    Register(RegisterError),
    /// A command was refused or failed.
    Command {
        /// The command's id.
        id: &'static str,
        /// What it was sent.
        params: Value,
        /// Why.
        error: CommandError,
    },
    /// The player died: the state digest it died in.
    Died(Value),
    /// Nothing seen was left to explore, and no level loaded: the last state digest.
    Lost(Value),
    /// No level loaded within this many moves.
    OutOfMoves(usize),
}

impl fmt::Display for PlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Open(error) => write!(f, "the project did not open: {error}"),
            Self::Register(error) => write!(f, "the commands were not registered: {error}"),
            Self::Command { id, params, error } => write!(f, "{id} {params}: {error}"),
            Self::Died(state) => write!(f, "the player died: {state}"),
            Self::Lost(state) => write!(f, "nothing seen is left to explore: {state}"),
            Self::OutOfMoves(moves) => write!(f, "the level did not end in {moves} moves"),
        }
    }
}

impl std::error::Error for PlayError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Open(error) => Some(error),
            Self::Register(error) => Some(error),
            Self::Command { error, .. } => Some(error),
            Self::Died(_) | Self::Lost(_) | Self::OutOfMoves(_) => None,
        }
    }
}
