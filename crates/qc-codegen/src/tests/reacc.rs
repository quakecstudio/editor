// SPDX-License-Identifier: GPL-3.0-or-later

//! Reacc's syntax under FTEQCC's `-Facc` (FTEF-35): each program was compiled with the pinned
//! FTEQCC (`fteqcc -Tid -Facc`), and its progs read as these tests read ours.

use std::path::PathBuf;

use qc_preproc::CommandLine;
use qc_progs::ProgsFile;
use qc_sema::{Db, FileId, ModuleInput};

use crate::{CompileError, Compiled, compile_module};

/// `t.qc` compiled under the FTEQCC profile with `-Facc`.
fn reacc(source: &str) -> Result<Compiled, CompileError> {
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

/// The progs of a reacc program that must compile.
fn progs(source: &str) -> ProgsFile {
    match reacc(source) {
        Ok(compiled) => compiled.progs,
        Err(error) => panic!("{source:?}: {error:?}"),
    }
}

// spec FTEF-35.2: under `acc` a `|` in a string is a line break, written with no mask
#[test]
fn a_pipe_in_a_string_is_a_line_break() {
    let out = progs("string s = \"a|b\";\nvoid() f = {};\n");
    assert!(out.strings.windows(4).any(|w| w == b"a\nb\0"));
    let plain = super::fte_progs("string s = \"a|b\";\nvoid() f = {};\n");
    assert!(plain.strings.windows(4).any(|w| w == b"a|b\0"));
}
