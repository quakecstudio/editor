// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-8 Ternary conditional operator: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-8.

use qc_progs::opcode::Opcode::{Goto, IfNot, StoreF};

use crate::tests::{body, fte_progs, global, immediate, st};

// spec FTE-8.3: `c ? a : b` is IFNOT over the first arm's store and a GOTO over the second's,
// both to one temporary; `c ?: b` stores the condition as the first arm
#[test]
fn a_ternary_stores_either_arm_to_one_temporary() {
    let p = fte_progs("float a, b, c;\nvoid() t = { c = a ? b : 1; c = a ?: b; };\n");
    let (a, b, c) = (global(&p, "a"), global(&p, "b"), global(&p, "c"));
    let t = body(&p, "t");
    let r = t[1].b;
    assert_eq!(
        t[..5],
        [
            st(IfNot, a, 3, 0),
            st(StoreF, b, r, 0),
            st(Goto, 2, 0, 0),
            st(StoreF, immediate(&p, 1.0), r, 0),
            st(StoreF, r, c, 0),
        ]
    );
    assert_eq!(t[6], st(StoreF, a, t[6].b, 0));
    assert_eq!(t[8], st(StoreF, b, t[6].b, 0));
}
