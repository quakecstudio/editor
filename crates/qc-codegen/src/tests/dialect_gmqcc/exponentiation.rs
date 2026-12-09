// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-25 Exponentiation's code: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-25.

use qc_progs::opcode::Opcode;

use crate::tests::{body, global, gmq_progs, immediate, st};

const POW: &str = "float(float a, float b) pow = #15;\nvoid(float f) show = #1;\n";

// spec GMQ-25.2: `**` of two constants is the constant `powf` gives
#[test]
fn two_constants_fold() {
    let out = gmq_progs(&format!("{POW}void f() {{ show(10 ** 2); }}\n"));
    let f = body(&out, "f");
    assert_eq!(f[0], st(Opcode::StoreF, immediate(&out, 100.0), 4, 0));
    assert!(f.iter().all(|s| s.a != global(&out, "pow")));
}

// spec GMQ-25.3: any other `a ** b` calls the builtin `pow` with `a` and `b`
#[test]
fn a_variable_calls_the_builtin_pow() {
    let out = gmq_progs(&format!("{POW}float x;\nvoid f() {{ show(x ** 2); }}\n"));
    let f = body(&out, "f");
    assert!(
        f.iter()
            .any(|s| s.op == Opcode::Call2 as u32 && s.a == global(&out, "pow"))
    );
}
