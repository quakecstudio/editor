// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-15 enum: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-15.

use crate::tests::fixtures::dialect::fte_errors;

// spec FTE-15.1: `enum` names become float constants that a later use resolves to.
// spec FTE-15.2: an explicit value does not change that the names are constants.
#[test]
fn enum_names_resolve() {
    let source = "enum { IT_AXE, IT_SHOTGUN, IT_KEY1 = 10, IT_KEY2 };\n\
                  float have;\n\
                  void() f = { have = IT_AXE; have = IT_KEY2; };\n";
    assert_eq!(fte_errors(source), Vec::<String>::new());
}
