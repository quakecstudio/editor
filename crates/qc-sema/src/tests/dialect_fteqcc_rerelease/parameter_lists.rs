// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-18 Parameter lists: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-18.

use qc_diag::Code;

use crate::symbol::DefKind;
use crate::tests::fixtures::dialect_resolution::all_codes;
use crate::tests::fixtures::initialiser_uses::{refs_to, unknown};
use crate::tests::fte_index_of;
use crate::ty::{SimpleType, Type};

// spec FTE-18.1: a function type with `...` after named parameters is variadic and keeps the
// named ones.
#[test]
fn varargs_after_named_parameters_keep_them() {
    let index = fte_index_of("void(string s, ...) sprint = #0:ex_sprint;\n");
    let Type::Function(func) = &index.defs[0].ty else {
        panic!("not a function type");
    };
    assert!(func.variadic);
    assert_eq!(func.params, [Type::Simple(SimpleType::String)]);
}

// spec FTE-18.2: a parameter with a default value is a parameter like any other.
#[test]
fn defaulted_parameters_are_parameters() {
    let index = fte_index_of("float out;\nvoid(float k = 0) f = { out = k; };\n");
    assert_eq!(all_codes(&index), Vec::<Code>::new());
    assert!(
        index
            .defs
            .iter()
            .any(|d| d.name == "k" && d.kind == DefKind::Param)
    );
}

// spec FTE-18.3: a parameter of a named enum's type resolves in the body.
// spec FTE-15.4: a named enum declares its type name and its constants.
#[test]
fn named_enum_types_and_parameters_resolve() {
    let index = fte_index_of(
        "enum UpgradeType { UT_Health, UT_Shells };\n\
         float GetUpgradeAmount(UpgradeType Type) { if (Type == UT_Health) return 15; return 0; };\n",
    );
    assert_eq!(all_codes(&index), Vec::<Code>::new());
    assert!(index.defs.iter().any(|d| d.name == "UpgradeType"));
    assert!(index.defs.iter().any(|d| d.name == "UT_Shells"));
    assert!(
        index
            .defs
            .iter()
            .any(|d| d.name == "Type" && d.kind == DefKind::Param)
    );
}

// spec FTE-18.2: a parameter's default value names a definition, a reference to it.
#[test]
fn a_default_value_references_a_known_name() {
    let index = fte_index_of(
        "float() SUB_True = { return 1; };\n\
         void(float(entity e) predicate = (float(entity e))SUB_True) f;\n\
         void g(float x = SUB_True) { };\n",
    );
    assert!(unknown(&index).is_empty(), "{:?}", unknown(&index));
    assert_eq!(refs_to(&index, "SUB_True"), 2);
}

// spec FTE-18.2: a default value that names nothing is an unknown value.
#[test]
fn a_default_value_reports_an_unknown_name() {
    let index = fte_index_of("void(float a = missing_default) f;\n");
    assert_eq!(unknown(&index), ["Unknown value \"missing_default\"."]);
}
