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
