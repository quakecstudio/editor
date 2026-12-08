// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Expressions as id's `qcc` checks them (`docs/spec/language.md` QC-16, QC-18). Each case's
//! diagnostic is the pinned `qcc`'s (2026-10-27).

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::tests::FILE;

/// The diagnostics of a body holding `statement`, under the vanilla profile.
pub(in crate::tests) fn vanilla_body(statement: &str) -> Vec<(Code, String)> {
    let source = format!(
        "float a; vector v; string s; entity e; .float fl; void(float x) f1;\n\
         void(...) va = {{}};\nvoid() g = {{ {statement} }};\nvoid(float x) f1 = {{}};\n"
    );
    let mut db = Db::new();
    db.set_dialect(Dialect::Vanilla);
    db.set_file(FILE, PathBuf::from("t.qc"), source.into_bytes());
    db.analyze_module(&ModuleInput {
        compiled: vec![FILE],
        command_line: CommandLine::new::<&str>(&[]),
        ..ModuleInput::default()
    })
    .diagnostics()
    .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
    .collect()
}

/// The diagnostics of the vanilla program `source`.
pub(in crate::tests) fn vanilla_diags(source: &str) -> Vec<(Code, String)> {
    let mut db = Db::new();
    db.set_dialect(Dialect::Vanilla);
    db.set_file(FILE, PathBuf::from("t.qc"), source.as_bytes().to_vec());
    db.analyze_module(&ModuleInput {
        compiled: vec![FILE],
        command_line: CommandLine::new::<&str>(&[]),
        ..ModuleInput::default()
    })
    .diagnostics()
    .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
    .collect()
}
