// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-14 typedef struct and member access: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-14.

use qc_diag::Code;

use crate::tests::fixtures::dialect::fte_errors;
use crate::tests::fixtures::dialect_resolution::all_codes;
use crate::tests::fixtures::initialiser_uses::{refs_to, unknown};
use crate::tests::fte_index_of;

// spec FTE-14.1: a `typedef` type name is a definition, so using the type resolves.
// spec FTE-14.2: a struct field access through an array element is a member, not a global.
#[test]
fn typedef_struct_resolves() {
    let source = "typedef struct { string mdl; float frame; } poseInfo;\n\
                  poseInfo poses[2];\n\
                  string s;\nfloat i;\n\
                  void() f = { s = poses[i].mdl; };\n";
    assert_eq!(fte_errors(source), Vec::<String>::new());
}

// spec FTE-14.1: a typedef's type name is a definition, and so is a named enum's (FTE-15.4).
#[test]
fn type_names_are_definitions() {
    let index = fte_index_of(
        "typedef struct { string mdl; } poseInfo;\nenum UpgradeType { UT_A };\n\
         void() f = { poseInfo p; UpgradeType u; float poseInfo; };\n",
    );
    let globals: Vec<&str> = index
        .defs
        .iter()
        .filter(|d| d.kind.is_global())
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(globals, ["poseInfo", "UpgradeType", "UT_A", "f"]);
    // A local of a type the model does not know is never a type mismatch, and a local named
    // like the type shadows it (FTE-22.1).
    assert_eq!(all_codes(&index), Vec::<Code>::new());
    // spec FTEF-19.74: a statement `T x;` of a name no type has is the expression `T`, an unknown
    // value, then `x` where the `;` belongs; the local is not made.
    let unknown = fte_index_of("void() f = { poseInfo p; float p; };\n");
    assert_eq!(
        all_codes(&unknown),
        [Code::E0301, Code::W0205, Code::W0313, Code::E0204]
    );
}

// spec FTE-14.2: a field of a struct the module defines is a member, not a reference, in a
// body and in an initialiser.
#[test]
fn struct_fields_are_not_references() {
    let index = fte_index_of(
        "typedef struct { string mdl; float frame; } poseInfo;\n\
         poseInfo poses[] = { { \"a\", 1 } };\n\
         float first = poses[0].frame;\n\
         void() f = { local string m = poses[0].mdl; };\n",
    );
    assert!(unknown(&index).is_empty(), "{:?}", unknown(&index));
    assert_eq!(refs_to(&index, "poses"), 2);
}
