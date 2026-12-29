// SPDX-License-Identifier: GPL-3.0-or-later

//! Why a window command did not run.

use qs_commands::CommandError;

/// Why a window command did not run.
#[derive(Debug)]
pub enum ShellError {
    /// Its parameters could not be written as JSON.
    Params(serde_json::Error),
    /// The command failed.
    Command(CommandError),
}

impl From<serde_json::Error> for ShellError {
    fn from(error: serde_json::Error) -> Self {
        Self::Params(error)
    }
}

impl From<CommandError> for ShellError {
    fn from(error: CommandError) -> Self {
        Self::Command(error)
    }
}

impl ShellError {
    /// Why it failed, as the toolbar says it (L-168): a failed command's own reason, without
    /// the command's id before it.
    pub(super) fn reason(&self) -> String {
        match self {
            Self::Command(CommandError::Failed { error, .. }) => error.to_string(),
            Self::Params(_) | Self::Command(_) => self.to_string(),
        }
    }
}

impl std::fmt::Display for ShellError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Params(error) => error.fmt(f),
            Self::Command(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ShellError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Params(error) => Some(error),
            Self::Command(error) => Some(error),
        }
    }
}
