// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-22 Arrays of fields: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-22.

use crate::tests::{body, fte_progs, gmq_progs};

// spec GMQ-22.3: an element of an array of fields picked inside `e.( )` is the field its index
// names, at a constant index or another, read, stored and updated as under FTEQCC on id's target
#[test]
fn a_picked_field_compiles_as_under_fteqcc() {
    let source = ".float fs[3]; entity e; float g, h;\n\
                  void() f = { g = e.(fs[0]); g = e.(fs[h]); e.(fs[h]) = 2; e.(fs[1]) += g; };\n";
    let gmqcc = body(&gmq_progs(source), "f");
    assert!(gmqcc.len() > 4, "{gmqcc:?}");
    assert_eq!(gmqcc, body(&fte_progs(source), "f"));
}
