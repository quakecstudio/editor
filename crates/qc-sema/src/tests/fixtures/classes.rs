// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! FTEQCC classes as values and their member functions' qualifiers
//! (`docs/spec/dialect-fteqcc.md` FTEF-9.14 to FTEF-9.16). Each program was read through the
//! pinned FTEQCC first.

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::FileId;

/// Every diagnostic of the FTEQCC file `source`, its code and message, in order.
pub(in crate::tests) fn class_messages(source: &str) -> Vec<(Code, String)> {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        format!("entity self;\n{source}\n").into_bytes(),
    );
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FileId::new(0)],
        command_line: CommandLine::new::<&str>(&[]),
        ..ModuleInput::default()
    });
    analysis
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
}
