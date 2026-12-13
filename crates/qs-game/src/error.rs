// SPDX-License-Identifier: GPL-3.0-or-later

//! Why the game could not load, draw or run.

use std::fmt;

/// Why the game could not load, draw or run: the stage that failed and what it reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The command line asks for what the host cannot do.
    Usage(String),
    /// The install, a map or one of its files did not load.
    Load(String),
    /// A frame did not draw, or its picture did not encode.
    Draw(String),
    /// The sound device did not open.
    Sound(String),
    /// A view script did not read, or its output did not write.
    Script(String),
    /// The bridge's socket did not open.
    Bridge(String),
    /// The window did not open or stopped.
    Window(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(reason)
            | Self::Load(reason)
            | Self::Draw(reason)
            | Self::Sound(reason)
            | Self::Script(reason)
            | Self::Bridge(reason)
            | Self::Window(reason) => f.write_str(reason),
        }
    }
}

impl Error {
    /// The reason on one line, its lines joined by a space and blank ones dropped: as the host
    /// says it last on its error output, of which the IDE takes the last line (L-168). A
    /// QuakeC error's own message may end its line, as TF's `objerror` does, before the place
    /// it failed in is added.
    #[must_use]
    pub fn said(&self) -> String {
        self.to_string()
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::Error;

    // No spec statement: L-168: the reason the host stops with is said on one line, so the
    // IDE, which takes its last line, has all of it
    #[test]
    fn the_reason_is_said_on_one_line() {
        let error = Error::Load(
            "a spawn function failed: run with a gamedir of \"fortress\".\n\n, in worldspawn"
                .to_owned(),
        );
        assert_eq!(
            error.said(),
            "a spawn function failed: run with a gamedir of \"fortress\". , in worldspawn"
        );
        assert_eq!(Error::Usage("plain".to_owned()).said(), "plain");
    }
}
