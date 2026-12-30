// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-19 Definitions as FTEQCC makes them: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-19.

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::lower::LiteralValue;
use crate::resolve::ModuleIndex;
use crate::symbol::{DefId, FileId};
use crate::tests::fixtures::aggregates::aggregate_messages;
use crate::tests::fixtures::casts::codes;
use crate::tests::fixtures::definitions::{
    diagnostics, fte_codes, fte_messages, index_codes, vanilla_codes,
};
use crate::tests::fixtures::dialect_full::defs_named;
use crate::tests::fixtures::passes::{errors_with, module_codes_with, passes_errors};
use crate::tests::fixtures::properties::{analysis_inside, db_of, ids, index_inside, input};
use crate::tests::fixtures::shapes::def;
use crate::tests::fixtures::statements::lined;
use crate::tests::fixtures::type_declarations::{check, declared_errors};
use crate::tests::{
    ModuleSpec, analysed, d, diags, errors, fte_index_of, fte_index_of as index, index_of,
    messages, nth_offset, one, resolve,
};

fn missing_semicolon() -> (Code, String) {
    d(Code::W0203, "Missing semicolon at end of definition")
}

// spec FTEF-19.47: an element past an array's size or a struct's members is left to what reads
// on: at a global's top level not a type, inside braces "expected }", at a local's a statement
#[test]
fn an_element_past_the_end_is_left_over() {
    let not_a_type = |token: &str| {
        vec![
            missing_semicolon(),
            d(Code::E0203, &format!("\"{token}\" is not a type")),
        ]
    };
    assert_eq!(
        aggregate_messages("float x[2] = {1, 2, 3};"),
        not_a_type("3")
    );
    assert_eq!(
        aggregate_messages("float x[2] = {1, 2, 3, 4};"),
        not_a_type("3")
    );
    assert_eq!(
        aggregate_messages("struct S { float a; }; S x = {1, 2};"),
        not_a_type("2")
    );
    assert_eq!(
        aggregate_messages("struct S { float a, b; } x = { 1, 2, 3 };"),
        not_a_type("3")
    );
    assert_eq!(
        aggregate_messages("float x[2][2] = {{1, 2, 3}, {3, 4}};"),
        [d(Code::E0204, "expected }, found 3")]
    );
    assert_eq!(
        aggregate_messages("struct S { float a; vector v; } x = { 1, {1, 2, 3, 4} };"),
        [d(Code::E0204, "expected }, found 4")]
    );
    assert_eq!(
        aggregate_messages("struct S { float a; }; void() g = { local S x = {1, 2}; };"),
        [
            missing_semicolon(),
            d(Code::W0204, "Statement does not do anything"),
            d(Code::E0204, "expected ;, found }"),
        ]
    );
    for source in [
        "float x[2] = {1, 2,};",
        "struct S { float a, b; } x = { 1 };",
        "string x[] = {\"a\", \"b\"};",
        "struct S { float a; vector v; } x = { 1, {1, 2, 3} };",
        "struct S { float a[2]; } x = { {1, 2} };",
        "struct S { float a; }; struct T { S s; } x = { {1} };",
        "struct P { float a; }; struct S : P { float b; } x = { };",
    ] {
        assert_eq!(aggregate_messages(source), [], "{source}");
    }
}

// spec FTEF-19.47: each value is read as a definition's value, cast to its element's type
#[test]
fn each_element_value_is_cast() {
    assert_eq!(
        aggregate_messages("float x[2] = {\"a\", 1};"),
        [d(Code::E0213, "Cannot cast from string to float")]
    );
    assert_eq!(
        aggregate_messages("void() g = { local float x[2] = {1, \"a\"}; };"),
        [d(Code::E0213, "Cannot cast from string to float")]
    );
    let lax = d(Code::W0220, "Implicit cast from float to vector");
    assert_eq!(
        aggregate_messages("vector x[2] = {1, 2};"),
        [lax.clone(), lax.clone()]
    );
    assert_eq!(
        aggregate_messages("struct S { float a; vector v; } x = { 1, 1, 2, 3 };"),
        [
            lax,
            missing_semicolon(),
            d(Code::E0203, "\"2\" is not a type")
        ]
    );
    assert_eq!(
        aggregate_messages("struct S { string s; } x = { 1 };"),
        [d(Code::E0213, "Cannot cast from float to string")]
    );
    assert_eq!(
        aggregate_messages("float y; float x[2] = {y, 1};"),
        [d(Code::E0214, "initializer for 'x' is not constant")]
    );
    assert_eq!(
        aggregate_messages("float y = 2; void() g = { local float x[2] = {y, 1}; };"),
        []
    );
}

// spec FTEF-19.47: an array member takes its own braces, a struct member is cast from a value,
// a struct with a parent takes designated members only, and a union one element
// spec QCD-3.59: E0354 "inherited structs must use designated initialisers"
// spec QCD-3.60: E0355 "member U.M was already ininitialised"
#[test]
fn members_are_read_by_their_kind() {
    assert_eq!(
        aggregate_messages("struct S { float a[2]; } x = { 1, 2 };"),
        [d(Code::E0204, "expected {, found 1")]
    );
    assert_eq!(
        aggregate_messages("struct S { float a; }; struct T { S s; } x = { 1 };"),
        [d(Code::E0213, "Cannot cast from float to struct S")]
    );
    assert_eq!(
        aggregate_messages("struct P { float a; }; struct S : P { float b; } x = { 1, 2 };"),
        [d(
            Code::E0354,
            "inherited structs must use designated initialisers"
        )]
    );
    assert_eq!(
        aggregate_messages("union U { float a; vector v; } x = { 1, 2 };"),
        [d(Code::E0355, "member U.v was already ininitialised")]
    );
}

// spec FTEF-19.87: a definition's later dimension is read as its first, "Array length is not a
// constant" for no constant
// spec QCD-4.82: E0360 "Unable to evaluate to numeric constant" for a string or vector size
#[test]
fn a_definitions_sizes_are_read_by_qcc_eval_int() {
    assert_eq!(
        aggregate_messages("float n; float g[2][n];"),
        [d(Code::E0366, "Array length is not a constant")]
    );
    let unable = [d(Code::E0360, "Unable to evaluate to numeric constant")];
    for source in ["float g[\"a\"];", "float g[2][\"a\"];", "float g['1 2 3'];"] {
        assert_eq!(aggregate_messages(source), unable, "{source}");
    }
    for source in [
        "float g[2][2.5];",
        "float g[sizeof(vector)];",
        "float g[2][sizeof(float)];",
    ] {
        assert_eq!(aggregate_messages(source), [], "{source}");
    }
}

// spec FTEF-19.53: braces for a scalar are "\"{\" - not a name"
#[test]
fn braces_for_a_scalar_are_no_name() {
    let refused = vec![d(Code::E0201, "\"{\" - not a name")];
    for source in [
        "float x = { 1 };",
        "string sx = { \"a\" };",
        "entity ex = { 1 };",
        "float fy = { };",
        "void() g = { local float x = { 1 }; };",
        ".float fl = { 1 };",
        "int ix = { 1 };",
        "float a[2] = { {1}, 2 };",
    ] {
        assert_eq!(
            aggregate_messages(&format!("#pragma target fte\n{source}")),
            refused,
            "{source}"
        );
    }
    assert_eq!(
        aggregate_messages("#pragma target fte\nvector v = { 1, 2, 3 };"),
        []
    );
}

// spec FTEF-19.56: a pointer's braces are a nameless static array whose address it takes
#[test]
fn braced_pointer_initialisers() {
    let messages = |pragma: &str, source: &str| -> Vec<String> {
        aggregate_messages(&format!("{pragma}\nfloat x;\n{source}"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    let fte = "#pragma target fte";
    assert_eq!(
        messages(fte, "float *p = { x };"),
        [
            "initializer for '' is not constant",
            "Unable to generate statements at global scope (GLOBALADDRESS).",
            "initializer for 'p' is not constant"
        ]
    );
    assert_eq!(
        messages(fte, "void() f = { static float *p = { 1 }; };"),
        ["initializer for 'p' is not constant"]
    );
    assert_eq!(
        messages(
            fte,
            "void() f = { local float *p = { x, 1 }; local float *q = { \"a\" }; };"
        ),
        [
            "initializer for '' is not constant",
            "Cannot cast from string to float"
        ]
    );
    assert!(
        messages(
            fte,
            "void() f = { local float *p = { 1 }; const float *q = { 1 }; };"
        )
        .is_empty()
    );
    assert_eq!(
        messages("", "float *p = { 1 };"),
        [
            "Address-of operator is not supported in this form without extensions. Consider the \
             use of: #pragma target fte"
        ]
    );
}

// spec FTEF-19.64: designated braces name a member in every element
// spec QCD-4.73: E0372 for an element that names none
#[test]
fn designated_initialisers_name_every_member() {
    let mixed = d(
        Code::E0372,
        "designated initialisers require all members to be initialised the same way",
    );
    let defs = "#pragma target fte\nstruct S { float a; vector b; };\n";
    assert_eq!(
        aggregate_messages(&format!("{defs}S st = {{ .a = 1, 2 }};")),
        std::slice::from_ref(&mixed)
    );
    assert_eq!(
        aggregate_messages(&format!("{defs}S st = {{ .a = 1, .b = '1 2 3', }};")),
        [mixed]
    );
    assert!(
        aggregate_messages(&format!("{defs}S st = {{ .a = 1, .b = {{1, 2, 3}} }};")).is_empty()
    );
}

// spec FTEF-19.65: a trailing comma after every member's value leaves the struct's `}` to the
// definition, which is missing its semicolon
#[test]
fn a_trailing_comma_after_every_member() {
    let defs = "struct S { float a; float b; };\n";
    let left = [missing_semicolon(), d(Code::E0203, "\"}\" is not a type")];
    assert_eq!(
        aggregate_messages(&format!("{defs}S st = {{ 1, 2, }};")),
        left
    );
    assert_eq!(
        aggregate_messages(&format!(
            "{defs}void() f = {{ local S st = {{ 1, 2, }}; }};"
        )),
        left
    );
    assert!(aggregate_messages(&format!("{defs}S st = {{ 1, }};")).is_empty());
    assert!(aggregate_messages(&format!("{defs}S st = {{ 1, 2 }};")).is_empty());
    assert!(aggregate_messages("union U { float a; float b; };\nU u = { 1, };").is_empty());
}

// spec FTEF-19.45: an unknown `autocvar_` name in a body warns that it is promoted to a global
#[test]
fn an_unknown_autocvar_in_a_body() {
    assert_eq!(
        diags("float y; void() g = { y = autocvar_x; };\n"),
        [
            d(
                Code::W0213,
                "Autocvar \"autocvar_x\" defined with local scope. promoting to global."
            ),
            d(Code::E0301, "Unknown value \"autocvar_x\".")
        ]
    );
}

// spec FTEF-19.31: a string casts to and from a pointer to an 8-bit integer, and a pointer, a
// function or a string to and from `void*`, with no warning; a pointer to another warns unless
// they point to one type
#[test]
fn void_and_byte_pointers() {
    for source in [
        "void *p = \"a\";\n",
        "__int8 *p = \"a\";\n",
        "__uint8 *p = \"a\";\n",
        "void() g = { void *p; string s = p; };\n",
        "void() g = { __uint8 *p; string s = p; };\n",
        "void() g = { float *p; void *q = p; };\n",
        "void() g = { void *p; vector *q = p; };\n",
        "void() g = { void() h; void *q = h; };\n",
        "void() g = { void *p; void() q = p; };\n",
        "void() g = { float *p; float *q = p; };\n",
    ] {
        assert_eq!(codes(source), [], "{source}");
    }
    assert_eq!(
        diags("__int16 *p = \"a\";\n"),
        one(Code::W0220, "Implicit cast from string to __int16*")
    );
    assert_eq!(
        diags("void() g = { float *p; vector *q = p; };\n"),
        one(Code::W0220, "Implicit cast from float* to vector*")
    );
    assert_eq!(
        diags("void() g = { float *p; string s = p; };\n"),
        one(Code::W0220, "Implicit cast from float* to string")
    );
}

// spec FTEF-19.31: types are compared with their typedefs resolved, a function by its parts and
// a pointer by what it points to, all the way down
#[test]
fn casts_compare_types_through_typedefs_and_pointers() {
    for source in [
        "typedef float t;\nvoid() g = { void(t x) a; void(float x) b = a; };\n",
        "void() g = { void(int x) a; void(integer x) b = a; };\n",
        "typedef __uint8 byte;\nbyte *p = \"a\";\n",
        "typedef void v;\nv *p = \"a\";\n",
    ] {
        assert_eq!(codes(source), [], "{source}");
    }
    assert_eq!(
        diags("void() g = { void(float x) a; void(vector x) b = a; };\n"),
        one(
            Code::W0220,
            "Implicit cast from void(float x) to void(vector x)"
        )
    );
    assert_eq!(
        diags("void() g = { float **p; vector **q = p; };\n"),
        one(Code::W0220, "Implicit cast from float** to vector**")
    );
    assert_eq!(
        diags("void() g = { float **p; float *q = p; };\n"),
        one(Code::W0220, "Implicit cast from float** to float*")
    );
}

// spec FTEF-19.50: a field of a struct, union or class type casts only to a field of its own type
// or of a variant
// spec FTEF-24.12: a named union prints as a struct, one with no tag `<union>`, and a field of a
// struct its own name
#[test]
fn fields_of_aggregates_and_their_names() {
    let messages = |statement: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\nstruct S {{ float x; }}; union U {{ float a; }}; \
             typedef union {{ float a; }} V; class Player {{ float hp; }}; \
             class Other : Player {{ float y; }};\n.S fs, fs2; .U fu; .Player fc; .Other fo; \
             .__variant fv; .float fa; S s; U u; V v;\nvoid() g = {{ {statement} }};\n"
        ))
        .into_iter()
        .filter(|(code, _)| *code == Code::E0213)
        .map(|(_, message)| message)
        .collect()
    };
    for quiet in ["fs = fs2;", "fs = fv;", "fv = fs;"] {
        assert_eq!(messages(quiet), Vec::<String>::new(), "{quiet}");
    }
    for (statement, message) in [
        ("fs = fu;", "Cannot cast from .U to .S"),
        ("fs = fa;", "Cannot cast from .float to .S"),
        ("fa = fs;", "Cannot cast from .S to .float"),
        ("fc = fo;", "Cannot cast from class Other to class Player"),
        ("fc = fa;", "Cannot cast from .float to class Player"),
        ("s = u;", "Cannot cast from struct U to struct S"),
        ("s = v;", "Cannot cast from union <union> to struct S"),
    ] {
        assert_eq!(messages(statement), [message], "{statement}");
    }
}

