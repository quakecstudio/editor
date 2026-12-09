// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-23 Parameter names: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-23.

use crate::tests::{body, gmq_progs};

// spec GMQ-23.3: an unnamed parameter is a local as any parameter, so a ninth parameter after
// it is copied from its slot to its own local as with the first named
#[test]
fn an_unnamed_parameter_is_a_local() {
    let compiled = |first: &str| {
        body(
            &gmq_progs(&format!(
                "float g; float f(int{first}, entity a, entity b, entity c, vector d, float e, \
                 float h, float i, float j) {{ g = i + j; return 1; }}\n"
            )),
            "f",
        )
    };
    let unnamed = compiled("");
    assert!(unnamed.len() > 3, "{unnamed:?}");
    assert_eq!(unnamed, compiled(" n"));
}
