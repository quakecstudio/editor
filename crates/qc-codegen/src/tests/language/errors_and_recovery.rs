// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-24 Errors and recovery: the tests that pin `docs/spec/language.md`, section QC-24.

use crate::tests;

// spec QC-24.6: a program the semantic model refuses is not compiled.
#[test]
fn a_semantic_error_stops_the_build() {
    assert_eq!(tests::errors("void() f;\n"), ["function f was not defined"]);
}