/// The cases of [`strict_enums_cast_to_nothing`], each with the pinned FTEQCC's messages.
const STRICT_ENUMS_CAST_TO_NOTHING_CASES: &[(&str, &[&str])] = &[
    (
        "enum class E : float { A }; float f; void() g = { f = E::A; };\n",
        &["Cannot cast from enum E:float to float"],
    ),
    (
        "enum class E : float { A }; E e; void() g = { e = (E)1; };\n",
        &["Cannot cast from float to enum E:float"],
    ),
    (
        "enum class E : float { A }; E e; void() g = { e = 1; };\n",
        &["Cannot cast from float to enum E:float"],
    ),
    (
        "enum class E : float { A, B }; E e; void() g = { e = E::B; e = E::A; };\n",
        &[],
    ),
    (
        "enum class E : float { A }; float c; E e; float f; void() g = { f = c ? e : f; };\n",
        &[
            "Type mismatch on ternary operator: enum E:float vs float",
            "Cannot cast from enum E:float to float",
        ],
    ),
    (
        "enum E : float { A }; float f; string s; void() g = { f = A; s = A; };\n",
        &[],
    ),
    (
        "enum class E : float { A }; float f; void() g = { f = (float)E::A; };\n",
        &["Cannot cast from enum E:float to float"],
    ),
    (
        "enum class E : float { A }; E e = (E)1;\n",
        &["Cannot cast from float to enum E:float"],
    ),
    (
        "enum class E : float { A }; E e = (E)\"a\";\n",
        &["Cannot cast from string to enum E:float"],
    ),
    (
        "enum class E : float { A }; E e; float f; void() g = { f = e; };\n",
        &["Cannot cast from enum E:float to float"],
    ),
    (
        "enum class E : float { A }; E e; float f = e;\n",
        &["Cannot cast from enum E:float to float"],
    ),
    (
        "enum class E : float { A }; void(float x) h = {}; E e; void() g = { h(e); };\n",
        &["Cannot cast from enum E:float to float"],
    ),
    (
        "enum class E : float { A }; E e; float f; void() g = { f = (float)e; };\n",
        &["Cannot cast from enum E:float to float"],
    ),
    (
        "#pragma flag enable lax\nenum class E : float { A }; E e; float f; void() g = { f = e; };\n",
        &["Implicit lax cast from enum E:float to float"],
    ),
    (
        "enum class E : float { A }; E e; float e;\n",
        &["Type mismatch on redeclaration of e. float, should be enum E:float"],
    ),
];

// spec FTEF-19.75: a strict enum casts to and from no other type, its null constant and a literal included
#[test]
fn strict_enums_cast_to_nothing() {
    let cases = STRICT_ENUMS_CAST_TO_NOTHING_CASES;
    for (source, expected) in cases {
        let found: Vec<String> = diags(source).into_iter().map(|(_, m)| m).collect();
        assert_eq!(found, *expected, "{source}");
    }
}

/// The one diagnostic of the FTEQCC program `source`.
fn fte_only(source: &str) -> (Code, String) {
    let all = fte_messages(source);
    assert_eq!(all.len(), 1, "{source:?}: {all:?}");
    all.into_iter().next().unwrap()
}

/// The codes of the diagnostics of a module of FTEQCC files, each a unit of its own.
fn fte_module(files: &[&str]) -> Vec<Code> {
    index_codes(&resolve(&ModuleSpec {
        files,
        dialect: Dialect::Fteqcc,
        ..ModuleSpec::default()
    }))
}

// spec FTEF-19.1: a parameter given twice, or as an earlier vector parameter's component, is
// E0215; a vector after its component's name is no error
// spec QCD-3.15: "Duplicate definition of NAME." at the parameter
#[test]
fn parameters_given_twice() {
    assert_eq!(
        fte_only("void(float a, float a) g = {};\n"),
        (Code::E0215, "Duplicate definition of a.".to_owned())
    );
    assert_eq!(
        fte_codes("void(vector v, float v_x) g = {};\n"),
        [Code::E0215]
    );
    assert_eq!(fte_codes("void(float v_x, vector v) g = {};\n"), []);
    assert_eq!(vanilla_codes("void(float a, float a) g = {};\n"), []);
}

// spec FTEF-19.1: a local declared again is a warning, a static one again none, and a local
// that hides a global of its kind of type a warning
// spec QCD-7.32: W0207 "NAME duplicate definition ignored" or "nonstatic redeclaration of NAME
// ignored"
// spec QCD-7.33: W0208 "Local \"NAME\" hides global with same name and type"
#[test]
fn locals_declared_again_or_hiding_globals() {
    assert_eq!(
        fte_only("void() g = { local float x; local float x; };\n"),
        (Code::W0207, "x duplicate definition ignored".to_owned())
    );
    assert_eq!(
        fte_only("void() g = { static float x; local float x; };\n"),
        (
            Code::W0207,
            "nonstatic redeclaration of x ignored".to_owned()
        )
    );
    assert_eq!(
        fte_codes("void() g = { static float x; static float x; };\n"),
        []
    );
    assert_eq!(
        fte_only("void(float a) g = { local float a; };\n"),
        (Code::W0207, "a duplicate definition ignored".to_owned())
    );
    assert_eq!(
        fte_only("float x = 1;\nvoid() g = { float x = 2; };\n"),
        (
            Code::W0208,
            "Local \"x\" hides global with same name and type".to_owned()
        )
    );
    assert_eq!(
        fte_codes("float x = 1;\nvoid(float x) g = {};\n"),
        [Code::W0208]
    );
    assert_eq!(
        fte_codes("float x = 1;\nvoid() g = { vector x = '0 0 0'; };\n"),
        []
    );
}

// spec FTEF-19.1: a parameter with no name of a function with a body is a warning; a lone
// `void` is no parameter
// spec QCD-7.48: W0222 "Parameter N of NAME is not named"
#[test]
fn parameters_with_no_name() {
    assert_eq!(
        fte_only("void(float) g = {};\n"),
        (Code::W0222, "Parameter 1 of g is not named".to_owned())
    );
    assert_eq!(
        fte_only("void(float a, float) g = {};\n"),
        (Code::W0222, "Parameter 2 of g is not named".to_owned())
    );
    assert_eq!(fte_codes("void(void) g = {};\n"), []);
    assert_eq!(fte_codes("void(float) g = #6;\n"), []);
}

// spec FTEF-19.1: in a function body `shared`, `nosave`, `inline` and the `__` words start no
// definition, and `var`, `noref`, `static`, `extern`, `const` and `typedef` do
#[test]
fn the_words_that_start_a_local_definition() {
    for word in ["shared", "nosave", "inline", "__inline"] {
        let source = format!("void() g = {{ {word} float x; }};\n");
        assert!(
            fte_codes(&source).iter().any(|code| code.is_error()),
            "{source:?}"
        );
    }
    for word in ["var", "noref", "static", "extern", "const"] {
        let source = format!("void() g = {{ {word} float x; }};\n");
        assert_eq!(fte_codes(&source), [], "{source:?}");
    }
    assert_eq!(fte_codes("void() g = { typedef float t; t x; };\n"), []);
}

// spec FTEF-19.31: a literal is cast as `QCC_TryEvaluateCast` casts it, a null to any type
// spec QCD-3.13: E0213 "Cannot cast from TYPE to TYPE", at the value
// spec QCD-7.46: W0220 "Implicit cast from TYPE to TYPE"
#[test]
fn literal_initialisers_are_cast() {
    for (source, message) in [
        ("float x = \"a\";\n", "Cannot cast from string to float"),
        ("entity e = 1;\n", "Cannot cast from float to entity"),
        ("void() g = 5;\n", "Cannot cast from float to void()"),
        ("string s = 5l;\n", "Cannot cast from __int64 to string"),
        ("vector v = 5u;\n", "Cannot cast from __uint32 to vector"),
        ("entity e = 0d;\n", "Cannot cast from __double to entity"),
        (".float fl = 1i;\n", "Cannot cast from __int32 to .float"),
        ("int i = '1 2 3';\n", "Cannot cast from vector to __int32"),
    ] {
        assert_eq!(
            fte_messages(source)[0],
            (Code::E0213, message.to_owned()),
            "{source:?}"
        );
    }
    for source in [
        "entity e = 0;\n",
        "string s = -0;\n",
        "void() g = 0;\n",
        "float x = 1i;\n",
        "int i = 1;\n",
        "float x = 5l;\n",
    ] {
        assert_eq!(fte_codes(source), [], "{source:?}");
    }
    for (source, message) in [
        ("vector v = 1;\n", "Implicit cast from float to vector"),
        ("string s = 1i;\n", "Implicit cast from __int32 to string"),
        ("entity e = 1i;\n", "Implicit cast from __int32 to entity"),
        ("void() g = \"a\";\n", "Implicit cast from string to void()"),
    ] {
        assert_eq!(
            fte_only(source),
            (Code::W0220, message.to_owned()),
            "{source:?}"
        );
    }
    let index = fte_index_of("float x = \"a\";\n");
    assert_eq!(
        index.diagnostics[0].diagnostic.span.start,
        "float x = ".len()
    );
}

// spec FTEF-19.31: a name is cast as its definition's type, and in a member function a field's
// name is the field's value; `_()` is a string constant, cast as one, once, in a local's
// initialiser, a struct's braces and an array's; a cast of a literal in braces warns once
// spec QCD-3.32: E0232 "_() intrinsic accepts only a string immediate"
#[test]
fn named_initialisers_are_cast() {
    assert_eq!(
        fte_codes("string y = \"a\";\nfloat x = y;\n"),
        [Code::E0213]
    );
    assert_eq!(fte_codes("entity e;\nfloat x = e;\n"), [Code::E0213]);
    assert_eq!(fte_codes(".float fl;\nfloat x = fl;\n"), [Code::E0213]);
    assert_eq!(fte_codes(".float fl;\n.float g = fl;\n"), []);
    assert_eq!(
        fte_codes(
            "class C { nonvirtual void() m; };\n.vector origin;\nvoid() C::m = { vector v = origin; };\n"
        ),
        []
    );
    assert_eq!(fte_codes("string s = _(\"a\");\n"), []);
    for source in [
        "void() f = { float x = _(\"a\"); };\n",
        "struct S { float a; float b; };\nvoid() f = { struct S s = { 1, _(\"a\") }; };\n",
        "void() f = { float xs[2] = { 1, _(\"a\") }; };\n",
        "float xs[2] = { 1, _(\"a\") };\n",
    ] {
        assert_eq!(
            fte_only(source),
            (Code::E0213, "Cannot cast from string to float".to_owned()),
            "{source}"
        );
    }
    assert_eq!(
        fte_only(
            "struct P { float a; vector b; };\nvoid() f = { struct P p = { 1, (float)2 }; };\n"
        ),
        (Code::W0220, "Implicit cast from float to vector".to_owned())
    );
    assert_eq!(
        fte_only("string s = _(5);\n"),
        (
            Code::E0232,
            "_() intrinsic accepts only a string immediate".to_owned()
        )
    );
}

// spec FTEF-19.3: a name initialising a global or a static is a constant; constness is the
// first declaration's
// spec QCD-3.14: E0214 "initializer for 'NAME' is not constant"
// spec QCD-7.37: W0212 on a redeclaration that would change the constness
// spec QCD-7.45: W0219 for a constant with no value yet, not for a field or a function
#[test]
fn constants_initialise_constants() {
    assert_eq!(
        fte_only("float y;\nfloat x = y;\n"),
        (
            Code::E0214,
            "initializer for 'x' is not constant".to_owned()
        )
    );
    assert_eq!(fte_codes("var float y = 2;\nfloat x = y;\n"), [Code::E0214]);
    assert_eq!(
        fte_codes("float y;\nfloat y = 2;\nfloat x = y;\n"),
        [Code::W0212, Code::E0214]
    );
    assert_eq!(fte_codes("float y = 2;\nfloat x = y;\n"), []);
    assert_eq!(fte_codes("float y = 2;\nvar float x = y;\n"), []);
    assert_eq!(
        fte_codes("void() g = { local float y; local float x = y; };\n"),
        []
    );
    assert_eq!(
        fte_codes("void() g = { local float y; const float x = y; };\n"),
        []
    );
    assert_eq!(
        fte_codes("void() g = { static float y; static float x = y; };\n"),
        [Code::E0214]
    );
    assert_eq!(
        fte_only("const float y;\nfloat x = y;\n"),
        (
            Code::W0219,
            "initializer for x is not initialised yet, y will be treated as 0".to_owned()
        )
    );
    assert_eq!(fte_codes("void() h;\nvoid() g = h;\nvoid() h = {};\n"), []);
    assert_eq!(
        fte_only("float y;\nfloat y = 2;\n"),
        (
            Code::W0212,
            "Redeclaration of y would change to const.".to_owned()
        )
    );
    assert_eq!(
        fte_only("enum { A };\nfloat A;\n"),
        (Code::W0212, "Redeclaration of A changes const.".to_owned())
    );
}

// spec FTEF-19.57: a body for a definition already initialised is E0216, but for anglemod and
// crossproduct, and wrap and accumulate their own rules
// spec QCD-3.16: E0216 "redeclaration of function body"
// spec QCD-3.22: E0222 "wrapper function does not wrap anything"
// spec QCD-3.23: E0223 "Wrapper function \"NAME\" does not refer to its prior function"
// spec QCD-7.42: W0217 "NAME already declared as a builtin"
// spec QCD-7.43: W0218 "NAME redeclared to accumulate after initial declaration"
#[test]
fn bodies_for_initialised_definitions() {
    assert_eq!(
        fte_codes("void() g = {};\nvoid() g = {};\n"),
        [Code::E0216, Code::E0363]
    );
    assert_eq!(
        fte_codes("void() g = #6;\nvoid() g = {};\n"),
        [Code::E0216, Code::E0363]
    );
    assert_eq!(
        fte_codes("extern void() g;\nvoid() g = {};\n"),
        [Code::E0216, Code::E0363]
    );
    assert_eq!(
        fte_only("void() anglemod = #6;\nvoid() anglemod = {};\n"),
        (
            Code::W0217,
            "anglemod already declared as a builtin".to_owned()
        )
    );
    assert_eq!(
        fte_messages("__wrap void() g = {};\n")[0],
        (
            Code::E0222,
            "wrapper function does not wrap anything".to_owned()
        )
    );
    assert_eq!(
        fte_only("void() g = {};\n__wrap void() g = {};\n"),
        (
            Code::E0223,
            "Wrapper function \"g\" does not refer to its prior function".to_owned()
        )
    );
    assert_eq!(fte_codes("__weak void() g = {};\nvoid() g = {};\n"), []);
    assert_eq!(
        fte_codes("__accumulate void() g = {};\n__accumulate void() g = {};\n"),
        []
    );
    assert_eq!(
        fte_only("void() g = {};\n__accumulate void() g = {};\n"),
        (
            Code::W0218,
            "g redeclared to accumulate after initial declaration".to_owned()
        )
    );
}

