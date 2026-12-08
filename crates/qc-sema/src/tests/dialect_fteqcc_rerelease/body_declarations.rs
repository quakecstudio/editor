// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-21 Declarations and statements in a body: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-21.

use qc_diag::Code;

use crate::symbol::DefKind;
use crate::tests::fixtures::dialect_resolution::{all_codes, error_codes};
use crate::tests::fixtures::initialiser_uses::{refs_to, unknown};
use crate::tests::{fte_index_of, index_of};

// spec FTE-21.1: a local declared without `local`, mid-body, resolves.
// spec FTE-21.2: a function-variable local is not "Fields and functions must be global".
#[test]
fn bare_and_function_locals_resolve() {
    let index = fte_index_of(
        "void() touch = { };\nfloat a;\n\
         void() f = {\n\ta = 1;\n\tfloat x = a;\n\tvoid() t;\n\tt = touch;\n\tt();\n\ta = x;\n};\n",
    );
    assert_eq!(all_codes(&index), Vec::<Code>::new());
    assert!(
        index
            .defs
            .iter()
            .any(|d| d.name == "t" && d.kind == DefKind::Local)
    );
    let vanilla = index_of("void() f = { local void() t; };");
    assert_eq!(error_codes(&vanilla), [Code::E0208]);
}

// spec FTE-21.1: the names a local's initialiser uses are resolved, a value or an aggregate.
#[test]
fn local_initialisers_are_uses() {
    let index = fte_index_of(
        "float a;\nvoid() f = {\n\tfloat x = nope;\n\tvector v = { a, gone, 0 };\n};\n",
    );
    let messages: Vec<&str> = index
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.message.as_str())
        .collect();
    assert_eq!(
        messages,
        ["Unknown value \"nope\".", "Unknown value \"gone\"."]
    );
}

// spec FTE-21.2: a local of field type selects as the field it holds, so the selector is a
// reference to the local; a name that is a value but not a field is not a reference.
#[test]
fn a_field_typed_local_selector_is_a_reference() {
    let index = fte_index_of(
        ".float health;\nentity e;\nfloat plain;\n\
         void() f = { local .float fld = health; e.fld = 1; e.plain = 2; };\n",
    );
    assert!(unknown(&index).is_empty(), "{:?}", unknown(&index));
    assert_eq!(refs_to(&index, "fld"), 1);
    assert_eq!(refs_to(&index, "plain"), 0);
}
