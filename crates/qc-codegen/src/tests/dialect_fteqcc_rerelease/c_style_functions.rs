// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-17 C-style function declarations: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-17.

use qc_progs::opcode::Opcode::Return;

use crate::tests::{body, fte_progs, function, global, st};

// spec FTE-17.1: a C-style definition's parameters are the names after its own
#[test]
fn c_style_parameters_are_the_functions_first_locals() {
    let p = fte_progs("float f(float x, float y) { return y; };\n");
    let f = function(&p, "f");
    assert_eq!((f.numparms, f.parm_start), (2, global(&p, "x")));
    assert_eq!(body(&p, "f")[0], st(Return, global(&p, "y"), 0, 0));
}
