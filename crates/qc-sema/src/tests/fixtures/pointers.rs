// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Stores and members through pointers, and the 8- and 16-bit integers, as FTEQCC compiles them
//! (`docs/spec/dialect-fteqcc.md` FTEF-2.12, FTEF-6.18, FTEF-6.19, FTEF-31.7). Each case's
//! diagnostics are the pinned FTEQCC's (2026-10-27).

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::tests::{FILE, d, helper};

pub(in crate::tests) const DEFS: &str = "struct t { float f; vector v; }; struct q { float f; __int8 b; __int8 c; \
                    __uint16 h; }; struct s { int a : 3; int b : 5; };\nt *pt; t st; q *pq; s \
                    *ps; float *p; __int64 *pl; __int64 l; __int8 *pc; __int8 c8; vector w; \
                    int i, c, x; float f; string str; s sarr[3];\n";

pub(in crate::tests) fn pointer_diags(target: &str, statement: &str) -> Vec<(Code, String)> {
    let source = format!("{target}\n{DEFS}void() g = {{ {statement} }};\n");
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(FILE, PathBuf::from("t.qc"), source.into_bytes());
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FILE],
        command_line: CommandLine::new::<&str>(&[]),
        ..ModuleInput::default()
    });
    analysis
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
}

pub(in crate::tests) fn id(statement: &str) -> Vec<(Code, String)> {
    pointer_diags("", statement)
}

pub(in crate::tests) fn pointer_fte(statement: &str) -> Vec<(Code, String)> {
    pointer_diags("#pragma target fte", statement)
}

pub(in crate::tests) fn refused(spelling: &str, op: &str) -> (Code, String) {
    d(
        Code::E0320,
        &format!(
            "Opcode \"{spelling}|{op}\" not valid for target. Consider the use of: #pragma target \
             fte"
        ),
    )
}

pub(in crate::tests) fn memgetval() -> [(Code, String); 2] {
    [helper("memgetval", "OP_LOADP_*"), refused("=", "LOADP_I")]
}

pub(in crate::tests) fn and() -> [(Code, String); 2] {
    [helper("BitandInt", "int&int"), refused("&", "BITAND_I")]
}

pub(in crate::tests) fn or() -> [(Code, String); 2] {
    [helper("BitorInt", "int|int"), refused("|", "BITOR_I")]
}

pub(in crate::tests) fn mul() -> [(Code, String); 2] {
    [helper("MulInt", "int*int"), refused("*", "MUL_I")]
}

pub(in crate::tests) fn add() -> [(Code, String); 2] {
    [helper("AddInt", "int+int"), refused("+", "ADD_I")]
}
