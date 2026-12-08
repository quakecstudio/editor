// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-17 C-style function declarations: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-17.

use qc_diag::Code;

use crate::symbol::DefKind;
use crate::tests::fixtures::dialect_resolution::{all_codes, error_codes};
use crate::tests::fixtures::type_declarations::declared_errors;
use crate::tests::fte_index_of;

// spec FTE-17.1: a C-style definition and a vanilla prototype of the same function are one
// definition of one type, which is then defined.
#[test]
fn c_style_definitions_match_vanilla_prototypes() {
    let index = fte_index_of(
        "void() InitLightStyles;\nvoid() worldspawn = { InitLightStyles(); };\n\
         void InitLightStyles() { };\n\
         float(float a, string s) g;\nfloat g(float x, string t) = { return x; };\n",
    );
    assert_eq!(all_codes(&index), Vec::<Code>::new());
    let lights: Vec<_> = index
        .defs
        .iter()
        .filter(|d| d.name == "InitLightStyles")
        .collect();
    assert_eq!(lights.len(), 1);
    assert!(lights[0].initialized);
    assert_eq!(lights[0].kind, DefKind::Function);
    // A C-style declarator of another type is a type mismatch, as in vanilla (QC-11.5), and
    // leaves the prototype undefined (QC-11.8), which a call makes an error (FTEF-17.11).
    let mismatch = fte_index_of("void() h;\nvoid h(float x) { };\nvoid() k = { h(); };\n");
    assert_eq!(error_codes(&mismatch), [Code::E0205, Code::E0211]);
}

// spec FTE-17.7: a body written without `=` defines the function and binds its parameters.
#[test]
fn bodies_without_equals_define_functions() {
    let index = fte_index_of("float out;\nvoid set(float v) { out = v; }\nvoid() g { set(1); }\n");
    assert_eq!(all_codes(&index), Vec::<Code>::new());
    let v = index.defs.iter().find(|d| d.name == "v").unwrap();
    assert_eq!(v.kind, DefKind::Param);
}

// spec FTE-17.4: a function bound to a builtin by name is defined, so it is not reported as
// undefined (QC-11.8).
#[test]
fn named_builtins_define_functions() {
    let index = fte_index_of("void(string s, ...) bprint = #0:ex_bprint;\n");
    assert_eq!(all_codes(&index), Vec::<Code>::new());
    assert!(index.defs[0].initialized);
}

// spec FTE-17.7: an array of functions is a global holding functions, with no body of its
// own, and an element may be called
#[test]
fn an_array_of_functions_needs_no_body() {
    for source in [
        "void() h = {}; void() g[2] = { h, h }; void() k = { g[0](); };",
        "void() h = {}; typedef void() fn; typedef fn fns[2]; fns g = { h, h };",
        "void() h = {}; var void() g[2] = { h, h };",
    ] {
        assert_eq!(declared_errors(source, &[]), [], "{source}");
        assert_eq!(declared_errors(source, &["-Fcaseinsens"]), [], "{source}");
    }
}

// spec FTE-17.7, FTEF-19.8: an array of functions with no initialiser has no body, each
// dimension of an array takes its own braces, and a state's next think of another function
// type is a mismatch
#[test]
fn arrays_of_functions_are_checked() {
    assert_eq!(declared_errors("void() x[2];", &[]), [Code::E0211]);
    // spec FTEF-17.23: a `var` array of functions is no constant, its bodies never checked
    assert_eq!(declared_errors("var void() x[4];", &[]), []);
    assert_eq!(
        declared_errors("#pragma flag disable qcfuncs\nfloat (*x[2])(float);", &[]),
        []
    );
    assert_eq!(
        declared_errors("void() h = {}; void() g[2][2] = { h, h, h, h };", &[]),
        [Code::E0204]
    );
    assert_eq!(
        declared_errors(
            "void() h = {}; void() g[2][2] = { { h, h }, { h, h } };",
            &[]
        ),
        []
    );
    assert_eq!(
        declared_errors("float x[2][2] = { 1, 2, 3, 4 };", &[]),
        [Code::E0204]
    );
    assert_eq!(
        declared_errors("#pragma flag disable qcfuncs\nvoid() g = [1, g] {};", &[]),
        [Code::E0309]
    );
    assert_eq!(declared_errors("void() g = [1, g] {};", &[]), []);
}
