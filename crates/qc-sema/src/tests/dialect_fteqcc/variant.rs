// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-11 The __variant type: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-11.

use crate::tests::diags;

// spec FTEF-11.4: a `__variant` target differs from a pointer or function target
#[test]
fn variant_pointers_against_pointer_targets() {
    let messages = |statement: &str| -> Vec<String> {
        diags(&format!(
            "float **p; __variant *q; __variant **t; void() *r; string *s;\n\
             void() g = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    assert_eq!(
        messages("q = p;"),
        ["Implicit cast from float** to __variant*"]
    );
    assert_eq!(
        messages("q = r;"),
        ["Implicit cast from void()* to __variant*"]
    );
    assert_eq!(
        messages("p = q;"),
        ["Implicit cast from __variant* to float**"]
    );
    assert!(messages("t = p;").is_empty());
    assert!(messages("q = s;").is_empty());
}