// spec FTEF-19.58: a constant's name gives its value, and parseentitydata may be renumbered
// spec QCD-7.49: W0223 for parseentitydata given another builtin after #608 or #613
#[test]
fn values_compare_through_names() {
    assert_eq!(fte_codes("float y = 2;\nfloat x = y;\nfloat x = 2;\n"), []);
    assert_eq!(
        fte_codes("float y = 2;\nfloat x = y;\nfloat x = 3;\n"),
        [Code::E0363]
    );
    let (code, message) =
        fte_only("void() parseentitydata = #608;\nvoid() parseentitydata = #613;\n");
    assert_eq!(code, Code::W0223);
    assert_eq!(
        message,
        "incompatible redeclaration. Please validate builtin numbers. parseentitydata is #613"
    );
    assert_eq!(
        fte_codes("void() parseentitydata = #609;\nvoid() parseentitydata = #613;\n"),
        [Code::E0363]
    );
}

// spec FTEF-19.6: a default value is a constant with a value, of the parameter's type, and two
// default values must agree
// spec QCD-3.17: E0217 "Default value not a constant"
// spec QCD-3.18: E0218 "Default value not initialized yet"
#[test]
fn default_values() {
    // The declaration ends at the error, leaving `g` with no body.
    assert_eq!(
        fte_messages("float y;\nvoid(float a = y) g = #6;\n")[0],
        (Code::E0217, "Default value not a constant".to_owned())
    );
    assert_eq!(
        fte_messages("const float y;\nvoid(float a = y) g = #6;\n")[0],
        (Code::E0218, "Default value not initialized yet".to_owned())
    );
    assert_eq!(fte_codes("float y = 1;\nvoid(float a = y) g = #6;\n"), []);
    assert_eq!(fte_codes("void(float a = \"s\") g = #6;\n"), [Code::E0213]);
    assert_eq!(
        fte_codes("void(float a = 1) g;\nvoid(float a = 2) g = #6;\n"),
        [Code::E0205, Code::E0211]
    );
    assert_eq!(
        fte_codes("void(float a = 1) g;\nvoid(float a) g = #6;\n"),
        []
    );
    assert_eq!(
        fte_codes("void(float a = 1) g;\nvoid(float a = 1) g = #6;\n"),
        []
    );
    assert_eq!(
        fte_codes("float(float a) g;\nfloat(float a, float b = 1) g = #6;\n"),
        [Code::E0205, Code::E0211]
    );
}

// spec FTEF-19.7: a difference in optional arguments only is a warning, a misdeclared builtin
// keeps its first type, a noref variable is replaced, and `T(...)` is no difference
// spec QCD-7.34: W0209 "Optional arguments differ on redeclaration of NAME. A, should be B"
// spec QCD-7.35: W0210 "NAME builtin was wrongly redefined as TYPE. ignoring later definition"
// spec QCD-7.36: W0211 "Type redeclaration of TYPE NAME replaces existing variable"
#[test]
fn redeclarations_of_another_type() {
    // A C type word is the type it names, in any order (FTEF-17.12, FTEF-19.31).
    assert_eq!(fte_codes("int x;\nfloat x;\n"), [Code::E0205]);
    assert_eq!(fte_codes("int x;\ninteger x;\n"), []);
    assert_eq!(
        fte_codes("void(int a) g;\nvoid(float a) g = #6;\n"),
        [Code::E0205, Code::E0211]
    );
    assert_eq!(
        fte_codes("typedef int t;\nt x;\nvector x;\n"),
        [Code::E0205]
    );
    assert_eq!(fte_codes("__long __double d = \"a\";\n"), [Code::E0213]);
    assert_eq!(
        fte_codes("unsigned __long __long u = \"a\";\n"),
        [Code::E0213]
    );
    // `int` after `long` sets 32 bits, so this is `__uint32` (FTEF-2.8).
    assert_eq!(
        fte_messages("__long unsigned int u = 1;\n__uint64 u;\n")[0].1,
        "Type mismatch on redeclaration of u. __uint64, should be __uint32"
    );
    assert_eq!(
        fte_codes("unsigned __long u = 1;\n__uint64 u;\n"),
        [Code::W0212]
    );
    assert_eq!(fte_codes("__long int l = 1;\n__int32 l;\n"), [Code::W0212]);
    assert_eq!(fte_codes("unsigned x;\nint x;\n"), [Code::E0205]);
    assert_eq!(
        fte_messages("unsigned __long __long u = 1;\nvector u;\n")[0].1,
        "Type mismatch on redeclaration of u. vector, should be __uint64"
    );
    assert_eq!(
        fte_only("float(float a, optional float b) g;\nfloat(float a) g = #6;\n"),
        (
            Code::W0209,
            "Optional arguments differ on redeclaration of g. float(float a), should be \
             float(float a, optional float b)"
                .to_owned()
        )
    );
    assert_eq!(
        fte_codes("float(float a) g;\nfloat(float a, optional float b) g = #6;\n"),
        [Code::W0209]
    );
    assert_eq!(
        fte_codes("float(float a, ...) g;\nfloat(float a) g = #6;\n"),
        []
    );
    assert_eq!(fte_codes("float(float a) g;\nfloat(...) g = #6;\n"), []);
    assert_eq!(
        fte_codes("float(...) g;\nfloat(float a) g = #6;\n"),
        [Code::E0205, Code::E0211]
    );
    assert_eq!(
        fte_codes("float(float a) g;\nfloat(float a, float b) g = #6;\n"),
        [Code::E0205, Code::E0211]
    );
    assert_eq!(
        fte_only("void() droptofloor = #6;\nfloat(float a) droptofloor;\n"),
        (
            Code::W0210,
            "droptofloor builtin was wrongly redefined as float(float a). ignoring later \
             definition"
                .to_owned()
        )
    );
    // A builtin a body replaced is unused and unreferenced (FTEF-19.57).
    assert_eq!(
        fte_messages(
            "void() anglemod = #6;\nvoid() anglemod = {};\nfloat(float a) anglemod = #7;\n"
        )[1],
        (
            Code::W0211,
            "Type redeclaration of float(float a) anglemod replaces existing variable".to_owned()
        )
    );
    // A `noref` mark is a reference too (`def->referenced = true;`).
    assert_eq!(
        fte_codes("noref float x;\nvector x = '0 0 0';\n"),
        [Code::E0205]
    );
    assert_eq!(
        fte_codes("noref float x;\nvoid() g = { x = 1; };\nvector x;\n"),
        [Code::E0205]
    );
    assert_eq!(
        fte_messages("float x;\nvector x;\n"),
        [(
            Code::E0205,
            "Type mismatch on redeclaration of x. vector, should be float".to_owned()
        )]
    );
}

// spec FTEF-19.7: a function first declared in a file named `*extensions.qc` keeps its type
// there
#[test]
fn an_extensions_file_keeps_the_first_declaration() {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("defs.qc"),
        b"void() spin = #6;\n".to_vec(),
    );
    db.set_file(
        FileId::new(1),
        PathBuf::from("fteextensions.qc"),
        b"float(float a) spin;\n".to_vec(),
    );
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FileId::new(0), FileId::new(1)],
        ..ModuleInput::default()
    });
    let found: Vec<(Code, String)> = analysis
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect();
    assert_eq!(
        found,
        [(
            Code::W0210,
            "spin builtin was redefined as float(float a). ignoring alternative definition"
                .to_owned()
        )]
    );
}

// spec FTEF-19.8: a redeclaration's array size is the definition's, an unsized one takes it
// spec QCD-3.20: E0220 "Array sizes for redecleration of NAME do not match (A->B)"
// spec QCD-3.33: E0233 "initializer-string too long"
#[test]
fn array_sizes_of_redeclarations() {
    // A string sizes an unsized array by its bytes and terminator, and initialises only an
    // array of `char`.
    assert_eq!(
        fte_messages("float x[] = \"ab\";\n"),
        [(Code::E0204, "expected {, found \"ab\"".to_owned())]
    );
    assert_eq!(
        fte_codes("__char c[] = \"ab\";\n__char c[3];\n"),
        [Code::W0212]
    );
    assert_eq!(
        fte_codes("__char c[] = \"ab\";\n__char c[2];\n"),
        [Code::E0220]
    );
    assert_eq!(
        fte_codes("__uint8 c[] = \"ab\";\nunsigned __char c[3];\n"),
        [Code::W0212]
    );
    assert_eq!(fte_codes("__short c[] = \"ab\";\n"), [Code::E0204]);
    assert_eq!(
        fte_messages("__char c[2] = \"abc\";\nfloat y = \"a\";\n"),
        [
            (Code::E0233, "initializer-string too long".to_owned()),
            (Code::E0213, "Cannot cast from string to float".to_owned()),
        ]
    );
    assert_eq!(fte_codes("__char c[2] = \"ab\";\n"), []);
    assert_eq!(
        fte_codes("void() g = { float x[2] = 5; };\n"),
        [Code::E0204]
    );
    assert_eq!(
        fte_only("float x[2];\nfloat x[3];\n"),
        (
            Code::E0220,
            "Array sizes for redecleration of x do not match (2->3)".to_owned()
        )
    );
    assert_eq!(fte_codes("float x[2];\nfloat x;\n"), [Code::E0220]);
    assert_eq!(fte_codes("float x;\nfloat x[2];\n"), [Code::E0220]);
    assert_eq!(fte_codes("float x[2];\nfloat x[2];\n"), []);
    assert_eq!(fte_codes("float x[];\nfloat x[2];\n"), []);
    assert_eq!(fte_codes("float x[2];\nfloat x[];\n"), []);
    assert_eq!(
        fte_codes("float x[] = {1,2};\nfloat x[2];\n"),
        [Code::W0212]
    );
    assert_eq!(
        fte_codes("float x[] = {1,2};\nfloat x[3];\n"),
        [Code::E0220]
    );
    assert_eq!(
        fte_only("void() g = { float x[2]; float x[3]; };\n").1,
        "Array sizes for redecleration of x do not match (2 -> 3)"
    );
}

// spec FTEF-19.9: a typedef names its type again, a typedef's name is its type, a storage
// qualifier is an error and a typedef with no name a warning
// spec FTEF-17.21: a redeclaration reads a typedef's name as the type it names
// spec QCD-3.19: E0219 "Cannot redeclare typedef NAME from TYPE to TYPE"
// spec QCD-3.24: E0224 "bad combination of modifiers with typedef (defining NAME)"
// spec QCD-7.40: W0215 "typedef defines no types"
#[test]
fn typedefs() {
    // A typedef in a body is checked as one at file level.
    assert_eq!(fte_codes("void() g = { typedef; };\n"), [Code::W0215]);
    assert_eq!(
        fte_codes("void() g = { typedef const float t; };\n"),
        [Code::E0224]
    );
    assert_eq!(
        fte_only("typedef float t;\ntypedef vector t;\n"),
        (
            Code::E0219,
            "Cannot redeclare typedef t from float to vector".to_owned()
        )
    );
    assert_eq!(
        fte_codes("typedef float t;\ntypedef int t;\n"),
        [Code::E0219]
    );
    assert_eq!(fte_codes("typedef float t;\ntypedef float t;\n"), []);
    assert_eq!(fte_codes("typedef float t;\ntypedef t t;\n"), []);
    assert_eq!(fte_codes("typedef float t;\nt x;\nfloat x;\n"), []);
    assert_eq!(
        fte_codes("typedef float t;\nt x;\nvector x;\n"),
        [Code::E0205]
    );
    assert_eq!(
        fte_only("typedef const float t;\n"),
        (
            Code::E0224,
            "bad combination of modifiers with typedef (defining t)".to_owned()
        )
    );
    for source in ["typedef;\n", "typedef float;\n"] {
        assert_eq!(
            fte_only(source),
            (Code::W0215, "typedef defines no types".to_owned()),
            "{source:?}"
        );
    }
}

// spec FTEF-19.10: an enum's values, under enumflags doubling, and their checks
// spec FTEF-8.1: `enumflags { A, B, C }` doubles its unvalued members, so `C` is 4
// spec QCD-3.27: E0227 "Implicit type mismatch. Needed TYPE, got TYPE."
// spec QCD-3.28: E0228 "enum - NAME is not a compile-time constant"
// spec QCD-3.29: E0229 "values for enums of this type must be initialised"
// spec QCD-7.50: W0224 "legacy enum base type. ..."
// spec QCD-7.51: W0225 "enumflags - ..."
#[test]
fn enum_values() {
    // Each enum counts from its first name.
    assert_eq!(
        fte_codes("enum { A, B };\nenum { C, D };\nfloat C = 0;\n"),
        []
    );
    assert_eq!(
        fte_codes("enum { A, B, C };\nenumflags { D, E };\nfloat D = 1;\n"),
        []
    );
    // After a value the model does not compute, the names that follow have none.
    assert_eq!(
        fte_codes("enum { A = 1+1, B, C };\nfloat C = 0;\n"),
        [Code::E0363]
    );
    assert_eq!(fte_codes("enum { A, B };\nfloat A = 0;\n"), []);
    assert_eq!(fte_codes("enum { A, B };\nfloat A = 1;\n"), [Code::E0363]);
    assert_eq!(
        fte_codes("enumflags { A, B, C };\nfloat x = C;\nfloat x = 4;\n"),
        []
    );
    assert_eq!(
        fte_codes("enumflags { A = 0, B };\nfloat x = B;\nfloat x = 1;\n"),
        []
    );
    assert_eq!(
        fte_codes("enum { A = 5, B };\nfloat x = B;\nfloat x = 6;\n"),
        []
    );
    assert_eq!(
        fte_codes("enum { A = 1.5, B };\nfloat x = B;\nfloat x = 2.5;\n"),
        []
    );
    assert_eq!(fte_codes("float y = 2;\nenum { A = y };\n"), []);
    assert_eq!(
        fte_only("enum { A = \"s\" };\n"),
        (
            Code::E0227,
            "Implicit type mismatch. Needed float, got string.".to_owned()
        )
    );
    assert_eq!(
        fte_only("enum : string { A = 1 };\n").1,
        "Implicit type mismatch. Needed string, got float."
    );
    assert_eq!(
        fte_only("float y;\nenum { A = y };\n"),
        (
            Code::E0228,
            "enum - y is not a compile-time constant".to_owned()
        )
    );
    assert_eq!(fte_codes("enum { A = y };\n"), [Code::E0301, Code::E0228]);
    assert_eq!(
        fte_only("enum : vector { A };\n"),
        (
            Code::E0229,
            "values for enums of this type must be initialised".to_owned()
        )
    );
    assert_eq!(
        fte_only("enum float { A };\n"),
        (
            Code::W0224,
            "legacy enum base type. Use \"enum [class] [name_e]:type\" instead".to_owned()
        )
    );
    assert_eq!(fte_only("enum E { A };\nenum E { B };\n").0, Code::W0224);
    assert_eq!(
        fte_only("enumflags { A = 3 };\n"),
        (
            Code::W0225,
            "enumflags - 0x3(3) has multiple bits set".to_owned()
        )
    );
    assert_eq!(
        fte_only("enumflags { A = 1.5 };\n").1,
        "enumflags - 1.500000 not an integer value"
    );
    assert_eq!(fte_codes("enumflags { A = 1, B = 4 };\n"), []);
    assert_eq!(
        fte_only("enum class E : float { A };\nfloat x = E::A;\n").1,
        "Cannot cast from enum E:float to float"
    );
    assert_eq!(
        fte_codes("enum class E : float { A };\nfloat x = A;\n"),
        [Code::E0214, Code::E0301]
    );
}

