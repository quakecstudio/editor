// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-13 Variadic arguments: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-13.

use qc_progs::opcode::Opcode;

use crate::tests::{body, global, gmq_progs, immediate, st};

// spec GMQ-13.3: a function that names its count takes its fixed parameters' number from the
// passed count, and a call of it passes the count of all its arguments
#[test]
fn a_named_count_is_passed_and_read() {
    let out = gmq_progs(
        "void nbva(float a, string...count) { if (count == 3) a = 1; }\n\
         void f() { nbva(1, \"Hello\", \"You\", \"There\"); }\n",
    );
    let count = global(&out, "__va_count");
    let nbva = body(&out, "nbva");
    assert_eq!(nbva[0].op, u32::from(Opcode::SubF.number()));
    assert_eq!((nbva[0].a, nbva[0].b), (count, immediate(&out, 1.0)));
    let f = body(&out, "f");
    assert_eq!(f[4], st(Opcode::StoreF, immediate(&out, 4.0), count, 0));
    assert_eq!(f[5], st(Opcode::Call4, global(&out, "nbva"), 0, 0));
}

// spec GMQ-13.1: `...(i, string)` in a loop up to the count reads the variadic argument `i`,
// by the function's `__va_list` getter at `i * 3` divided by 3
#[test]
fn a_variadic_argument_is_read_by_its_index() {
    let out = gmq_progs(
        "void print(string s) = #1;\n\
         void f(float a, string...count) { float i; for (i = 0; i < count; ++i) print(...(i, string)); }\n",
    );
    let f = body(&out, "f");
    let three = immediate(&out, 3.0);
    let at = f
        .iter()
        .position(|s| s.op == u32::from(Opcode::MulF.number()))
        .unwrap();
    assert_eq!(f[at].b, three);
    assert_eq!(f[at + 1], st(Opcode::DivF, f[at].c, three, 4));
    assert_eq!(
        f[at + 2],
        st(Opcode::Call1, global(&out, "ArrayGet*__va_list"), 0, 0)
    );
    assert_eq!(f[at + 3], st(Opcode::StoreF, 1, 4, 0));
}
