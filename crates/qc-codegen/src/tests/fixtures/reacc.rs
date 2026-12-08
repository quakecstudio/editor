// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Reacc's syntax under FTEQCC's `-Facc` (FTEF-35): each program was compiled with the pinned
//! FTEQCC (`fteqcc -Tid -Facc`), and its progs read as these tests read ours.

use std::path::PathBuf;

use qc_preproc::CommandLine;
use qc_progs::ProgsFile;
use qc_sema::{Db, FileId, ModuleInput};

use crate::{CompileError, Compiled, compile_module};

/// `t.qc` compiled under the FTEQCC profile with `-Facc`.
pub(in crate::tests) fn reacc(source: &str) -> Result<Compiled, CompileError> {
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        source.as_bytes().to_vec(),
    );
    let input = ModuleInput {
        compiled: vec![FileId::new(0)],
        command_line: CommandLine::new(&["-Facc"]),
        ..ModuleInput::default()
    };
    compile_module(&mut db, &input, |_| "t.qc".to_owned())
}

/// The messages of a reacc program that must fail.
pub(in crate::tests) fn messages(source: &str) -> Vec<String> {
    match reacc(source) {
        Ok(_) => panic!("{source:?} compiled"),
        Err(CompileError::Diagnostics(diagnostics)) => diagnostics
            .into_iter()
            .filter(|d| d.diagnostic.code.severity() == qc_diag::Severity::Error)
            .map(|d| d.diagnostic.message)
            .collect(),
        Err(other) => panic!("{other:?}"),
    }
}

/// The progs of a reacc program that must compile.
pub(in crate::tests) fn progs(source: &str) -> ProgsFile {
    match reacc(source) {
        Ok(compiled) => compiled.progs,
        Err(error) => panic!("{source:?}: {error:?}"),
    }
}