// spec FTEF-19.11: a shared definition is initialised by its declaration
// spec QCD-3.21: E0221 "shared values may not be assigned an initial value"
// spec QCD-7.39: W0214 for extern on what is no function and the other ignored qualifiers
#[test]
fn shared_and_extern() {
    assert_eq!(
        fte_only("shared float x = 1;\n"),
        (
            Code::E0221,
            "shared values may not be assigned an initial value".to_owned()
        )
    );
    assert_eq!(fte_codes("shared float x;\nfloat x = 1;\n"), [Code::E0221]);
    assert_eq!(fte_codes("shared float x;\nshared float x;\n"), []);
    assert_eq!(
        fte_only("extern float x;\n"),
        (
            Code::W0214,
            "extern keyword may only apply to qc functions.".to_owned()
        )
    );
    assert_eq!(fte_codes("extern void() g;\n"), []);
}

// spec FTEF-19.12: a static global is visible in its unit only, and static on another file's
// name is an error
// spec QCD-3.31: E0231 "can't redefine non-static as static"
// spec FTEF-19.60: a name found only as another unit's static warns "NAME defined static"
// spec QCD-7.108: W0315 "NAME defined static"
#[test]
fn statics_are_their_units() {
    assert_eq!(
        fte_module(&["static float w;\n", "void() g = { w = 1; };\n"]),
        [Code::W0315, Code::E0301]
    );
    assert_eq!(
        fte_module(&[
            "static float w;\n",
            "static float w;\nvoid() g = { w = 1; };\n"
        ]),
        []
    );
    assert_eq!(
        fte_module(&["static float w;\nvoid() g = { w = 1; };\n"]),
        []
    );
    assert_eq!(
        fte_module(&["float w;\n", "static float w;\n"]),
        [Code::E0231]
    );
    assert_eq!(fte_codes("float x;\nstatic float x;\n"), []);
}

// spec FTEF-19.10: `Enum::value` names the enum's value before a global of the plain name
#[test]
fn a_strict_enums_value_before_a_global() {
    let index =
        fte_index_of("float A;\nenum class E : float { A };\nvoid() g = { float y; y = E::A; };\n");
    let value = index
        .defs
        .iter()
        .position(|d| d.name == "E::A")
        .map(DefId::new)
        .unwrap();
    assert_eq!(index.refs.iter().filter(|r| r.def == value).count(), 1);
}

// spec FTEF-19.13: a use of a deprecated definition is a warning, with its reason
// spec QCD-7.44: W0314 "Variable \"NAME\" is deprecated"
#[test]
fn deprecated_definitions() {
    assert_eq!(
        fte_only("__deprecated float x;\nvoid() g = { x = 1; };\n"),
        (Code::W0314, "Variable \"x\" is deprecated".to_owned())
    );
    assert_eq!(
        fte_only("__deprecated(\"old\") float x;\nvoid() g = { x = 1; };\n").1,
        "Variable \"x\" is deprecated: old"
    );
}

// spec FTEF-19.14: a state header's frame is read before its next function is declared, and
// its literals are typed
// spec QCD-4.83: E0309 "Type mismatch: TYPE, should be void()"
#[test]
fn state_headers() {
    assert_eq!(
        fte_codes("void() g = [h, h] {};\nvoid() h = {};\n"),
        [Code::E0301]
    );
    assert_eq!(
        fte_codes("void() h;\nvoid() g = [1, h] {};\nvoid() h = {};\n"),
        []
    );
    assert_eq!(fte_codes("void() g = [1, 0] {};\n"), []);
    assert_eq!(
        fte_only("void() g = [1, \"s\"] {};\n"),
        (
            Code::E0309,
            "Type mismatch: string, should be void()".to_owned()
        )
    );
    assert_eq!(
        fte_only("void() g = [\"s\", h] {};\nvoid() h = {};\n").1,
        "Implicit type mismatch. Needed float, got string."
    );
    // Under the vanilla profile the frame is a literal and the name is declared after it too.
    assert_eq!(vanilla_codes("void() g = [1, h] {};\nvoid() h = {};\n"), []);
}

// spec FTEF-19.90: a next function the program defines as no `void()` is "Type mismatch", a
// constant 0 none
// spec QCD-4.83: E0309 for a global, a field or a function of another type
#[test]
fn a_next_function_of_another_type_is_a_mismatch() {
    for (source, shown) in [
        ("string s; void() g = [1, s] {};\n", "string"),
        ("float f; void() g = [1, f] {};\n", "float"),
        (".float fl; void() g = [1, fl] {};\n", ".float"),
        (
            "float(float x) h = {return x;}; void() g = [1, h] {};\n",
            "float(float x)",
        ),
    ] {
        assert_eq!(
            fte_only(source),
            (
                Code::E0309,
                format!("Type mismatch: {shown}, should be void()")
            ),
            "{source}"
        );
    }
    assert_eq!(fte_codes("const float Z = 0; void() g = [1, Z] {};\n"), []);
    // Under the vanilla profile the name is declared, and another type is its redeclaration.
    assert_eq!(
        vanilla_codes("float f; void() g = [1, f] {};\n"),
        [Code::E0205]
    );
}

// spec FTEF-19.15: `Scope::name` of a class member the class lacks is a warning, of a struct an
// error, and of what is neither an error
// spec QCD-3.25: E0225 "NAME is not a class"
// spec QCD-3.26: E0226 "NAME is not part of class CLASS"
// spec QCD-7.41: W0216 "NAME is not part of class CLASS"
#[test]
fn scoped_definitions() {
    assert_eq!(
        fte_only("class C { float a; };\nvoid() C::b = {};\n"),
        (Code::W0216, "C::b is not part of class C".to_owned())
    );
    assert_eq!(
        fte_codes("class C { nonvirtual void() a; };\nvoid() C::a = {};\n"),
        []
    );
    assert_eq!(
        fte_only("struct S { float a; };\nfloat S::a;\n"),
        (Code::E0226, "S::a is not part of class S".to_owned())
    );
    assert_eq!(
        fte_codes("struct S { float a; };\nfloat S::a;\nfloat S::a;\n"),
        [Code::E0226]
    );
    for source in [
        "float D::b;\n",
        "enum E { A };\nfloat E::B;\n",
        "typedef float T;\nfloat T::b;\n",
    ] {
        assert_eq!(fte_codes(source), [Code::E0225], "{source:?}");
    }
    assert_eq!(fte_only("float D::b;\n").1, "D is not a class");
}

// spec FTEF-19.77: after a qualifier the type may be left out, and is `int`
#[test]
fn an_omitted_type_is_int() {
    for source in [
        "const x = 5;\n",
        "static y;\n",
        "noref z;\n",
        "nosave w;\n",
        "var v;\n",
        "static y, z;\n",
        "shared s;\n",
        "const p[2] = {1,2};\n",
        "__used u;\n",
        "__register r;\n",
        "void() g = { static y; y = 1; };\n",
        "void() g = { const c = 2; };\n",
    ] {
        assert_eq!(fte_codes(source), [], "{source}");
    }
    assert_eq!(
        fte_messages("const x = 5;\nfloat x;\n"),
        [(
            Code::E0205,
            "Type mismatch on redeclaration of x. float, should be __int32".to_owned()
        )]
    );
    assert_eq!(fte_codes("const x = 5;\nint x;\n"), [Code::W0212]);
    assert_eq!(
        fte_messages("const k = \"a\";\n"),
        [(
            Code::W0220,
            "Implicit cast from string to __int32".to_owned()
        )]
    );
    assert_eq!(fte_codes("inline i;\n"), [Code::W0214]);
    assert_eq!(fte_codes("extern e;\n"), [Code::W0214]);
    // With no qualifier a lone name is no definition.
    assert_eq!(vanilla_codes("float x;\n"), []);
}

// spec FTEF-19.20: a definition's type names must be types declared before it
#[test]
fn type_names_must_be_types() {
    assert_eq!(
        fte_messages("foo x;\n"),
        [(Code::E0203, "\"foo\" is not a type".to_owned())]
    );
    assert_eq!(fte_codes(".foo x;\n"), [Code::E0203]);
    assert_eq!(fte_codes("foo *p;\n"), [Code::E0203]);
    // FTEF-21.22: a first parameter of no type is "expected function arg list".
    assert_eq!(fte_codes("void(foo a) g = #6;\n"), [Code::E0204]);
    assert_eq!(fte_codes("void(float b, foo a) g = #6;\n"), [Code::E0203]);
    assert_eq!(fte_codes("foo(float a) g = #6;\n"), [Code::E0203]);
    assert_eq!(fte_codes("t x;\ntypedef float t;\n"), [Code::E0203]);
    assert_eq!(fte_codes("typedef float t;\nt x;\n"), []);
    assert_eq!(fte_codes("class C;\nC c;\n"), []);
    assert_eq!(fte_codes("enum E { A };\nE e;\n"), []);
    assert_eq!(fte_codes("struct S { float a; };\nS s;\n"), []);
    // A tag named where a type stands, with no body, is a type from there.
    assert_eq!(fte_codes("struct T *p; T *q;\n"), []);
    assert_eq!(fte_codes("union U *p; U *q;\n"), []);
    assert_eq!(fte_codes("T *q; struct T *p;\n"), [Code::E0203]);
    // A struct's tag written in another's members is a type too.
    assert_eq!(
        fte_codes("typedef struct { struct inner_s { float a; } *list; } outer_t;\ninner_s *p;\n"),
        []
    );
    assert_eq!(
        fte_codes("inner_s *p;\nstruct inner_s { float a; };\n"),
        [Code::E0203]
    );
    assert_eq!(
        fte_codes("variant v; __variant w; __string s; __vector v2; __entity e; __bfloat b;\n"),
        []
    );
    assert_eq!(
        fte_codes("__int8 a; __uint16 b; __bint c; unsigned __long d;\n"),
        []
    );
    // FTEF-2.7: a C word whose keyword is disabled is a name, and no type.
    for word in ["long", "double", "signed", "short", "char"] {
        let source = format!("{word} x;\n");
        assert_eq!(
            fte_messages(&source),
            [(Code::E0203, format!("\"{word}\" is not a type"))],
            "{source}"
        );
    }
    // A declaration that is no type defines nothing, so its name stays unknown.
    assert_eq!(
        fte_codes("foo x;\nvoid() g = { x = 1; };\n"),
        [Code::E0203, Code::E0301]
    );
    // A body's typedef is a type for the locals after it in that body only.
    assert_eq!(fte_codes("void() g = { typedef float t; t x; };\n"), []);
    // FTEF-19.74: before the typedef, `t x;` is the expression `t`.
    assert_eq!(
        fte_codes("void() g = { t x; typedef float t; };\n"),
        [Code::E0301, Code::W0205, Code::W0313, Code::E0204]
    );
    assert_eq!(
        fte_codes("void() g = { typedef float t; };\nvoid() h = { t x; };\n"),
        [Code::E0301, Code::W0205, Code::W0313, Code::E0204]
    );
    // Vanilla has its own parse error for a name that is no type (QCD-3.3).
    assert_eq!(vanilla_codes("float x;\n"), []);
}

// spec FTEF-19.19: a `for` statement's locals, in its clause or its body, leave scope at its end
#[test]
fn a_for_statements_locals_leave_scope() {
    assert_eq!(
        fte_codes(
            "void() g = { for (float i = 0; i < 1;) {} for (string i = \"\";;) { i = \"a\"; } };\n"
        ),
        []
    );
    let index = fte_index_of(
        "void() g = { for (float i = 0;;) { i = 1; } for (string i = \"\";;) { i; } };\n",
    );
    let locals: Vec<DefId> = index
        .defs
        .iter()
        .enumerate()
        .filter(|(_, d)| d.name == "i")
        .map(|(n, _)| DefId::new(n))
        .collect();
    assert_eq!(locals.len(), 2);
    let uses: Vec<DefId> = index
        .refs
        .iter()
        .filter(|r| locals.contains(&r.def))
        .map(|r| r.def)
        .collect();
    assert_eq!(uses, locals);
    assert_eq!(
        fte_codes("void() g = { for (float i = 0;;) {} i = 1; };\n"),
        [Code::E0301]
    );
    assert_eq!(
        fte_codes("void() g = { for (float i = 0;;) { float j; break; } j = 1; };\n"),
        [Code::E0301]
    );
    assert_eq!(
        fte_codes(
            "void() g = { for (float i = 0;;) { for (string j = \"\";;) {} j = \"a\"; } };\n"
        ),
        [Code::E0301]
    );
    assert_eq!(
        fte_codes("void() g = { for (;;) { float i; break; } string i; };\n"),
        []
    );
    // A local the statement finds again was not made there, and stays.
    assert_eq!(
        fte_codes("void() g = { float i; for (string i = \"\";;) {} };\n"),
        [Code::E0205]
    );
    // Only `for` ends its locals.
    assert_eq!(
        fte_codes("void() g = { while (1) { float i; break; } string i; };\n"),
        [Code::E0205]
    );
    // After the loop the name is the global again.
    let index = fte_index_of("float i;\nvoid() g = { for (string i = \"\";;) {} i = 1; };\n");
    let global = index
        .defs
        .iter()
        .position(|d| d.name == "i")
        .map(DefId::new)
        .unwrap();
    assert_eq!(index.refs.iter().filter(|r| r.def == global).count(), 1);
}

