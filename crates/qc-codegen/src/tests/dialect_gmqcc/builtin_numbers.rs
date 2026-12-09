// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-15 Builtin numbers: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-15.

use crate::tests::{function, gmq_std_progs};

// spec GMQ-15.1: a builtin's number written as an expression is the number it folds to
#[test]
fn a_builtin_number_is_its_expressions_value() {
    let out = gmq_std_progs("const float N = 3;\nvoid a() = #2-1;\nvoid b() = #N * 2;\n");
    assert_eq!(function(&out, "a").first_statement, -1);
    assert_eq!(function(&out, "b").first_statement, -6);
}

// spec GMQ-15.2: a float number is truncated to an integer
#[test]
fn a_fractional_builtin_number_is_truncated() {
    let out = gmq_std_progs("void a() = #2.7 + 0;\n");
    assert_eq!(function(&out, "a").first_statement, -2);
}
