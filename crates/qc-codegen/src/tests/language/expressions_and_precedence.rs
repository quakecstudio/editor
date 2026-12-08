// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-15 Expressions and precedence: the tests that pin `docs/spec/language.md`, section QC-15.

use qc_progs::opcode::Opcode::{AddF, And, DivF, Done, MulF, Or, StoreF, SubF};

use crate::tests::fixtures::expressions::opcodes;
use crate::tests::{body, global, progs, st};

// spec QC-15.9, QC-21.5: operands left to right, each operator's statement after both
// operands', every result in a new temporary.
#[test]
fn operands_come_before_their_operator() {
    let p = progs("float a, b, c;\nvoid() f = { a = b + c * a - b / c; };\n");
    let (a, b, c) = (global(&p, "a"), global(&p, "b"), global(&p, "c"));
    // The first temporary is after `f`'s own global.
    let t = global(&p, "f") + 1;
    assert_eq!(
        body(&p, "f"),
        [
            st(MulF, c, a, t),
            st(AddF, b, t, t + 1),
            st(DivF, b, c, t + 2),
            st(SubF, t + 1, t + 2, t + 3),
            st(StoreF, t + 3, a, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec QC-15.10: `&&` and `||` evaluate both operands, with no branch.
#[test]
fn and_and_or_evaluate_both_sides() {
    assert_eq!(
        opcodes("float a, b, c;\nvoid() f = { a = b && c; a = b || c; };\n"),
        [StoreF, And, StoreF, Or]
    );
}
