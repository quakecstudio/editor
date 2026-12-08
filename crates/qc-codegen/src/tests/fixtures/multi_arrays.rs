// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Arrays of more than one dimension, `docs/spec/dialect-fteqcc.md` FTEF-5.6 to FTEF-5.8, on the
//! standard target. Each opcode list and record list was read from the pinned FTEQCC
//! (fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e, `-Tid`) on 2026-11-22, compiling the
//! same program.

use qc_progs::ProgsFile;

use crate::tests::body;

/// The opcodes of the function `name`'s body.
pub(in crate::tests) fn multi_array_ops(progs: &ProgsFile, name: &str) -> Vec<u32> {
    body(progs, name).iter().map(|s| s.op).collect()
}
