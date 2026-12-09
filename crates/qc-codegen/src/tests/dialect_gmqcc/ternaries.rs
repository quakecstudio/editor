// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-26 A ternary of no value: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-26.

use qc_progs::opcode::Opcode;

use crate::tests::{body, global, gmq_progs, st};

// spec GMQ-26.1: `c ? f(a) : g(b);` of two calls of no value tests `c` and runs one call
#[test]
fn a_ternary_of_no_value_runs_one_arm() {
    let out = gmq_progs(
        "void(float a) g = #3;\nvoid(float a) h = #4;\nfloat x;\n\
         void() f = { x ? g(x) : h(x); };\n",
    );
    let f = body(&out, "f");
    let (x, g, h) = (global(&out, "x"), global(&out, "g"), global(&out, "h"));
    let parm = 4;
    assert_eq!(
        f,
        [
            st(Opcode::IfNot, x, 4, 0),
            st(Opcode::StoreF, x, parm, 0),
            st(Opcode::Call1, g, 0, 0),
            st(Opcode::Goto, 3, 0, 0),
            st(Opcode::StoreF, x, parm, 0),
            st(Opcode::Call1, h, 0, 0),
            st(Opcode::Done, 0, 0, 0),
        ]
    );
}
