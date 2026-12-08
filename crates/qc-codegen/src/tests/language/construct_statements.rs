// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-22 Construct to statement mapping: the tests that pin `docs/spec/language.md`, section QC-22.

use crate::tests;
use crate::tests::progs;

// spec QC-22.3: an unused operand is 0.
#[test]
fn unused_operands_are_zero() {
    let p = progs("float a;\nvoid() f = { a = 1; return; };\n");
    let s = tests::body(&p, "f");
    assert_eq!(s[0].c, 0);
    assert_eq!((s[1].b, s[1].c), (0, 0));
}