// spec FTEF-19.1: the qualifiers a declaration starts with are each read
// spec FTEF-15.1: written as such or after `__`
// spec FTEF-19.61: `register` is no qualifier, and undoes an `auto`
#[test]
fn qualifiers_are_read() {
    use crate::lower::{Qualifier, lower_file};
    let source = "nonstatic float a;\n__used float b;\nnosave float c;\n__strip float d;\n\
                  __ignore float e;\n__auto float g;\n__register float h;\n";
    let parse = qc_syntax::parse_with(source.as_bytes(), Dialect::Fteqcc);
    let decls = lower_file(&parse, Dialect::Fteqcc, crate::FileId::new(0)).decls;
    let qualifiers: Vec<Vec<Qualifier>> = decls.into_iter().map(|d| d.qualifiers).collect();
    assert_eq!(
        qualifiers,
        [
            vec![Qualifier::Nonstatic],
            vec![Qualifier::Used],
            vec![Qualifier::Nosave],
            vec![Qualifier::Strip],
            vec![Qualifier::Strip],
            vec![Qualifier::Auto],
            vec![],
        ]
    );
}

// spec FTEF-19.31: a character constant is a float, `_` a translation only when it is the callee
#[test]
fn character_constants_and_calls() {
    assert_eq!(fte_codes("float f = 'a';\n"), []);
    assert_eq!(fte_codes("string s = 'a';\n"), [Code::E0213]);
    // A call at global scope generates statements (FTEF-34.9).
    assert_eq!(
        fte_codes("string(float a) t = #6;\nstring s = t(5);\n"),
        [Code::E0345, Code::E0345, Code::E0214]
    );
}

// spec FTEF-19.7: the type with more parameters becomes the definition's, and an out parameter
// differs from one that is not
#[test]
fn optional_arguments_and_out_parameters() {
    assert_eq!(
        fte_codes(
            "float(float a) g;\nfloat(float a, optional float b) g = #6;\n\
             float(float a, optional float b) g;\n"
        ),
        [Code::W0209]
    );
    assert_eq!(
        fte_codes("void(float a, optional float c) g;\nvoid(float a) g = #6;\n"),
        [Code::W0209]
    );
    for out in ["__out float b", "__inout float b", "float &b"] {
        let source =
            format!("void(float a, {out}, optional float c) g;\nvoid(float a, float b) g = #6;\n");
        assert_eq!(fte_codes(&source), [Code::E0205, Code::E0211], "{source:?}");
    }
    assert_eq!(
        fte_codes("void(float a, float b, optional float c) g;\nvoid(float a, float b) g = #6;\n"),
        [Code::W0209]
    );
}

// spec FTEF-19.7: a declaration that replaces a variable is a new definition, which later uses
// refer to
#[test]
fn a_replaced_definition_is_the_one_used() {
    let index = fte_index_of(
        "void() anglemod = #6;\nvoid() anglemod = {};\nfloat(float a) anglemod = #7;\n\
         void() h = { anglemod(1); };\n",
    );
    let defs: Vec<_> = index
        .defs
        .iter()
        .enumerate()
        .filter(|(_, d)| d.name == "anglemod")
        .map(|(i, _)| DefId::new(i))
        .collect();
    assert_eq!(defs.len(), 2);
    let used: Vec<_> = index
        .refs
        .iter()
        .filter(|r| defs.contains(&r.def))
        .map(|r| r.def)
        .collect();
    assert_eq!(used, [defs[1]]);
}

// spec FTEF-19.10: an enum's value after `=` is of the base's kind and a constant with a value
// spec FTEF-22.3: a float converts to a vector, an integer not
#[test]
fn enum_values_of_other_bases() {
    assert_eq!(fte_codes("enum : vector { A = '1 2 3' };\n"), []);
    assert_eq!(fte_codes("enum : vector { A = 1 };\n"), []);
    assert_eq!(fte_codes("enum : vector { A = 1i };\n"), [Code::E0227]);
    assert_eq!(fte_codes("enum : string { A = 1 };\n"), [Code::E0227]);
    assert_eq!(fte_codes("enum : string { A = '1 2 3' };\n"), [Code::E0227]);
    assert_eq!(
        fte_codes("const float y;\nenum { A = y };\n"),
        [Code::E0228]
    );
    assert_eq!(fte_codes("enum : float { A };\n"), []);
    for word in ["vector", "string", "entity", "int"] {
        let source = format!("enum {word} {{ A }};\n");
        let found = fte_codes(&source);
        assert_eq!(found.first(), Some(&Code::W0224), "{source:?}");
        assert!(!found.contains(&Code::W0221), "{source:?}");
    }
    assert_eq!(fte_codes("enum void { A };\n"), [Code::W0224, Code::E0229]);
}

// spec FTEF-19.16: `extern` on what is no function is counted with no other storage class
#[test]
fn extern_and_static_on_a_variable() {
    assert_eq!(
        fte_messages("extern static float x;\n"),
        [(
            Code::W0214,
            "extern keyword may only apply to qc functions.".to_owned()
        )]
    );
}

// spec FTEF-19.86: an initialiser that is an expression is compared by its text, and an
// attribute before the type is refused, as the pinned FTEQCC refuses it
// spec FTEF-22.5: a module resolved without its preprocessing has no target, and its `extern`
// functions are not checked
#[test]
fn what_the_profile_does_not_model() {
    assert_eq!(fte_codes("float x = 1 + 1;\nfloat x = 2;\n"), [Code::E0363]);
    assert_eq!(fte_codes("float x = 1 + 1;\nfloat x = 1 + 1;\n"), []);
    // The check stage types it (FTEF-34.9).
    assert_eq!(fte_codes("string s = 1 + 1;\n"), [Code::E0213]);
    assert_eq!(fte_codes("extern void() g;\n"), []);
    let parse = qc_syntax::parse_with(b"[[alias(\"y\")]] float x;\n", Dialect::Fteqcc);
    let parsed: Vec<Code> = parse.diagnostics().iter().map(|d| d.code).collect();
    assert_eq!(parsed, [Code::E0203]);
}

// spec FTEF-19.16: autocvars, keyword names, `accumulate` on what is no function and the
// qualifiers FTEQCC ignores
// spec QCD-4.10: E0310 "Cannot use 'this' outside of an OO function"
// spec QCD-4.11: E0311 "Cannot use 'super' outside of an OO function"
// spec QCD-4.12: E0312 "class NAME has no super"
// spec QCD-3.30: E0230 "accumulate applies only to functions, not NAME"
// spec QCD-7.38: W0213 "Autocvar ..."
// spec QCD-7.67: W0221 "\"NAME\" keyword used as variable name - coexisting"
#[test]
fn intrinsics_autocvars_keywords_and_qualifiers() {
    let messages = |source: &str| -> Vec<String> {
        fte_messages(source).into_iter().map(|(_, m)| m).collect()
    };
    assert_eq!(
        messages("void() g = { local entity e; e = this; e = super; };\n"),
        [
            "Cannot use 'this' outside of an OO function",
            "Cannot use 'super' outside of an OO function"
        ]
    );
    assert_eq!(
        fte_only("void() g = { local float autocvar_x; };\nvoid() h = { autocvar_x = 1; };\n"),
        (
            Code::W0213,
            "Autocvar \"autocvar_x\" defined with local scope. promoting to global.".to_owned()
        )
    );
    assert_eq!(
        messages("const float autocvar_x = 1;\n"),
        [
            "Autocvar \"autocvar_x\" defined as constant. attempting to correct that for you.",
            // The definition made no constant, its initialiser would make it one.
            "Redeclaration of autocvar_x would change to const."
        ]
    );
    assert_eq!(
        fte_only("float var = 1;\n"),
        (
            Code::W0221,
            "\"var\" keyword used as variable name - coexisting".to_owned()
        )
    );
    assert_eq!(fte_codes("void() break = {};\n"), []);
    assert_eq!(
        fte_messages("__accumulate float x;\n"),
        [
            (Code::W0214, "function modifier on non-function.".to_owned()),
            (
                Code::E0230,
                "accumulate applies only to functions, not x".to_owned()
            )
        ]
    );
    assert_eq!(
        fte_only("const var float x = 1;\n").1,
        "Conflicting constness."
    );
    assert_eq!(
        fte_only("inline float x = 1;\n").1,
        "function modifier on non-function."
    );
    assert_eq!(
        messages("extern static void() g;\n"),
        ["Conflicting storage classes."]
    );
}

// spec FTEF-19.49: a refused default value ends the declaration before its name, which is then
// neither defined nor compared with an earlier definition
#[test]
fn a_refused_default_ends_the_declaration() {
    let cast = (Code::E0213, "Cannot cast from vector to float".to_owned());
    assert_eq!(
        fte_messages("void(float a, optional float b = '1 2 3') g;\nvoid() h = { g(1); };\n"),
        [
            cast.clone(),
            (Code::E0301, "Unknown value \"g\".".to_owned())
        ]
    );
    assert_eq!(
        fte_messages(
            "void(float a, optional float b = '1 2') g;\n\
             void(float a, optional float b = '1 2', float c) g;\n"
        ),
        [cast.clone(), cast]
    );
}

// spec FTEF-19.59: a static local redefining a local that is not static is a fatal error
// spec QCD-4.65: E0364 "static redefinition of NAME follows non-static definition."
#[test]
fn a_static_local_after_a_plain_one() {
    assert_eq!(
        fte_messages("void() f = { local float x; static float x; };\n"),
        [(
            Code::E0364,
            "static redefinition of x follows non-static definition.".to_owned()
        )]
    );
    assert_eq!(
        fte_codes("void() f = { static float x; static float x; };\n"),
        []
    );
    assert_eq!(
        fte_codes("void() f = { local float y;\nextern static float y; };\n"),
        []
    );
}

// spec FTEF-19.61: a global or static __auto needs memalloc; a local's qualifiers are checked
// spec QCD-4.66: E0365 "memalloc not yet defined, cannot define __auto NAME at global scope"
#[test]
fn auto_definitions_need_memalloc() {
    let memalloc = (
        Code::E0365,
        "memalloc not yet defined, cannot define __auto x at global scope".to_owned(),
    );
    assert_eq!(
        fte_messages("__auto float x;\n"),
        std::slice::from_ref(&memalloc)
    );
    assert!(fte_codes("void(float n) memalloc = #1;\n__auto float x;\n").is_empty());
    assert_eq!(
        fte_messages("void() f = { static __auto float x; };\n"),
        [
            (Code::W0214, "Conflicting storage classes.".to_owned()),
            memalloc
        ]
    );
    assert_eq!(
        fte_messages("void() f = { const var float x = 1; };\n"),
        [(Code::W0214, "Conflicting constness.".to_owned())]
    );
}

// spec FTEF-19.62: an array's size expression is folded; one that is no constant is an error
// spec QCD-4.67: E0366 "Array length is not a constant"
#[test]
fn array_sizes_are_folded() {
    let length = || (Code::E0366, "Array length is not a constant".to_owned());
    let bounds = |i: u32, n: u32| {
        (
            Code::W0249,
            format!("(constant) array index out of bounds (0 <= {i} < {n})"),
        )
    };
    assert_eq!(fte_messages("float n; float a[n];\n"), [length()]);
    assert_eq!(
        fte_messages("const float N = 3; float c[N];\nvoid() f = { c[3] = 1; c[2] = 1; };\n"),
        [bounds(3, 3)]
    );
    assert_eq!(
        fte_messages("const float N = 3; float c[N+1];\nvoid() f = { c[4] = 1; };\n"),
        [bounds(4, 4)]
    );
    assert_eq!(
        fte_messages("float n; void() f = { local float a[n]; };\n"),
        [length()]
    );
    assert_eq!(
        fte_messages("const float N = 2; void() f = { local float a[N]; a[2] = 1; };\n"),
        [bounds(2, 2)]
    );
    assert!(fte_codes("const float N = 3; float c[N];\nfloat c[3];\n").is_empty());
}

// spec FTEF-19.66: `CLASS::NAME` with no type is a `void`, an error but for a constructor
// spec QCD-4.77: E0376 "no type specified for CLASS::NAME. this is only allowed for constructors"
// spec FTEF-19.67: a parameter list after the name of an inline function type's definition is a
// function returning a function, which warns
// spec QCD-7.113: W0320 "Function returning function. Is this what you meant? (suggestion: use
// typedefs)"
#[test]
fn untyped_members_and_functions_returning_functions() {
    let messages = |source: &str| -> Vec<(Code, String)> {
        diagnostics(&fte_index_of(&format!(
            "class C : entity {{ void() C; nonvirtual void() m; }};\n{source}\n"
        )))
        .into_iter()
        .filter(|(_, message)| !message.ends_with("has no body"))
        .collect()
    };
    let untyped = (
        Code::E0376,
        "no type specified for C::m. this is only allowed for constructors".to_owned(),
    );
    assert_eq!(messages("C::m() = {};"), std::slice::from_ref(&untyped));
    assert!(messages("C::C() = {};").is_empty());
    assert_eq!(
        messages("C::m = {};"),
        [
            untyped,
            (
                Code::E0205,
                "Type mismatch on redeclaration of C::m. void, should be void()".to_owned()
            )
        ]
    );
    let returning = (
        Code::W0320,
        "Function returning function. Is this what you meant? (suggestion: use typedefs)"
            .to_owned(),
    );
    assert_eq!(
        messages("float() g() = { return 0; };"),
        std::slice::from_ref(&returning)
    );
    assert!(messages("typedef float() fn; fn k() = { return 0; };").is_empty());
    assert_eq!(
        messages("typedef float() fn(); fn h; float x = h;"),
        [
            (Code::W0320, returning.1),
            (
                Code::E0213,
                "Cannot cast from __function() to float".to_owned()
            ),
        ]
    );
}

// spec FTEF-19.68: a typedef named as a type FTEQCC defines must name that type
#[test]
fn typedefs_named_as_builtin_types() {
    let messages = |source: &str| diagnostics(&fte_index_of(source));
    let redeclared = |name: &str, to: &str| {
        (
            Code::E0219,
            format!("Cannot redeclare typedef {name} from {name} to {to}"),
        )
    };
    assert_eq!(
        messages("typedef vector float;\n"),
        [redeclared("float", "vector")]
    );
    assert_eq!(
        messages("typedef void() void;\n"),
        [redeclared("void", "void()")]
    );
    assert_eq!(
        messages("typedef float __int;\n"),
        [redeclared("__int", "float")]
    );
    assert!(messages("typedef float float;\ntypedef __int __int;\n").is_empty());
}

// spec FTEF-19.16: an intrinsic is looked up as a name first, `random` among them, and `this`
// and `super` are errors outside a member function, `super` also in a class with no parent
#[test]
fn intrinsics_are_names_first_and_this_needs_a_class() {
    let index =
        fte_index_of("float() random = #7;\nvoid() f = { local float r; r = random(); };\n");
    assert_eq!(errors(&index), Vec::<Code>::new(), "{:?}", messages(&index));
    let random = defs_named(&index, "random")[0];
    assert_eq!(index.refs.iter().filter(|r| r.def == random).count(), 1);
    let undeclared = fte_index_of("void() f = { local float r; r = random(); };\n");
    assert_eq!(errors(&undeclared), Vec::<Code>::new());
    let outside = fte_index_of("void() f = { local entity e; e = this; e = super; };\n");
    assert_eq!(errors(&outside), [Code::E0310, Code::E0311]);
    let orphan =
        fte_index_of("class C { void() m; };\nvoid() C::m = { local entity e; e = super; };\n");
    assert_eq!(messages(&orphan), ["class C has no super"]);
    let child = fte_index_of(
        "class B { };\nclass C : B { void() m; };\n\
         void() C::m = { local entity e; e = super; };\n",
    );
    assert_eq!(errors(&child), Vec::<Code>::new(), "{:?}", messages(&child));
}

