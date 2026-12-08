// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Expressions, operators, assignment, calls and conditions: QC-15 to QC-19 and the expression
//! errors QCD-4.2 to QCD-4.7.

use qc_diag::Code;
use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::Done;

use crate::CompileError;
use crate::tests::{body, compile_source, progs};

/// The opcodes of `f`'s body, `DONE` excluded.
pub(in crate::tests) fn opcodes(source: &str) -> Vec<Opcode> {
    let p = progs(source);
    body(&p, "f")
        .iter()
        .filter_map(|s| Opcode::from_number(s.op))
        .filter(|op| *op != Done)
        .collect()
}

/// The code of the first error of a program that must not compile.
pub(in crate::tests) fn first_code(source: &str) -> Code {
    match compile_source(source) {
        Err(CompileError::Diagnostics(d)) => d[0].diagnostic.code,
        other => panic!("{source:?}: {other:?}"),
    }
}
