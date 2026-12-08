// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-13 Arrays: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-13.

use crate::tests::fixtures::dialect::fte_errors;
use crate::tests::fixtures::initialiser_uses::{refs_to, unknown};
use crate::tests::fte_index_of;

// spec FTE-13.2: an array subscript resolves its base and index names.
#[test]
fn array_subscript_resolves() {
    let source = "float arr[3];\nfloat i, out;\n\
                  void() f = { for (i = 0; i < 3; i++) out = arr[i]; };\n";
    assert_eq!(fte_errors(source), Vec::<String>::new());
}

// spec FTE-13.3: `.length` of an array names no definition.
#[test]
fn length_is_not_a_reference() {
    let index = fte_index_of("float A[] = { 1, 2 };\nconst float N = A.length - 1;\n");
    assert!(unknown(&index).is_empty(), "{:?}", unknown(&index));
    assert_eq!(refs_to(&index, "A"), 1);
}