// spec FTEF-19.45: FTEQCC reports an unknown name "Unknown value \"NAME\"." with a full stop, a
// scoped one with none; vanilla's has none
#[test]
fn unknown_values_end_with_a_full_stop_under_fteqcc() {
    let messages = |index: &ModuleIndex| -> Vec<String> {
        index
            .diagnostics
            .iter()
            .map(|d| d.diagnostic.message.clone())
            .collect()
    };
    let source = "float a;\nvoid() f = { a = nope; };\n";
    assert_eq!(messages(&fte_index_of(source)), ["Unknown value \"nope\"."]);
    assert_eq!(messages(&index_of(source)), ["Unknown value \"nope\""]);
}

// spec FTEF-19.51: after an attribute list alone the type may be left out, and is `int`
#[test]
fn an_omitted_type_after_attributes_is_int() {
    let cast = (
        Code::W0220,
        "Implicit cast from __int32 to string".to_owned(),
    );
    let on = "#pragma flag enable attributes\n";
    assert_eq!(
        analysed(&format!("{on}[[eraseable]] x = 5; string s = x;\n"), &[]),
        std::slice::from_ref(&cast)
    );
    assert_eq!(
        analysed(
            &format!("{on}void() g = {{ static [[eraseable]] y = 2; local string t = y; }};\n"),
            &[]
        ),
        [cast]
    );
}

// spec FTEF-19.52: an item of an enum of an integer base is a constant of that type, a float
// value converted with the conversion's warnings
#[test]
fn integer_enum_items_are_constants() {
    let messages = |source: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\n{source} float arr[1]; void() g = {{ arr[X] = 1; }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    assert_eq!(
        messages("enum E2 : int { C2 = 2, X };"),
        ["(constant) array index out of bounds (0 <= 3 < 1)"]
    );
    assert_eq!(
        messages("enum E5 : int { F = 2.5, X };"),
        [
            "Numerical overflow. 2.500000 will be rounded to 2",
            "(constant) array index out of bounds (0 <= 3 < 1)"
        ]
    );
    assert_eq!(
        messages("enum E6 : __uint32 { X = 5 };"),
        ["(constant) array index out of bounds (0 <= 5 < 1)"]
    );
    assert_eq!(
        messages("enum E3 : __uint32 { X = -1.5 };"),
        ["Numerical overflow. -1.500000 will be rounded to 0"]
    );
}

// spec FTEF-19.7: a declaration that replaces an unused definition (W0211) is a new
// definition, not a redeclaration of the one it replaces.
#[test]
fn a_replacing_declaration_is_no_redeclaration() {
    let source = "void() anglemod = #6;\nvoid() anglemod = {};\nfloat(float a) anglemod = #7;\n";
    let index = fte_index_of(source);
    let third = nth_offset(source, "anglemod", 2);
    let (def, location) = index
        .definition_at(FileId::new(0), third)
        .expect("the new anglemod");
    assert_eq!(location.span.start, third);
    // The body redeclares the builtin; the third declaration redeclares nothing.
    assert_eq!(index.redeclarations.len(), 1);
    assert_ne!(index.redeclarations[0].def, def);
    assert_eq!(
        index.redeclarations[0].location.span.start,
        nth_offset(source, "anglemod", 1)
    );
}

// spec FTEF-19.33: under `-Fcaseinsens` a type is found in any case where a declaration reads
// one, `QCC_TypeForName` searching its table so
#[test]
fn type_names_are_found_in_any_case() {
    let insens = ["-Fcaseinsens"];
    for source in [
        "Void() h = #6;\n",
        "VECTOR v;\n",
        "ENTITY e;\n",
        "String s;\n",
        ".Float f;\n",
        "Void(Float a) h = #6;\n",
        "typedef Entity e;\ne x;\n",
        "typedef float Foo;\nfoo x;\n",
        "typedef float foo;\nFOO x;\n",
        "struct S { float a; };\ns x;\n",
        "enum E { A, B };\ne x;\n",
        "class C { float x; };\nc a;\n",
        "__INT32 i;\n",
        "VARIANT v;\n",
    ] {
        assert_eq!(errors_with(source, &insens), [], "{source:?}");
    }
    // The same words as written are no type without the option, and `long` is none either way.
    for source in ["Void() h = #6;\n", "VECTOR v;\n", "typedef Entity e;\n"] {
        assert_eq!(passes_errors(source), [Code::E0203], "{source:?}");
    }
    assert_eq!(errors_with("Long x;\n", &insens), [Code::E0203]);
    assert_eq!(errors_with("Char x;\n", &insens), [Code::E0203]);
}

// spec FTEF-19.33: a typedef of a name differing in case from one made, with another type, is
// "Cannot redeclare typedef"
#[test]
fn a_typedef_in_another_case_is_a_redeclaration() {
    let insens = ["-Fcaseinsens"];
    assert_eq!(
        errors_with("typedef float Foo;\ntypedef string foo;\n", &insens),
        [Code::E0219]
    );
    assert_eq!(
        errors_with("typedef float Foo;\ntypedef float foo;\n", &insens),
        []
    );
    assert_eq!(
        passes_errors("typedef float Foo;\ntypedef string foo;\n"),
        []
    );
}

// spec FTEF-19.33: the members of a class are found in any case, by its name in any case, and
// an enum's value after `Scope::` is the exact one
#[test]
fn members_and_enum_values_in_any_case() {
    let insens = ["-Fcaseinsens"];
    let class = "class C { float x; void() f; };\nvoid() C::f = {};\n";
    assert_eq!(
        errors_with(
            &format!("{class}void() k = {{ local C a; C::F(a); }};\n"),
            &insens
        ),
        []
    );
    assert_eq!(
        errors_with(
            &format!("{class}void() k = {{ local C a; c::f(a); }};\n"),
            &insens
        ),
        []
    );
    // A member given a body again is "redeclaration of function body", in any case.
    assert_eq!(
        errors_with(&format!("{class}void() C::F = {{}};\n"), &insens),
        [Code::E0216]
    );
    assert_eq!(
        passes_errors(&format!("{class}void() C::f = {{}};\n")),
        [Code::E0216]
    );
    // An enum's value after `Scope::` is exact, the scope is a type found in any case.
    let enumeration = "enum E { A, B };\n";
    assert_eq!(
        errors_with(&format!("{enumeration}float y = e::A;\n"), &insens),
        []
    );
    assert_eq!(
        errors_with(&format!("{enumeration}float y = E::a;\n"), &insens),
        [Code::E0301]
    );
    assert_eq!(
        errors_with(&format!("{enumeration}float y = a;\n"), &insens),
        []
    );
    assert_eq!(
        errors_with("enum class E : float { A, B };\nE x = e::A;\n", &insens),
        []
    );
}

// spec FTEF-19.33: an enum's value is a new definition each time, found before an older one
#[test]
fn an_enums_values_are_new_definitions() {
    assert_eq!(
        module_codes_with(
            "enum { A, B };\n#pragma flag enable assumeint\nenum { A, B };\nstring s = B;\n",
            &[]
        ),
        [Code::W0220]
    );
}

// spec FTEF-19.34: the scope of `Scope::name` is a type, "is not a type" when it is none
#[test]
fn the_scope_of_a_scoped_name_is_a_type() {
    assert_eq!(
        passes_errors("void() f = { Nope::thing(); };\n"),
        [Code::E0203]
    );
    assert_eq!(
        passes_errors("enum E { A, B };\nfloat y = e::A;\n"),
        [Code::E0203]
    );
    assert_eq!(passes_errors("enum E { A, B };\nfloat y = E::A;\n"), []);
    assert_eq!(
        passes_errors("float Other::g = 1;\nvoid() f = { local float n = Other::g; };\n"),
        [Code::E0225, Code::E0203]
    );
    assert_eq!(passes_errors("typedef Void t;\n"), [Code::E0203]);
    assert_eq!(errors_with("typedef Void t;\n", &["-Fcaseinsens"]), []);
}

// spec FTEF-19.33: a struct is found in any case only under `-Fcaseinsens`
#[test]
fn a_struct_scope_is_exact_without_the_option() {
    assert_eq!(
        passes_errors("struct S { float a; };\nfloat s::g;\n"),
        [Code::E0225]
    );
}

// spec FTEF-19.20: a body's typedef is a type from its name to the end of its block, which a
// declaration straight after the block's `}` does not see; under `-Fcaseinsens` in any case
// spec FTEF-19.33: `-Fno-qcfuncs` leaves `string`, `vector` and `entity` no type in any case
#[test]
fn body_typedef_scopes_in_any_case() {
    let insens = ["-Fcaseinsens"];
    assert_eq!(passes_errors("void() f = { typedef float t; t x; };\n"), []);
    assert_eq!(
        passes_errors("void() f = { { typedef float t; }t x; };\n"),
        [Code::E0301, Code::E0204]
    );
    assert_eq!(
        errors_with("void() f = { typedef float T; t x; };\n", &insens),
        []
    );
    assert_eq!(
        errors_with("void() f = { { typedef float T; }t x; };\n", &insens),
        [Code::E0301, Code::E0204]
    );
    assert_eq!(
        errors_with("void() f = { t x; typedef float T; };\n", &insens),
        [Code::E0301, Code::E0204]
    );
    let no_qcfuncs = ["-Fcaseinsens", "-Fno-qcfuncs"];
    assert_eq!(errors_with("String s;\n", &no_qcfuncs), [Code::E0203]);
    assert_eq!(errors_with("Vector v;\n", &no_qcfuncs), [Code::E0203]);
    assert_eq!(errors_with("VOID() h = #6;\n", &no_qcfuncs), []);
}

// spec FTEF-19.85: the token soup that overflowed the stack on Linux (L-81, found from proptest
// seed 2136 of a run of `every_location_is_inside_its_file`): an enum named `enum`'s base reads
// back to itself through the includes; every location stays inside its file, on a small stack
#[test]
fn an_enum_based_on_itself_keeps_locations_inside() {
    let files = vec![
        "\n#endif\n enum enum \n#endif\n virtual: virtual: entity \n#include \"f1.qc\"\n \n#endif\n \
         typedef return \n#ifdef a\n typedef \n#include \"f1.qc\"\n accessor \n#endif\n $a \n#endif\n \
         return \"s\" this return ba if"
            .to_owned(),
        "enum \n#endif\n \n#define a b\n if \"s\" this vector \"s\"".to_owned(),
    ];
    let checked = std::thread::Builder::new()
        .stack_size(SMALL_STACK)
        .spawn(move || {
            let mut db = db_of(&files, Dialect::Fteqcc);
            index_inside(&files, &db.module_index(&ids(&files)))?;
            analysis_inside(&files, &db.analyze_module(&input(&files)))
        })
        .unwrap()
        .join()
        .unwrap();
    checked.unwrap();
}

/// A stack with room for any build's frames, instrumented or not, that a recursion with no
/// bound still overflows at once rather than after the default stack (L-81).
const SMALL_STACK: usize = 1024 * 1024;

/// The diagnostics of the FTEQCC file `source` read with the command line `args`.
fn settings_analysed(source: &str, args: &[&str]) -> Vec<(Code, String)> {
    let (_, diagnostics, _) = analyse(source, args);
    diagnostics
}

/// The database, the diagnostics and the module index of the FTEQCC file `source` read with the
/// command line `args`.
fn analyse(source: &str, args: &[&str]) -> (Db, Vec<(Code, String)>, crate::ModuleIndex) {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        source.as_bytes().to_vec(),
    );
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FileId::new(0)],
        command_line: CommandLine::new(args),
        ..ModuleInput::default()
    });
    let diagnostics = analysis
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect();
    (db, diagnostics, analysis.index.clone())
}

fn settings_codes(source: &str, args: &[&str]) -> Vec<Code> {
    settings_analysed(source, args)
        .into_iter()
        .map(|(c, _)| c)
        .collect()
}

const SHADOW: &str = "float x = 1;\nvoid(float x) g = {};\n";

// spec FTEF-19.22: a definition's warning is reported as the settings stand: ignored, a warning
// or an error, E0125, with its text
#[test]
fn definition_warnings_follow_the_settings() {
    assert_eq!(settings_codes(SHADOW, &[]), [Code::W0208]);
    assert_eq!(settings_codes(SHADOW, &["-Wno-F306"]), []);
    assert_eq!(
        settings_analysed(SHADOW, &["-Werror-F306"]),
        [(
            Code::E0125,
            "Local \"x\" hides global with same name and type".to_owned()
        )]
    );
    assert_eq!(settings_codes(SHADOW, &["-Werror"]), [Code::E0125]);
    assert_eq!(settings_codes(SHADOW, &["-Wno-F306", "-Werror"]), []);
    assert_eq!(settings_codes(SHADOW, &["-Werror", "-Wno-F306"]), []);
    assert_eq!(settings_codes(SHADOW, &["-Wnone"]), []);
    assert_eq!(settings_codes(SHADOW, &["-Wno-mundane"]), []);
    // `#pragma warning` changes the settings from where it stands.
    let pragma = "#pragma warning disable F306\nfloat x = 1;\nvoid(float x) g = {};\n\
                  #pragma warning error F306\nvoid(float x) h = {};\n";
    assert_eq!(settings_codes(pragma, &[]), [Code::E0125]);
}

// spec FTEF-19.22: the parser's warnings follow the settings too, and the nameless warnings only
// the options that reach every warning
#[test]
fn parser_and_nameless_warnings_follow_the_settings() {
    let unsigned_float = "unsigned float x;\n";
    assert_eq!(settings_codes(unsigned_float, &[]), [Code::W0226]);
    assert_eq!(settings_codes(unsigned_float, &["-Wno-unimplemented"]), []);
    assert_eq!(settings_codes(unsigned_float, &["-Werror"]), [Code::E0125]);
    let semicolon = "float x\n";
    assert_eq!(settings_codes(semicolon, &[]), [Code::W0203]);
    assert_eq!(settings_codes(semicolon, &["-Werror"]), [Code::E0125]);
    assert_eq!(settings_codes(semicolon, &["-Wnone"]), []);
    // W0311 is this project's own, and no setting changes it.
    assert_eq!(qc_preproc::FteWarning::of_code(Code::W0311), None);
    assert_eq!(qc_preproc::FteWarning::of_code(Code::W0201), None);
}

