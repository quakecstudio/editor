// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! FTEQCC's keywords as the whole profile reads them, through the preprocessor's marks, the
//! parser and the resolver (`docs/spec/dialect-fteqcc.md` FTEF-20).

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::FileId;

/// The diagnostics of the FTEQCC files `sources`, compiled in order, read with the command line
/// `args`.
pub(in crate::tests) fn analysed_files(sources: &[&str], args: &[&str]) -> Vec<(Code, String)> {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    for (index, source) in sources.iter().enumerate() {
        db.set_file(
            FileId::new(index),
            PathBuf::from(format!("t{index}.qc")),
            source.as_bytes().to_vec(),
        );
    }
    let analysis = db.analyze_module(&ModuleInput {
        compiled: (0..sources.len()).map(FileId::new).collect(),
        command_line: CommandLine::new(args),
        ..ModuleInput::default()
    });
    analysis
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
}

/// The diagnostics of the FTEQCC file `source` read with the command line `args`.
pub(in crate::tests) fn keyword_analysed(source: &str, args: &[&str]) -> Vec<(Code, String)> {
    analysed_files(&[source], args)
}

/// The codes of the errors of `source` read with `args`.
pub(in crate::tests) fn keyword_errors(source: &str, args: &[&str]) -> Vec<Code> {
    keyword_analysed(source, args)
        .into_iter()
        .map(|(code, _)| code)
        .filter(|code| code.is_error())
        .collect()
}
