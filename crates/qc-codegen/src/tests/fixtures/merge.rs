// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! `#merge` and `#datafile` (FTEF-14.93 to FTEF-14.95): a program that starts from a progs it
//! merges, and the zip FTEQCC writes after the progs. Each case's messages were read from the
//! pinned FTEQCC (`fteqcc -Tid`) compiling the same files.

use qc_progs::{ProgsFile, write};

use crate::{CompileError, Compiled};

/// The bytes of `progs`.
pub(in crate::tests) fn bytes(progs: &ProgsFile) -> Vec<u8> {
    write(progs).unwrap()
}

/// The progs of a build that must compile.
pub(in crate::tests) fn progs(result: Result<Compiled, CompileError>) -> ProgsFile {
    match result {
        Ok(compiled) => compiled.progs,
        Err(error) => panic!("{error:?}"),
    }
}
