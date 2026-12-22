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
    /// The command panicked, with what it said. The session caught it and goes on, so to a caller
    /// it looks like a refusal; to the smoke test it is a crash.
    Panicked(String),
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
            Self::Panicked(why) => write!(f, "panicked: {why}"),
            Self::Protocol(error) => write!(f, "protocol error: {error}"),
            Self::Timeout(wait) => write!(f, "no answer in {} s", wait.as_secs()),
            Self::Exited(status) => write!(f, "the surface stopped: {status}"),
            Self::Transport(why) => write!(f, "transport: {why}"),
        }
    }
}

/// What the text of a command that panicked holds: the session's own words for a panic it caught
/// (`CommandError::Panicked`), and the default panic hook's, on the standard error of a process
/// that ends with a failure of its own.
const PANICS: [&str; 2] = [" hit an internal error: ", ") panicked at "];

impl CallError {
    /// The error a command answered with, `text`: a panic, or a refusal.
    pub(crate) fn answered(text: String) -> Self {
        if PANICS.iter().any(|panic| text.contains(panic)) {
            Self::Panicked(text)
        } else {
            Self::Refused(text)
        }
    }
}

/// A way to run the registry's commands.
pub(crate) trait Surface {
    /// Runs `command` with `params`, waiting at most `wait` for its answer.
    fn call(&mut self, command: &str, params: Value, wait: Duration) -> Result<Value, CallError>;

    /// Stops what runs the commands, before another is started in its place: two apps on one home
    /// folder are one, the second handing its project to the first. Nothing by default, where each
    /// is a process that shares nothing.
    fn stop(&mut self) {}
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use qs_commands::{CommandError, CommandId};

    use super::*;

    // No spec statement: L-254, a command that panics fails the sweep on every surface, though the
    // session catches the panic and answers with it as it answers a refusal
    #[test]
    fn a_panic_is_no_refusal() {
        let caught = CommandError::Panicked {
            command: CommandId::new("checkpoint.list").unwrap(),
            message: "broken by hand".to_owned(),
        };
        for text in [
            caught.to_string(),
            "thread 'main' (3295680) panicked at crates/x.rs:1:1:\nbroken by hand".to_owned(),
        ] {
            assert!(
                matches!(CallError::answered(text.clone()), CallError::Panicked(_)),
                "{text}"
            );
        }
        let refused = CallError::answered("checkpoint.restore failed: no checkpoint 0".to_owned());
        assert!(matches!(refused, CallError::Refused(_)));
    }
}
