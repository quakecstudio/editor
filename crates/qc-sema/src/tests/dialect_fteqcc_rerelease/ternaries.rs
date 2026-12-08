// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-8 Ternary conditional operator: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-8.

use crate::tests::fixtures::dialect::fte_errors;

// spec FTE-8.1: the condition and both arms of a ternary resolve.
#[test]
fn ternary_operands_resolve() {
    let source = "float a, b, c, out;\n\
                  void() f = { out = a ? b : c; };\n";
    assert_eq!(fte_errors(source), Vec::<String>::new());
}
