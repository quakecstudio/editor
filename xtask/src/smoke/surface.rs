// SPDX-License-Identifier: GPL-3.0-or-later

//! What a journey runs commands through: MCP, the app's socket or the headless IDE. Each
//! surface runs a command by its id with one JSON object of parameters (`docs/commands.md`).

use std::fmt;
use std::time::Duration;

use serde_json::Value;

/// Why a command gave no answer.
#[derive(Debug)]
pub(crate) enum CallError {
    /// The command refused or failed, with what it said: a precondition, a parameter or the
    /// work itself. The surface is still sound.
    Refused(String),
    /// The surface answered with a JSON-RPC error.
    Protocol(String),
    /// No answer within the time given.
    Timeout(Duration),
    /// The surface's process stopped, with its exit status.
    Exited(String),
    /// Reading or writing the surface failed.
    Transport(String),
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(why) => write!(f, "refused: {why}"),
            Self::Protocol(error) => write!(f, "protocol error: {error}"),
            Self::Timeout(wait) => write!(f, "no answer in {} s", wait.as_secs()),
            Self::Exited(status) => write!(f, "the surface stopped: {status}"),
            Self::Transport(why) => write!(f, "transport: {why}"),
        }
    }
}

/// A way to run the registry's commands.
pub(crate) trait Surface {
    /// Runs `command` with `params`, waiting at most `wait` for its answer.
    fn call(&mut self, command: &str, params: Value, wait: Duration) -> Result<Value, CallError>;
}
