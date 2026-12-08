// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-10 const declarations: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-10.

use crate::tests::fixtures::dialect::fte_errors;
use crate::tests::fixtures::initialiser_uses::{def_named, unknown};
use crate::tests::fte_index_of;

// spec FTE-10.1: a `const` global is a definition a later use resolves to.
// spec FTE-11.1: a `var` global is a definition.
// spec FTE-12.1: a `nosave` global is a definition.
#[test]
fn qualified_globals_resolve() {
    let source = "const float A = 1;\n\
                  var float num = 0;\n\
                  nosave float flag;\n\
                  void() f = { num = A; flag = num; };\n";
    assert_eq!(fte_errors(source), Vec::<String>::new());
}

// spec FTE-10.2: a `const` may initialise another `const`, which resolves to the first.
#[test]
fn const_initialises_const() {
    let source = "const float A = 2;\nconst float B = A;\nvoid() f = { A;\nB; };\n";
    assert_eq!(fte_errors(source), Vec::<String>::new());
}

// spec FTE-10.2: a `const` initialised from another names it, so the use is a reference at
// the name in the initialiser.
#[test]
fn a_global_initialiser_references_a_known_name() {
    let source = "const float A = 1;\nconst float B = A;\n";
    let index = fte_index_of(source);
    assert!(unknown(&index).is_empty(), "{:?}", unknown(&index));
    let a = def_named(&index, "A");
    let uses = index.references(a, false);
    assert_eq!(uses.len(), 1);
    assert_eq!(uses[0].span.start, source.rfind('A').unwrap());
}

// spec FTE-10.2: a name in a global initialiser that names nothing is an unknown value.
#[test]
fn a_global_initialiser_reports_an_unknown_name() {
    let index = fte_index_of("const float B = NOPE + 1;\n");
    assert_eq!(unknown(&index), ["Unknown value \"NOPE\"."]);
}

// spec FTE-10.2: an initialiser is resolved where it is, so a name declared after it is not
// yet known; an aggregate's elements are uses too (FTE-13.1).
#[test]
fn a_global_initialiser_sees_only_earlier_names() {
    let index = fte_index_of("float A[] = { B, C };\nfloat B;\n");
    assert_eq!(
        unknown(&index),
        ["Unknown value \"B\".", "Unknown value \"C\"."]
    );
}
