// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-9 Vector member access: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-9.

use crate::tests::fixtures::dialect::fte_errors;
use crate::tests::fixtures::initialiser_uses::{refs_to, unknown};
use crate::tests::fte_index_of;

// spec FTE-9.1: a vector member `.z` is not a global field, so it is not an unknown value.
// spec FTE-13.3: `name.length` is not a global field either.
#[test]
fn member_access_is_not_an_unknown_value() {
    let source = "vector v;\nfloat arr[3];\nfloat n;\n\
                  void() f = { v.z = 1; n = arr.length; };\n";
    assert_eq!(fte_errors(source), Vec::<String>::new());
}

// spec FTE-9.1: the selector of an entity field access is a reference to the field, in a
// body and through `->` (FTE-19.2).
#[test]
fn a_member_selector_references_a_known_field() {
    let index =
        fte_index_of(".float health;\nentity e;\nvoid() f = { e.health = 1; e->health = 2; };\n");
    assert!(unknown(&index).is_empty(), "{:?}", unknown(&index));
    assert_eq!(refs_to(&index, "health"), 2);
}

// spec FTE-9.1: `.x`, `.y` and `.z` of a vector name no definition, so they are neither
// references nor unknown, even beside a field of the same name.
#[test]
fn vector_members_are_not_references() {
    let index = fte_index_of("vector v;\nvoid() f = { v.x = v.y + v.z; };\n");
    assert!(unknown(&index).is_empty(), "{:?}", unknown(&index));
    assert!(
        index
            .refs
            .iter()
            .all(|r| index.defs[r.def.index()].name == "v")
    );
}
