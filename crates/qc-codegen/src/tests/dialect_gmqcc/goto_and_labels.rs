// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-19 `goto` and labels: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-19.

use qc_progs::opcode::Opcode;

use crate::tests::{body, gmq_progs, st};

// spec GMQ-19.1: `:name` is a label and `goto name;` jumps to it, before or after
#[test]
fn goto_jumps_to_its_label() {
    let out = gmq_progs(
        "float x;\nvoid f() {\n\tgoto b;\n\t:a\n\tx = 1;\n\t:b\n\tx = 2;\n\tgoto a;\n}\n",
    );
    let f = body(&out, "f");
    assert_eq!(f[0], st(Opcode::Goto, 2, 0, 0));
    assert_eq!(f[3], st(Opcode::Goto, -2, 0, 0));
}

// spec GMQ-19.2: `goto` may take a conditional choice between two labels
// spec GMQ-19.3: a computed `goto` is an `if` of the condition whose arms are `goto`s, each to
// a label read before it; a constant condition takes its one arm
#[test]
fn a_computed_goto_jumps_by_its_condition() {
    let out = gmq_progs(
        "float x;\nvoid f() {\n\t:a\n\tx = 1;\n\t:b\n\tx = 2;\n\tgoto (x) ? a : (b);\n}\n",
    );
    let f = body(&out, "f");
    assert_eq!(f[2].op, u32::from(Opcode::IfNot.number()), "{f:?}");
    assert_eq!(
        (f[2].b, f[3], f[4]),
        (2, st(Opcode::Goto, -3, 0, 0), st(Opcode::Goto, -3, 0, 0))
    );
    let constant = gmq_progs("void f() {\n\t:a\n\t:b\n\tgoto (1) ? a : b;\n}\n");
    assert_eq!(body(&constant, "f")[0], st(Opcode::Goto, 0, 0, 0));
}
