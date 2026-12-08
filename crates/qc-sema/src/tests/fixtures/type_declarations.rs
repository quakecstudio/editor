// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! The declarations and statements FTEQCC refuses and the semantic model checks
//! (`docs/spec/dialect-fteqcc.md` FTEF-6, FTEF-9, FTEF-17, FTEF-19, FTEF-21): `break` and
//! `continue` with no loop, struct and union definitions, enums, type names used as values,
//! class members and states in classes. Each program was read through the pinned FTEQCC
//! (`cargo xtask oracles builtins`, the `types` family) first.

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::FileId;

/// The error codes of the FTEQCC file `source` read with the command line `args`, after the
/// definition `f` FTEQCC's differential binds first.
pub(in crate::tests) fn declared_errors(source: &str, args: &[&str]) -> Vec<Code> {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        format!("void() f = #5;\n{source}\n").into_bytes(),
    );
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FileId::new(0)],
        command_line: CommandLine::new(args),
        ..ModuleInput::default()
    });
    analysis
        .diagnostics()
        .map(|d| d.diagnostic.code)
        .filter(|code| code.is_error())
        .collect()
}

/// The programs of `refused` give exactly `code`, the programs of `accepted` none.
pub(in crate::tests) fn check(code: Code, refused: &[&str], accepted: &[&str]) {
    for source in refused {
        assert_eq!(declared_errors(source, &[]), [code], "{source}");
    }
    for source in accepted {
        assert_eq!(declared_errors(source, &[]), [], "{source}");
    }
}