// spec FTEF-19.22: each warning code is the warning FTEQCC gives its text with
#[test]
fn warning_codes_are_fteqcc_warnings() {
    use qc_preproc::FteWarning as W;
    for (code, warning) in [
        (Code::W0203, W::UndesirableConvention),
        (Code::W0204, W::PointlessStatement),
        (Code::W0313, W::PointlessStatement),
        (Code::W0205, W::UnexpectedPunct),
        (Code::W0215, W::UnexpectedPunct),
        (Code::W0206, W::CompatibilityHack),
        (Code::W0210, W::CompatibilityHack),
        (Code::W0211, W::CompatibilityHack),
        (Code::W0223, W::CompatibilityHack),
        (Code::W0207, W::DuplicateDefinition),
        (Code::W0208, W::SameNameAsGlobal),
        (Code::W0209, W::TypeMismatchRedecOptional),
        (Code::W0212, W::RedeclarationMismatch),
        (Code::W0213, W::MisusedAutocvar),
        (Code::W0214, W::IgnoredKeyword),
        (Code::W0226, W::IgnoredKeyword),
        (Code::W0216, W::MemberNotDefined),
        (Code::W0217, W::NotStandardBehaviour),
        (Code::W0218, W::GmqccSpecific),
        (Code::W0219, W::NotConstant),
        (Code::W0220, W::LaxCast),
        (Code::W0221, W::KeywordDisabled),
        (Code::W0222, W::ParamWithNoName),
        (Code::W0224, W::DeprecatedSyntax),
        (Code::W0225, W::EnumflagsNotInteger),
        (Code::W0312, W::DuplicateLabel),
        (Code::W0314, W::DeprecatedVariable),
    ] {
        assert_eq!(W::of_code(code), Some(warning), "{code:?}");
    }
}

