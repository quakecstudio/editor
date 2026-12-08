// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! FTEQCC's two autoprototyping passes as the semantic model reads them
//! (`docs/spec/dialect-fteqcc.md` FTEF-12.18 to FTEF-12.20), and the names it finds in any case
//! under `-Fcaseinsens` (FTEF-19.33, FTEF-19.34). Each program is also a case of the two-pass
//! and case-insensitive families of `cargo xtask oracles builtins`, which compare the outcome
//! with the pinned FTEQCC.

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::FileId;

/// The diagnostics of the FTEQCC module of `files`, compiled in order and read with the command
/// line `args`.
pub(in crate::tests) fn passes_module(files: &[&str], args: &[&str]) -> Vec<(Code, String)> {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    let mut compiled = Vec::new();
    for (index, text) in files.iter().enumerate() {
        let id = FileId::new(index);
        db.set_file(
            id,
            PathBuf::from(format!("f{index}.qc")),
            text.as_bytes().to_vec(),
        );
        compiled.push(id);
    }
    let analysis = db.analyze_module(&ModuleInput {
        compiled,
        command_line: CommandLine::new(args),
        ..ModuleInput::default()
    });
    analysis
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
}

/// The codes of every diagnostic of the one file `source` read with the options `args`.
pub(in crate::tests) fn module_codes_with(source: &str, args: &[&str]) -> Vec<Code> {
    passes_module(&[source], args)
        .into_iter()
        .map(|(code, _)| code)
        .collect()
}

/// The codes of the errors of the one file `source` read with the options `args`.
pub(in crate::tests) fn errors_with(source: &str, args: &[&str]) -> Vec<Code> {
    module_codes_with(source, args)
        .into_iter()
        .filter(|code| code.is_error())
        .collect()
}

/// The codes of the errors of the one file `source`.
pub(in crate::tests) fn passes_errors(source: &str) -> Vec<Code> {
    errors_with(source, &[])
}
