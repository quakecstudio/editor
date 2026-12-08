// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Opcodes the target lacks, as FTEQCC emulates or refuses them (`docs/spec/dialect-fteqcc.md`
//! FTEF-27). Each case's diagnostics are the pinned FTEQCC's on the standard target
//! (2026-10-27); a warning its settings make an error is `E0125` (F313).

use qc_diag::Code;

use crate::tests::{d, diags};

pub(in crate::tests) fn typed(statements: &str) -> Vec<(Code, String)> {
    diags(&format!(
        "void() g = {{ local float a; local vector v; local float *p; local float *q; \
         local int *r; local void *w; local int i; local __uint32 u; {statements} }};\n"
    ))
}

pub(in crate::tests) const ADD_I: &str =
    "Opcode \"+|ADD_I\" not valid for target. Consider the use of: #pragma target fte";

pub(in crate::tests) const MEMGETVAL: &str =
    "memgetval function not defined: cannot emulate OP_LOADP_*";

pub(in crate::tests) fn loadp(name: &str) -> (Code, String) {
    d(
        Code::E0320,
        &format!(
            "Opcode \"=|{name}\" not valid for target. Consider the use of: #pragma target fte"
        ),
    )
}

pub(in crate::tests) const BITAND_I: &str =
    "Opcode \"&|BITAND_I\" not valid for target. Consider the use of: #pragma target fte";

pub(in crate::tests) const BITOR_I: &str =
    "Opcode \"||BITOR_I\" not valid for target. Consider the use of: #pragma target fte";

pub(in crate::tests) const DIV_I: &str =
    "Opcode \"/|DIV_I\" not valid for target. Consider the use of: #pragma target fte";

pub(in crate::tests) const SUB_I: &str =
    "Opcode \"-|SUB_I\" not valid for target. Consider the use of: #pragma target fte";

pub(in crate::tests) const MUL_I: &str =
    "Opcode \"*|MUL_I\" not valid for target. Consider the use of: #pragma target fte";

pub(in crate::tests) fn unable(op: &str) -> (Code, String) {
    d(
        Code::E0345,
        &format!("Unable to generate statements at global scope ({op})."),
    )
}