// spec FTEF-19.23: an engine name's strings are read with the flags in force there
#[test]
fn engine_names_are_read_with_the_flags() {
    let name = |source: &str| {
        let (db, _, _) = analyse(source, &[]);
        let decls = db.expanded_decls(FileId::new(0)).unwrap();
        let decl = decls.decls.iter().find(|d| d.name == "f").unwrap();
        match &decl.literal() {
            Some(LiteralValue::Builtin { name, .. }) => name.clone(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        name("#pragma flag disable qcfuncs\nvoid() f = #\"a\\101\";\n").as_deref(),
        Some("aA")
    );
    assert_ne!(name("void() f = #\"a\\101\";\n").as_deref(), Some("aA"));
}

// spec FTEF-19.24: `assumeint` and `assumedouble` type the numbers after the pragma
#[test]
fn assumed_types_from_the_pragma() {
    assert_eq!(
        settings_analysed("#pragma flag enable assumeint\nstring s = 5;\n", &[]),
        [(
            Code::W0220,
            "Implicit cast from __int32 to string".to_owned()
        )]
    );
    assert_eq!(settings_codes("string s = 5;\n", &[]), [Code::E0213]);
    assert_eq!(
        settings_codes("#pragma flag enable assumeint\nfloat x = 5;\nint x;\n", &[]),
        [Code::E0205]
    );
    assert_eq!(
        settings_codes("#pragma flag enable assumeint\nfloat x = 'a';\n", &[]),
        []
    );
    assert_eq!(
        settings_analysed("#pragma flag enable assumedouble\nstring s = 1.5;\n", &[]),
        [(
            Code::E0213,
            "Cannot cast from __double to string".to_owned()
        )]
    );
    assert_eq!(
        settings_codes("string s = 5;\n", &["-Fassumeint"]),
        [Code::W0220]
    );
}

// spec FTEF-19.33: under `-Fcaseinsens` a use finds a definition of the name in any case, and
// a definition is never one of another case
#[test]
fn case_insensitive_names() {
    let source = "float Foo;\nvoid() g = { foo = 1; };\n";
    assert_eq!(settings_codes(source, &[]), [Code::E0301]);
    let (_, diagnostics, index) = analyse(source, &["-Fcaseinsens"]);
    assert_eq!(diagnostics, []);
    let foo = index
        .defs
        .iter()
        .position(|d| d.name == "Foo")
        .map(DefId::new)
        .unwrap();
    assert_eq!(index.refs.iter().filter(|r| r.def == foo).count(), 1);
    assert_eq!(
        settings_codes(source, &["-Fcaseinsens", "-Fno-caseinsens"]),
        [Code::E0301]
    );
    // The name as written wins.
    let (_, _, index) = analyse(
        "float Foo;\nfloat FOO;\nvoid() g = { FOO = 1; };\n",
        &["-Fcaseinsens"],
    );
    let exact = index
        .defs
        .iter()
        .position(|d| d.name == "FOO")
        .map(DefId::new)
        .unwrap();
    assert!(index.refs.iter().any(|r| r.def == exact));
    // A local before a global.
    let (_, _, index) = analyse(
        "float FOO;\nvoid() g = { float Foo; foo = 1; };\n",
        &["-Fcaseinsens"],
    );
    let local = index
        .defs
        .iter()
        .position(|d| d.name == "Foo")
        .map(DefId::new)
        .unwrap();
    assert!(index.refs.iter().any(|r| r.def == local));
    assert_eq!(
        settings_codes("float Foo;\nstring foo;\n", &["-Fcaseinsens"]),
        []
    );
    // Of several in other cases, the one defined last.
    assert_eq!(
        settings_codes(
            "float Foo = 1;\nstring FOO = \"a\";\nfloat x = foo;\n",
            &["-Fcaseinsens"]
        ),
        [Code::E0213]
    );
    assert_eq!(
        settings_codes(
            "string FOO = \"a\";\nfloat Foo = 1;\nfloat x = foo;\n",
            &["-Fcaseinsens"]
        ),
        []
    );
    assert_eq!(
        settings_codes("typedef float Foo;\nFOO x;\n", &["-Fcaseinsens"]),
        []
    );
    // A `for` statement's local is gone after it in any case too (FTEF-19.19).
    let after_loop = "void() g = { for (float I = 0; I < 3; I = I + 1) {} i = 1; };\n";
    assert_eq!(settings_codes(after_loop, &["-Fcaseinsens"]), [Code::E0301]);
    // A global's initialiser and a member access outside a function find names in any case.
    assert_eq!(
        settings_codes(
            "entity E;\n.float fld;\nvoid() g = { e.fld = 1; };\n",
            &["-Fcaseinsens"]
        ),
        []
    );
    assert_eq!(
        settings_codes("typedef float Foo;\nFOO x;\n", &[]),
        [Code::E0203]
    );
}

// spec FTEF-19.27: the module's source in source form is parsed past a `#!` line
#[test]
fn a_module_source_is_parsed_past_its_hash_bang() {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("progs.src"),
        b"#!/usr/bin/fteqcc\nfloat x;\n".to_vec(),
    );
    db.set_file(
        FileId::new(1),
        PathBuf::from("t.qc"),
        b"float y;\n".to_vec(),
    );
    let before = db.parse(FileId::new(0));
    db.analyze_module(&ModuleInput {
        root: Some(FileId::new(0)),
        compiled: vec![FileId::new(0), FileId::new(1)],
        ..ModuleInput::default()
    });
    let after = db.parse(FileId::new(0));
    assert!(after.diagnostics().is_empty(), "{:?}", after.diagnostics());
    assert_ne!(before.diagnostics().len(), 0);
    assert_eq!(db.parse(FileId::new(1)).diagnostics().len(), 0);
    // A file that is the module's source no longer is a plain file again.
    db.analyze_module(&ModuleInput {
        compiled: vec![FileId::new(1)],
        ..ModuleInput::default()
    });
    assert_ne!(db.parse(FileId::new(0)).diagnostics().len(), 0);
}

// spec FTEF-19.28: with `qcfuncs` off on the command line, `string`, `vector` and `entity` are no
// type names, and their `__` names are
#[test]
fn core_type_names_without_qcfuncs() {
    assert_eq!(
        settings_analysed("vector v;\n", &["-Fno-qcfuncs"]),
        [(Code::E0203, "\"vector\" is not a type".to_owned())]
    );
    assert_eq!(
        settings_codes("string s;\nentity e;\n", &["-Kno-qcfuncs"]),
        [Code::E0203, Code::E0203]
    );
    assert_eq!(
        settings_codes(
            "__string s;\n__vector v;\n__entity e;\nfloat f;\n",
            &["-Fno-qcfuncs"]
        ),
        []
    );
    assert_eq!(settings_codes("vector v;\n", &[]), []);
    assert_eq!(
        settings_codes("#pragma flag disable qcfuncs\nvector v;\n", &[]),
        []
    );
}

// spec FTEF-19.33: under `-Fcaseinsens` a class is found in any case by `Class::member`, a
// member's definition and a parent's name, as `QCC_TypeForName` searches its table
#[test]
fn a_class_is_found_in_any_case() {
    let class = "class Foo { float a; void() m = {}; };\n";
    for rest in [
        "void() g = { foo::m(); };\n",
        "void() foo::n = {};\n",
        "class Bar : foo { };\nvoid() g = { Bar::m(); };\n",
    ] {
        let source = format!("{class}{rest}");
        let errors = |args: &[&str]| -> Vec<Code> {
            settings_codes(&source, args)
                .into_iter()
                .filter(|c| c.is_error())
                .collect()
        };
        assert_eq!(errors(&["-Fcaseinsens"]), [], "{source}");
        assert_ne!(errors(&[]), [], "{source}");
    }
}

// spec FTEF-19.8: an array's size is recorded, a written one or its initialiser's count; no
// array has none
#[test]
fn array_sizes_are_recorded() {
    let i = index("float a[3];\nstring s[] = { \"x\", \"y\" };\nfloat f;\n");
    assert_eq!(i.array_len(def(&i, "a")), Some(3));
    assert_eq!(i.array_len(def(&i, "s")), Some(2));
    assert_eq!(i.array_len(def(&i, "f")), None);
}

// spec FTEF-19.10: each enum item's value is recorded, a float's bits or an integer's
#[test]
fn enum_values_are_recorded() {
    let i = index("enum { A, B = 4 };\nenum : int { C, D };\n");
    let words = |name: &str| i.initial_values[&def(&i, name)].words().to_vec();
    assert_eq!(words("A"), [0.0_f32.to_bits()]);
    assert_eq!(words("B"), [4.0_f32.to_bits()]);
    assert_eq!(words("D"), [1]);
}

// spec FTEF-19.3: an initialised global is a constant unless `var` makes it a variable
#[test]
fn constants_are_recorded() {
    let i = index("float a = 1;\nvar float b = 1;\nfloat c;\nenum { E };\n");
    assert!(i.constants.contains(&def(&i, "a")));
    assert!(!i.constants.contains(&def(&i, "b")));
    assert!(!i.constants.contains(&def(&i, "c")));
    assert!(i.constants.contains(&def(&i, "E")));
}

// spec FTEF-19.77: after a qualifier a type `QCC_TypeForName` finds, or a C type word, is the
// declaration's type, so a definition of it with no name is "not a name", and one with `;`
// declares nothing; a name that is no type has its type left out, an `int`
#[test]
fn a_type_after_a_qualifier_is_the_type() {
    let not_a_name = || [(1, "\"=\" - not a name".to_owned())];
    for source in [
        "const float = 1;\n",
        "const int = 0i;\n",
        "const unsigned = 1;\n",
        "__unused float = 1;\n",
        "noref string = \"a\";\n",
        "typedef float t; const t = 1;\n",
    ] {
        assert_eq!(lined(source), not_a_name(), "{source}");
    }
    for source in [
        "static entity;\n",
        "var vector;\n",
        "typedef float t; static t;\n",
        "static x;\n",
        "const k = 5;\n",
    ] {
        assert_eq!(lined(source), [], "{source}");
    }
}

// spec FTEF-19.20: the type of a definition that declares no name is still a type that must
// be: a class member `T;` and a definition whose name is missing, after the one before it lost
// its `;`, are "not a type" for a name no type has, and a type that is one is not
#[test]
fn a_type_with_no_name_after_it_is_checked() {
    let messages = |source: &str| -> Vec<String> {
        lined(source)
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    let not_a_type = |name: &str| format!("\"{name}\" is not a type");
    let member = "entity self;\nclass C1 : entity\n{\nm2;\nvoid() M3;\n};\n";
    assert!(messages(member).contains(&not_a_type("m2")));
    let typed = "entity self;\ntypedef float T;\nclass C1 : entity\n{\nT;\n};\n";
    assert!(!messages(typed).iter().any(|m| m.ends_with("is not a type")));
    let lost = "entity entity f6(void)\n{\n};\n";
    assert!(messages(lost).contains(&not_a_type("f6")));
    assert!(messages("m2(void) {};\n").contains(&not_a_type("m2")));
}

// spec FTEF-19.70: a `static` local's value is a constant whatever expression gives it
#[test]
fn a_static_local_takes_only_a_constant() {
    let found = |local: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\nfloat x; const float k = 2; float(float a) h = {{ return a; }};\n\
             void() g = {{ {local} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    for value in ["x + 1", "-x", "[x, 0, 0]", "h(1)"] {
        let ty = if value.starts_with('[') {
            "vector"
        } else {
            "float"
        };
        assert_eq!(
            found(&format!("static {ty} y = {value};")),
            ["initializer for 'y' is not constant"],
            "{value}"
        );
        assert!(
            found(&format!("local {ty} y = {value};")).is_empty(),
            "{value}"
        );
        assert!(
            found(&format!("const {ty} y = {value};")).is_empty(),
            "{value}"
        );
    }
    assert!(found("static float y = 1 + 2;").is_empty());
    assert!(found("static float y = k * 2;").is_empty());
}

// spec FTEF-19.71: at global scope an unknown name in a value is a global `variant`
#[test]
fn an_unknown_global_value_is_a_variant() {
    let check = |source: &str, expected: &[&str]| {
        let mut found: Vec<String> = diags(&format!("{source}\nvoid() main = {{}};\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect();
        found.sort();
        let mut expected: Vec<String> = expected.iter().map(|&m| m.to_owned()).collect();
        expected.sort();
        assert_eq!(found, expected, "{source}");
    };
    let unknown = "Unknown value \"nope\".";
    let not_constant = "initializer for 'u' is not constant";
    check("float u = nope;", &[unknown, not_constant]);
    check("float u = -nope;", &[unknown, "type mismatch for -"]);
    check(
        "float u = nope + 1;",
        &[
            unknown,
            "Unable to generate statements at global scope (ADD_F).",
            not_constant,
        ],
    );
    check(
        "float u = nope[1];",
        &[
            unknown,
            not_constant,
            "Missing semicolon at end of definition",
            "\"[\" is not a type",
        ],
    );
    check(
        "float u = nope; float v = nope;",
        &[unknown, not_constant, "initializer for 'v' is not constant"],
    );
}

// spec FTEF-19.72: a global's value naming a variable that converts by opcodes is read at
// global scope
// spec FTEF-27.15: the emulated signed right shift's jumps are statements there too
#[test]
fn a_converted_variable_is_read_at_global_scope() {
    let found = |source: &str| -> Vec<String> {
        diags(&format!("{source}\nvoid() main = {{}};\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    let at_global = |op: &str| format!("Unable to generate statements at global scope ({op}).");
    let not_constant = "initializer for 'q' is not constant".to_owned();
    assert_eq!(
        found("int x; float q = x;"),
        [
            "itof emulation: denormals are unsafe x".to_owned(),
            at_global("DIV_F"),
            not_constant.clone(),
        ]
    );
    assert_eq!(
        found("float x; int q = x;"),
        [
            "ftoi emulation: denormals are unsafe".to_owned(),
            at_global("MUL_F"),
            not_constant.clone(),
        ]
    );
    assert_eq!(
        found("#pragma target fte\nint x; float q = x;"),
        [at_global("CONV_IF"), not_constant.clone()]
    );
    assert_eq!(found("const int x = 2; float q = x;"), Vec::<String>::new());
    assert_eq!(found("int x; int q = x;"), [not_constant]);
    let narrow = found("__int8 c; float q = c;");
    let at = |op: &str| narrow.iter().position(|m| *m == at_global(op));
    assert!(
        at("LT_F") < at("IFNOT") && at("IFNOT").is_some(),
        "{narrow:?}"
    );
    assert!(
        at("IFNOT") < at("GOTO") && at("GOTO").is_some(),
        "{narrow:?}"
    );
}

// spec FTEF-19.69: an unknown name is a `variant` defined in its function, which its later uses
// there find, and which the checks after it read
#[test]
fn an_unknown_name_is_a_variant_of_its_function() {
    let found = |source: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\nfloat x; float farr[2];\n{source}\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let unknown = "Unknown value \"nope\".";
    assert_eq!(found("void() f = { x = nope; x = nope; };"), [unknown]);
    assert_eq!(
        found("void() f = { x = nope; };\nvoid() g = { x = nope; };"),
        [unknown, unknown]
    );
    assert_eq!(found("void() f = { x = nope; };\nfloat nope;"), [unknown]);
    assert_eq!(
        found("void() f = { x = nope[1]; };"),
        [unknown, "expected ;, found ["]
    );
    assert_eq!(
        found("void() f = { x = nope.y; };"),
        [unknown, "expected ;, found ."]
    );
    assert_eq!(
        found("void() f = { nope[1] = 2; };"),
        [
            unknown,
            "Statement does not do anything",
            "expected ;, found ["
        ]
    );
    assert_eq!(
        found("void() f = { if (nope) x = 1; };"),
        [unknown, "conditional type mismatch: variant"]
    );
    assert_eq!(found("void() f = { x = farr[nope]; };"), [unknown]);
    assert_eq!(
        found("struct S { float a; }; S s1;\nvoid() f = { s1 = nope(1); };"),
        [unknown]
    );
    assert!(
        found("struct S { float a; }; S s1; __variant va;\nvoid() f = { s1 = va; va = s1; };")
            .is_empty()
    );
}

// spec FTEF-19.36, QCD-3.49: an enumerator of a named enum given again with another value is
// "already declared"; an anonymous enum or the same value is not
#[test]
fn an_enumerator_given_again_is_refused() {
    check(
        Code::E0251,
        &["enum E { A, A };", "enum E { A, B, A };"],
        &[
            "enum { A, A };",
            "enum E { A = 1, A = 1 };",
            "enum E { A }; enum E { A };",
            "enum E { A, B }; enum E { B };",
        ],
    );
}

// spec FTEF-19.38: a type's name is no value, but the operand of `sizeof` and of `spawn`
#[test]
fn a_type_name_is_no_value() {
    for source in [
        "struct S { float a; }; void() g = { local float q = S; };",
        "struct S { float a; }; S x; void() g = { x = S(1); };",
        "class C { float a; }; void() g = { local float q = C; };",
        "typedef float t; void() g = { local float q = t; };",
        "enum E { A }; void() g = { local float q = E; };",
    ] {
        assert_eq!(declared_errors(source, &[]), [Code::E0301], "{source}");
    }
    assert_eq!(
        declared_errors(
            "struct S { float a; }; void() g = { local float q = sizeof(S); };",
            &[]
        ),
        []
    );
}

// spec FTEF-19.39: an element of a variable is no constant initialiser
#[test]
fn an_element_of_a_variable_is_not_constant() {
    for source in [
        "float x[2]; float y = x[1];",
        "extern \"C\" { float x[2]; float y = x[1]; }",
        "float x[2]; void() g = { static float y = x[1]; };",
    ] {
        assert_eq!(declared_errors(source, &[]), [Code::E0214], "{source}");
    }
    assert_eq!(
        declared_errors("const float x[2] = {1, 2}; float y = x[1];", &[]),
        []
    );
}

// spec FTEF-19.40, QCD-4.17: a call of a name whose type is a value's is "not a function"
#[test]
fn a_value_is_not_called() {
    for source in [
        "float x; void() g = { x(); };",
        "vector x; void() g = { local float y = x(); };",
        "struct S { float a; }; S x; void() g = { x(); };",
    ] {
        assert_eq!(declared_errors(source, &[]), [Code::E0256], "{source}");
    }
}

// spec FTEF-19.41: a function with no body is one whether a global or a member, and a typedef
// of a function type names one
#[test]
fn a_function_with_no_body_is_refused() {
    for source in [
        "class C { void() m; };",
        "class C { virtual void() m; };",
        "class C { C(void); };",
        "typedef float fn(float); fn x;",
        "extern \"C\" { typedef float (*fp)(float); fp x; }",
    ] {
        assert_eq!(declared_errors(source, &[]), [Code::E0211], "{source}");
    }
    for source in [
        "class C { void() m; }; void C::m(void) { };",
        "class C { void() m = #5; };",
        "extern \"C\" { typedef float (*fp)(float); fp x = 0; }",
    ] {
        assert_eq!(declared_errors(source, &[]), [], "{source}");
    }
}

// spec FTEF-19.42: a state in a member names a member declared before it, a `void()`
#[test]
fn a_state_in_a_member_names_a_void_function() {
    check(
        Code::E0309,
        &["class C { float() m = [1, m] { return 1; }; };"],
        &["class C { void() m = [1, m] {}; };"],
    );
    assert_eq!(
        declared_errors("class C { void() m = [1, n] {}; void() n = {}; };", &[]),
        [Code::E0211]
    );
    assert_eq!(
        declared_errors("$frame run\nvoid() g = [$RUN, G] {};", &["-Fcaseinsens"]),
        []
    );
}

// spec FTEF-19.35: a type written with no declarator has its type names checked
// spec FTEF-21.22: `(x)` of a name that is no type is "expected function arg list"
#[test]
fn a_type_with_no_declarator_is_checked() {
    for source in [
        "float (x);",
        "float (x)(float);",
        "void() g = { local float (x); };",
        "struct S2 { float b; }; S2 (x);",
        "struct S { float a; } (x);",
    ] {
        assert_eq!(declared_errors(source, &[]), [Code::E0204], "{source}");
    }
}

// spec FTEF-19.43: a cast's or `sizeof`'s name that is no type is refused, in any case under
// `-Fcaseinsens`; `struct s` is a tag in either case
#[test]
fn a_casts_type_name_is_a_type() {
    // `(T *)0` is FTEQCC's "Unknown value \"T\"" and "\")\" - not a name"; the parser's
    // message comes first here.
    assert_eq!(
        declared_errors("void() g = { (T *)0; };", &[]),
        [Code::E0201, Code::E0301]
    );
    for (source, code) in [
        ("void() g = { local float x = sizeof(T *); };", Code::E0203),
        ("void() g = { local float x = sizeof(T); };", Code::E0301),
    ] {
        assert_eq!(declared_errors(source, &[]), [code], "{source}");
    }
    // FTEF-16.15: a lone name that is no type is a value in parentheses, here an unknown one.
    assert_eq!(
        declared_errors("void() g = { (T)0; };", &[]),
        [Code::E0204, Code::E0301]
    );
    let sizeof_s = "struct S { float a; }; void() g = { local float x = sizeof(s); };";
    assert_eq!(declared_errors(sizeof_s, &["-Fcaseinsens"]), []);
    assert_eq!(declared_errors(sizeof_s, &[]), [Code::E0301]);
    let tag = "struct S { float a; }; void() g = { (struct s *)0; };";
    assert_eq!(declared_errors(tag, &["-Fcaseinsens"]), []);
    assert_eq!(declared_errors(tag, &[]), []);
}

// spec FTEF-19.44: an enum whose base is a class or struct, by the legacy form or after `:`,
// has values no number gives
#[test]
fn an_enum_based_on_a_class_is_refused() {
    check(
        Code::E0229,
        &[
            "class E { float e; }; enum E { A };",
            "class E; enum E { A = 1 };",
            "struct E { float a; }; enum E { A };",
            "struct S { float a; }; enum E : S { A };",
            "class E { float e; }; struct S { enum E { A } e; };",
        ],
        &["enum E { A }; enum E { B };", "enum E : float { A };"],
    );
}

// spec FTEF-19.9: a typedef named as a struct, class, accessor or enum is "Cannot redeclare
// typedef", in any case under `-Fcaseinsens`, unless it names that type
#[test]
fn a_typedef_named_as_another_type_is_refused() {
    check(
        Code::E0219,
        &[
            "struct S { float a; }; typedef float S;",
            "class C { float a; }; typedef float C;",
            "accessor A : float; typedef float A;",
            "class E { float e; }; typedef enum { A } E;",
        ],
        &[
            "union U { float a; }; typedef float u;",
            "struct S { float a; }; typedef struct S S;",
        ],
    );
    assert_eq!(
        declared_errors("union U { float a; }; typedef float u;", &["-Fcaseinsens"]),
        [Code::E0219]
    );
    assert_eq!(
        declared_errors(
            "union U { float a; }; typedef float t, *u;",
            &["-Fcaseinsens"]
        ),
        [Code::E0219]
    );
    assert_eq!(
        declared_errors(
            "union U { float a; }; typedef float t, u[2];",
            &["-Fcaseinsens"]
        ),
        []
    );
}

// spec FTEF-19.85: an enum's base is read before the enum's type is made, so a base naming the
// enum is no type, alone, in a field, as a function's return or as a strict enum's; and a base
// leading back to the enum through another enum's, or an accessor's or a typedef's through an
// enum's, makes no type the model follows forever (L-81)
#[test]
fn an_enum_base_naming_the_enum_is_no_type() {
    for source in [
        "enum E : E { A };",
        "enum E : .E { A };",
        "enum class E : E { A };",
        "enum E : F { A }; enum F : E { B };",
        "enum E : E() { A };",
        "enum E : A { x }; accessor A : E; void() g = { local A a; a = a; };",
        "enum E : T { A }; typedef E T; void() g = { local T a; a = a; };",
    ] {
        assert_eq!(declared_errors(source, &[]), [Code::E0203], "{source}");
    }
    // A name already a type is read as the legacy base, and fails at the `:` (FTEF-19.10).
    for source in [
        "enum E { A }; enum E : E { B };",
        "enum E { A }; enum E : float { B };",
        "typedef float E; enum E : float { B };",
    ] {
        assert_eq!(declared_errors(source, &[]), [Code::E0204], "{source}");
    }
    // An enum with no name, after one declared again, has no word for its `:` to follow.
    for (source, args) in [
        ("enum E { A }; enum E { A }; enum : float { B };", &[][..]),
        ("enum E { A }; enum : float { B };", &["-Fautoproto"][..]),
    ] {
        assert_eq!(declared_errors(source, args), [], "{source}");
    }
    assert_eq!(declared_errors("enum F { B }; enum E : F { A };", &[]), []);
}

// spec FTEF-19.41: a `virtual` function member of a struct is `Struct::member`, which needs a
// body; a `static` or `virtual` member takes one
#[test]
fn a_virtual_struct_member_needs_a_body() {
    assert_eq!(
        declared_errors("struct S { virtual void() m; };", &[]),
        [Code::E0211]
    );
    for source in [
        "struct S { virtual void() m = {}; };",
        "struct S { float a; static void() m = {}; };",
        "struct S { void() m; };",
    ] {
        assert_eq!(declared_errors(source, &[]), [], "{source}");
    }
}

// spec FTEF-19.43: a literal cast to a type is a value of that type, which the definition's
// type must take
#[test]
fn a_cast_literal_is_a_value_of_its_type() {
    for source in [
        "void() g = { local float x = (entity)0; };",
        "void() g = { local float x = (void)0; };",
        "class C { float a; }; void() g = { local float x = (C)0; };",
        "struct S { float a; }; void() g = { local float x = (struct S)0; };",
    ] {
        assert_eq!(declared_errors(source, &[]), [Code::E0213], "{source}");
    }
    for source in [
        "void() g = { local entity x = (entity)0; };",
        "void() g = { local float x = (float)0; };",
        "void() g = { local float x = (int)0; };",
    ] {
        assert_eq!(declared_errors(source, &[]), [], "{source}");
    }
}

// spec FTEF-19.36, FTEF-19.33: an enumerator in another case is another name, under
// `-Fcaseinsens` too, while the enum is found in any case
#[test]
fn an_enumerator_in_another_case_is_another_name() {
    assert_eq!(
        declared_errors("enum E { A = 1, a = 2 };", &["-Fcaseinsens"]),
        []
    );
    assert_eq!(
        declared_errors("enum E { A = 1, A = 2 };", &["-Fcaseinsens"]),
        [Code::E0251]
    );
}

// spec FTEF-19.48: a global initialised with an unknown name is no constant, but for a scoped one
#[test]
fn an_unknown_initialiser_is_no_constant() {
    assert_eq!(
        declared_errors("float y = B;", &[]),
        [Code::E0214, Code::E0301]
    );
    assert_eq!(
        declared_errors("void() g = { static float x = B; };", &[]),
        [Code::E0214, Code::E0301]
    );
    assert_eq!(
        declared_errors("void() g = { local float x = B; };", &[]),
        [Code::E0301]
    );
}

// spec FTEF-19.80: `nil` with no definition is the integer constant 0, so a global or `static`
// initialised with it is no unknown value
#[test]
fn nil_initialises_a_global_as_zero() {
    assert_eq!(
        declared_errors(
            "string s = nil; var void(float) fp = nil; const float k = nil;",
            &[]
        ),
        []
    );
    assert_eq!(
        declared_errors("void() g = { static float x = nil; };", &[]),
        []
    );
}
