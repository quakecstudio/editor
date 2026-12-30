// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/com_mesh.c, Mod_LoadQ1Model, Mod_LoadQ2Model, Mod_LoadKingpinModel, Mod_ParseIQMMeshModel, Mod_ParseMD5Anim, Mod_InsertEvent
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_model.c, Mod_LoadModelWorker

//! What FTE prints about a model's files (FTEMDL-4).

use core::fmt;

/// What stands for the model's name in a [`Message`].
const NAME: &str = "{}";
/// What stands for the word of the file that a [`Message`] is about.
const WORD: &str = "{?}";
/// The colours that FTE prints an error and a warning in.
const ERROR_COLOUR: &str = "^&C0";
const WARNING_COLOUR: &str = "^&E0";

/// How bad what a message says is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Severity {
    Plain,
    Warning,
    Error,
}

/// A line that FTE prints about a model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    severity: Severity,
    text: &'static str,
    word: Vec<u8>,
}

impl Message {
    pub(super) const fn new(severity: Severity, text: &'static str) -> Self {
        Self {
            severity,
            text,
            word: Vec::new(),
        }
    }

    pub(super) fn about(mut self, word: impl Into<Vec<u8>>) -> Self {
        self.word = word.into();
        self
    }

    /// The line, with the name of the model.
    #[must_use]
    pub fn line(&self, name: &str) -> Vec<u8> {
        let colour = match self.severity {
            Severity::Plain => "",
            Severity::Warning => WARNING_COLOUR,
            Severity::Error => ERROR_COLOUR,
        };
        let text = self.text.replace(NAME, name);
        let mut line = colour.as_bytes().to_vec();
        match text.split_once(WORD) {
            Some((before, after)) => {
                line.extend_from_slice(before.as_bytes());
                line.extend_from_slice(&self.word);
                line.extend_from_slice(after.as_bytes());
            }
            None => line.extend_from_slice(text.as_bytes()),
        }
        line.push(b'\n');
        line
    }
}

/// Why a model is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelError {
    /// FTE prints this.
    Refused(Message),
    /// The file ends before what it says it has. FTE does not look, and reads what follows it in
    /// memory (FTEMDL-4.2).
    Truncated,
}

impl ModelError {
    /// The line that is printed, with the name of the model.
    #[must_use]
    pub fn line(&self, name: &str) -> Vec<u8> {
        match self {
            Self::Refused(message) => message.line(name),
            Self::Truncated => Message::new(Severity::Error, "{} is truncated").line(name),
        }
    }

    pub(super) const fn plain(text: &'static str) -> Self {
        Self::Refused(Message::new(Severity::Plain, text))
    }

    pub(super) const fn error(text: &'static str) -> Self {
        Self::Refused(Message::new(Severity::Error, text))
    }

    /// An error about a word of the file, which is where the text has `{?}`.
    pub(super) fn error_about(text: &'static str, word: impl Into<Vec<u8>>) -> Self {
        Self::Refused(Message::new(Severity::Error, text).about(word))
    }
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(String::from_utf8_lossy(&self.line("the model")).trim_end())
    }
}

impl core::error::Error for ModelError {}
