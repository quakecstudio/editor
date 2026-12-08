// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-5 Increment and decrement operators: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-5.

use qc_progs::opcode::Opcode::{AddF, Done, StoreF};

use crate::tests::{body, fte_progs, global, immediate, st};

// spec FTE-5.3: `x++` copies the old value to a temporary, stores the temporary plus 1 back,
// and is the old value; a `x--` whose value is not read is one ADD_F (FTEF-29.13), as the
// pinned FTEQCC writes both
#[test]
fn postfix_increment_is_the_old_value() {
    let p = fte_progs("float a, b;\nvoid() t = { b = a++; a--; };\n");
    let (a, b) = (global(&p, "a"), global(&p, "b"));
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, a, t[0].b, 0));
    assert_eq!(t[1], st(AddF, t[0].b, immediate(&p, 1.0), a));
    assert_eq!(t[2], st(StoreF, t[0].b, b, 0));
    assert_eq!(t[3], st(AddF, a, immediate(&p, -1.0), a));
    assert_eq!(t[4], st(Done, 0, 0, 0));
}
