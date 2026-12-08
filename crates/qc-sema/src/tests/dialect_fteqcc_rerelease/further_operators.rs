// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-19 Further operators: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-19.

use crate::tests::fte_index_of;

// spec FTE-19.4: the operand of a prefix operator is a value use.
// spec FTE-19.6: the operand of a cast is a value use.
#[test]
fn prefix_and_cast_operands_are_uses() {
    let index = fte_index_of("float a;\nvoid() f = { a = -nope; a = (float) gone; a = ~a; };\n");
    let messages: Vec<&str> = index
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.message.as_str())
        .collect();
    // `nope` is then a `variant` (FTEF-19.69), which `-` does not take.
    assert_eq!(
        messages,
        [
            "Unknown value \"nope\".",
            "Unknown value \"gone\".",
            "type mismatch for -"
        ]
    );
}

// spec FTE-19.5: both operands of `a -1` are resolved.
#[test]
fn negative_number_subtraction_resolves_its_operand() {
    let index = fte_index_of("float a;\nvoid() f = { a = nope -1; };\n");
    let messages: Vec<&str> = index
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.message.as_str())
        .collect();
    assert_eq!(messages, ["Unknown value \"nope\"."]);
}
