// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-7 typedef of any type: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-7.

use qc_diag::Code;

use crate::tests::fixtures::type_declarations::declared_errors;

// spec FTEF-7.4: under `-Fcaseinsens` a typedef's name in another case is the type
#[test]
fn a_typedef_name_is_found_in_any_case() {
    let by_name = "typedef float t; T x;";
    assert_eq!(declared_errors(by_name, &["-Fcaseinsens"]), []);
    assert_eq!(declared_errors(by_name, &[]), [Code::E0203]);
    assert_eq!(
        declared_errors("typedef float t; typedef float T;", &["-Fcaseinsens"]),
        []
    );
}

// spec FTEF-7.5, FTEF-19.35: a typedef's declarator `(name)` is a parameter that names no type
// spec FTEF-21.22: so the typedef is "expected function arg list"
#[test]
fn a_typedef_with_a_parenthesised_name_is_refused() {
    assert_eq!(declared_errors("typedef float (t);", &[]), [Code::E0204]);
    assert_eq!(
        declared_errors("typedef float t; typedef t (u);", &[]),
        [Code::E0204]
    );
    for source in [
        "typedef void() fn; fn g = { return; };",
        "typedef void() fn; fn g = #6;",
        "typedef void() fn; typedef fn fn2; fn2 g = { return; };",
        "typedef void() fn; fn g = [1, g] {};",
    ] {
        assert_eq!(declared_errors(source, &[]), [], "{source}");
        assert_eq!(declared_errors(source, &["-Fcaseinsens"]), [], "{source}");
    }
    // Through a macro; under `-Fcaseinsens` the macro `FN` takes `fn` too (dc0e5fd).
    assert_eq!(
        declared_errors("#define FN void()\ntypedef FN fn; fn g = { return; };", &[]),
        []
    );
}

// spec FTEF-7.5: a definition of a typedef'd function type takes the typedef's parameters, a
// class member of one is a member function, a static struct member of one is no member
// compared, and a state's next function through one is checked as a `void()`
#[test]
fn a_typedef_function_type_carries_its_parameters_and_members() {
    for source in [
        "typedef void(float a) fn; fn g = { a = 1; };",
        "typedef void(float a) fn; typedef fn fn2; fn2 g = { a = 1; };",
        "typedef void() fn; class C { fn m = { return; }; };",
        "typedef void() fn; class C { virtual fn m = { return; }; };",
        "struct S { float a; }; typedef void() fn; struct S { float a; static fn m = { return; }; };",
        "typedef void() fn; fn g = [1, g] {};",
    ] {
        assert_eq!(declared_errors(source, &[]), [], "{source}");
    }
    assert_eq!(
        declared_errors(
            "#pragma flag disable qcfuncs\ntypedef void() fn; fn g = [1, g] {};",
            &[]
        ),
        [Code::E0309]
    );
    assert_eq!(
        declared_errors("typedef void(float a) fn; fn g = { b = 1; };", &[]),
        [Code::E0301]
    );
}

// spec FTEF-7.6: a value of a typedef'd function type is called as that function type, its
// value the function's return type, as the pinned FTEQCC compiles `cb_t h; if (!h(2))`
#[test]
fn a_typedefed_function_value_is_called_as_its_type() {
    assert_eq!(
        declared_errors(
            "typedef float(float) cb_t; float r;\nvoid() g = { cb_t h; if (!h(2)) r = h(3) + 1; };",
            &[]
        ),
        []
    );
}
