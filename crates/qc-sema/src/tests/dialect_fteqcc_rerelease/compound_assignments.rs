// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-6 Compound assignment operators: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-6.

use crate::tests::fixtures::dialect::fte_errors;
use crate::tests::fte_index_of;

// spec FTE-6.1: a compound assignment resolves its lvalue and right side.
#[test]
fn compound_assignment_resolves() {
    let source = "float a, b;\nvoid() f = { a += b; a *= 2; };\n";
    assert_eq!(fte_errors(source), Vec::<String>::new());
}

// spec FTE-6.1: both sides of a compound assignment are value uses, so an unknown name in
// either is reported.
#[test]
fn compound_assignment_operands_are_uses() {
    let index = fte_index_of("float a;\nvoid() f = { a += nope; missing |= a; };\n");
    let messages: Vec<&str> = index
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.message.as_str())
        .collect();
    // `missing` is then a `variant` (FTEF-19.69), which `|=` does not take.
    assert_eq!(
        messages,
        [
            "Unknown value \"nope\".",
            "Unknown value \"missing\".",
            "Type mismatch on assignment. __variant |= __variant is not supported"
        ]
    );
    assert_eq!(index.refs.len(), 2);
}
