// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Resolution of FTEQCC's further statements and terms (`docs/spec/dialect-fteqcc.md`, FTEF-18),
//! the builtin redeclaration FTEQCC accepts (FTEF-17.9), and `#pragma autoproto` (FTEF-12.18).

use std::path::PathBuf;

use qc_diag::Code;
use qc_syntax::Dialect;

use crate::db::{Db, ModuleAnalysis};
use crate::expand::ModuleInput;
use crate::resolve::ModuleIndex;
use crate::symbol::FileId;

/// The messages of an index's diagnostics, warnings included.
pub(in crate::tests) fn coded_messages(index: &ModuleIndex) -> Vec<String> {
    index
        .diagnostics
        .iter()
        .map(|d| format!("{} {}", d.diagnostic.code.as_str(), d.diagnostic.message))
        .collect()
}

/// The module of `files` read through the preprocessor under the FTEQCC profile, with the
/// list-form `progs.src` autoprototyping `listed`.
pub(in crate::tests) fn listed_analysis(
    files: &[(&str, &str)],
    listed: Option<bool>,
) -> ModuleAnalysis {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    for (index, (name, text)) in files.iter().enumerate() {
        db.set_file(
            FileId::new(index),
            PathBuf::from(name),
            text.as_bytes().to_vec(),
        );
    }
    let input = ModuleInput {
        prelude: Vec::new(),
        compiled: (0..files.len()).map(FileId::new).collect(),
        autoproto: listed,
        ..ModuleInput::default()
    };
    ModuleAnalysis::clone(&db.analyze_module(&input))
}

/// The error codes of an analysis.
pub(in crate::tests) fn analysis_errors(analysis: &ModuleAnalysis) -> Vec<Code> {
    analysis
        .diagnostics()
        .filter(|d| d.diagnostic.code.is_error())
        .map(|d| d.diagnostic.code)
        .collect()
}
