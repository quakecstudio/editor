// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! A builtin initialised again, compared as FTEQCC compares it
//! (`docs/spec/dialect-fteqcc-rerelease.md` FTE-23.17, `docs/spec/dialect-fteqcc.md` FTEF-17.10).

use std::path::PathBuf;

use qc_diag::Code;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::FileId;
use crate::tests::fte_index_of;

/// The error codes of `source` resolved under the FTEQCC dialect.
pub(in crate::tests) fn fte_errors(source: &str) -> Vec<Code> {
    fte_index_of(source)
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.code)
        .filter(|code| code.is_error())
        .collect()
}

/// The error codes of the one-file module `source` read through the preprocessor under the
/// FTEQCC dialect, as the compiler reads it.
pub(in crate::tests) fn fte_analysis_errors(source: &str) -> Vec<Code> {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        source.as_bytes().to_vec(),
    );
    let input = ModuleInput {
        compiled: vec![FileId::new(0)],
        ..ModuleInput::default()
    };
    db.analyze_module(&input)
        .diagnostics()
        .map(|d| d.diagnostic.code)
        .filter(|code| code.is_error())
        .collect()
}
