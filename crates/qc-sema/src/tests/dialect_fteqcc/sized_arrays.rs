// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-5 Arrays with a declared size and multiple dimensions: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-5.

use qc_diag::Code;

use crate::tests::fixtures::aggregates::aggregate_messages;
use crate::tests::{d, diags};

// spec FTEF-5.3: an array with no size has as many elements as its braces hold, braced ones
// included
#[test]
fn an_unsized_array_counts_its_braced_elements() {
    assert_eq!(
        aggregate_messages(
            "#pragma target fte\nstruct S { float a; }; S sa[] = { {1}, {2} }; float x; void() g = \
             { x = sa[2].a; };"
        ),
        [d(
            Code::W0249,
            "(constant) array index out of bounds (0 <= 2 < 2)"
        )]
    );
}

// spec FTEF-5.6: each index of an array of two dimensions is checked against its own size, a
// row's `length` is its size, and a subscript of a row reads its member array
#[test]
fn each_dimension_of_an_array_checks_its_own_bounds() {
    let messages = |statement: &str| -> Vec<String> {
        diags(&format!(
            "float g[2][3]; float k;\nvoid() f = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let out = |i: u32, of: u32| format!("(constant) array index out of bounds (0 <= {i} < {of})");
    assert_eq!(messages("k = g[1][2];"), Vec::<String>::new());
    assert_eq!(messages("k = g[0][5];"), [out(5, 3)]);
    assert_eq!(messages("k = g[2][0];"), [out(2, 2)]);
    assert_eq!(messages("k = g[2][3];"), [out(2, 2), out(3, 3)]);
}
