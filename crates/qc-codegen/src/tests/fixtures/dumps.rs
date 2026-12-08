// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! The files FTEQCC's dump flags write beside the output and the file lists `dumpfilenames`
//! prints (FTEF-21.41), the global an intrinsic no definition names is (FTEF-17.22), and what
//! `annotate` prints of each function (FTEF-21.47). Each
//! expected text was read from the pinned FTEQCC (`fteqcc -Tid` with the same flags) compiling
//! the same `t.qc`; it writes no `.cfg` (its `QCC_DumpAutoCvars` never closes the file), so that
//! dump's text is the one its format strings give.

use std::path::PathBuf;

use qc_preproc::CommandLine;
use qc_sema::{Db, FileId, ModuleInput};

use crate::{Compiled, DumpFile, compile_module};

/// `t.qc`, `source`, compiled under the FTEQCC profile for the id target with `args`.
pub(in crate::tests) fn dump_build(source: &str, args: &[&str]) -> Compiled {
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        source.as_bytes().to_vec(),
    );
    let mut line = vec!["-Tid"];
    line.extend_from_slice(args);
    let input = ModuleInput {
        compiled: vec![FileId::new(0)],
        command_line: CommandLine::new(&line),
        ..ModuleInput::default()
    };
    compile_module(&mut db, &input, |_| "t.qc".to_owned()).unwrap()
}

/// The text of the dump `file` of `compiled`, `None` when it was not written.
pub(in crate::tests) fn dump(compiled: &Compiled, file: DumpFile) -> Option<String> {
    compiled
        .dumps
        .iter()
        .find(|dump| dump.file == file)
        .map(|dump| String::from_utf8(dump.bytes.clone()).unwrap())
}
