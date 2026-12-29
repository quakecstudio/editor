// SPDX-License-Identifier: GPL-3.0-or-later

//! The project's problems, as the Problems panel lists them.

use std::path::PathBuf;

use qc_ide::{AnalysisHost, Diagnostic};
use qc_project::Loader;

use crate::Location;
#[cfg(doc)]
use crate::Workbench;

/// One problem the Problems panel lists: a diagnostic, the file it is in and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The file, as the project graph names it.
    pub path: PathBuf,
    /// Where its span starts.
    pub location: Location,
    /// The diagnostic.
    pub diagnostic: Diagnostic,
}

/// Every diagnostic `host` has, as [`Workbench::problems`] lists them.
pub(crate) fn problems<L: Loader>(host: &mut AnalysisHost<L>) -> Vec<Problem> {
    let mut out = Vec::new();
    for (path, diagnostics) in host.all_diagnostics() {
        let text = host.text(&path).unwrap_or_default();
        for diagnostic in diagnostics {
            out.push(Problem {
                path: path.clone(),
                location: Location::of(&text, diagnostic.span.start),
                diagnostic,
            });
        }
    }
    out
}
