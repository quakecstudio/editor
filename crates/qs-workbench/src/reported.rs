// SPDX-License-Identifier: GPL-3.0-or-later

//! A problem a build or a check reports, as the command line, the agent and MCP read it.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::commands::Place;
use crate::{Diagnostic, Location};

/// How a reported problem's place is written (FTEF-21.44): FTEQCC's `msvcstyle`, in force
/// where the problem is, writes it as MSVC does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaceForm {
    /// `path:line:column: `.
    #[default]
    Gnu,
    /// `path(line) : `, which MSVC's IDE reads.
    Msvc,
}

impl PlaceForm {
    /// The form `flags` give a problem: [`PlaceForm::Msvc`] while `msvcstyle` is on.
    pub(crate) fn of(flags: qc_preproc::CompilerFlags) -> Self {
        if flags.has(qc_preproc::FteFlag::Msvcstyle) {
            Self::Msvc
        } else {
            Self::Gnu
        }
    }
}

/// How serious a reported problem is (QCD-1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Gravity {
    /// It stops the build.
    Error,
    /// It does not.
    Warning,
}

impl Gravity {
    /// How serious `diagnostic` is: an error stops the build, anything else does not.
    fn of(diagnostic: &Diagnostic) -> Self {
        if diagnostic.is_error() {
            Self::Error
        } else {
            Self::Warning
        }
    }
}

/// One problem a build or a check reports: where it is, when it is in a file, how serious it
/// is, its code and its message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reported {
    /// Where it is; `None` for a problem of the whole module.
    pub place: Option<Place>,
    /// How serious it is.
    pub gravity: Gravity,
    /// Its code (QCD-1.1), or `internal` for the compiler's own failure.
    pub code: String,
    /// How its place is written (FTEF-21.44).
    pub form: PlaceForm,
    /// What it says.
    pub message: String,
}

impl Reported {
    /// A problem of the whole module, at no place in a file.
    pub(crate) fn of_module(gravity: Gravity, code: &str, message: String) -> Self {
        Self {
            place: None,
            gravity,
            code: code.to_owned(),
            form: PlaceForm::Gnu,
            message,
        }
    }

    /// `diagnostic`, at `place`.
    pub(crate) fn of(diagnostic: &Diagnostic, place: Option<Place>) -> Self {
        Self {
            place,
            gravity: Gravity::of(diagnostic),
            code: diagnostic.code.as_str().to_owned(),
            form: PlaceForm::Gnu,
            message: diagnostic.message.clone(),
        }
    }
}

impl Place {
    /// Where `span` is in the file at `path`, whose text is `text`.
    pub(crate) fn of(path: &Path, text: &[u8], span: qc_ide::Span) -> Self {
        Self {
            path: path.to_path_buf(),
            start: span.start,
            end: span.end,
            location: Location::of(text, span.start),
        }
    }
}
