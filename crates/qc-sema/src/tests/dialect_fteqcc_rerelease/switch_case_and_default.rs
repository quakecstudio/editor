// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-3 switch, case and default: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-3.

use crate::tests::fixtures::dialect::fte_errors;

// spec FTE-3.1: a `switch` scrutinee, `case` values and body statements resolve.
#[test]
fn switch_resolves() {
    let source = "const float ZERO = 0;\nfloat x, out;\n\
                  void() f = { switch (x) { case ZERO: out = 1; break; default: out = 2; } };\n";
    assert_eq!(fte_errors(source), Vec::<String>::new());
}
