// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-30 Terms: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-30.

use qc_diag::Code;

use crate::tests::fixtures::classes::class_messages;
use crate::tests::fixtures::emulation::unable;
use crate::tests::fixtures::statements::lined;
use crate::tests::fixtures::terms::term_body;
use crate::tests::recorded::{FlaggedCase, PreludeCase, SourceCase, Table, table};
use crate::tests::{d, diags, one};

// spec FTEF-30.3: two classes' members are compared on `?:`, by `typecmp_lax`
#[test]
fn ternary_arms_of_two_classes_compare_their_members() {
    let program = |d: &str| {
        format!(
            "class C {{ float a; }}; class D {{ {d} }}; C c; D d; float f; \
             void() h = {{ local entity e = f ? c : d; }};"
        )
    };
    assert_eq!(
        class_messages(&program("string b;")),
        one(
            Code::W0244,
            "Type mismatch on ternary operator: class C vs class D"
        )
    );
    assert_eq!(
        class_messages(&program("float b;")),
        one(Code::E0332, "Ternary operator with mismatching types")
    );
}

// spec FTEF-30.9: the arms' types are compared before the last arm is stored
#[test]
fn a_ternary_compares_before_its_last_store() {
    assert_eq!(
        diags("#pragma target fte\nfloat *p, *q; int i; float *r = i ? p : q;\n"),
        [
            unable("IFNOT"),
            unable("STORE_F"),
            unable("GOTO"),
            d(
                Code::W0244,
                "Type mismatch on ternary operator: float* vs float**"
            ),
            unable("STORE_P"),
            d(Code::E0214, "initializer for 'r' is not constant"),
        ]
    );
}

// spec FTEF-30.4: `-e`, `++e` and `--e` of each type
// spec FTEF-30.5: `*e` of each type
#[test]
fn terms_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&TERMS.rows());
}

// spec FTEF-30.1: a test of a value of each type
// spec FTEF-30.7: a vector constructor of each type
// spec FTEF-30.11: a cast between each pair of types
#[test]
fn unary_and_casts_1_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&UNARY_AND_CASTS.rows()[0..250]);
}

// spec FTEF-30.1: a test of a value of each type
// spec FTEF-30.7: a vector constructor of each type
// spec FTEF-30.11: a cast between each pair of types
#[test]
fn unary_and_casts_2_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&UNARY_AND_CASTS.rows()[250..500]);
}

// spec FTEF-30.1: a test of a value of each type
// spec FTEF-30.7: a vector constructor of each type
// spec FTEF-30.11: a cast between each pair of types
#[test]
fn unary_and_casts_3_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&UNARY_AND_CASTS.rows()[500..]);
}

// spec FTEF-30.5: under `qccx` a float or integer dereferenced is an entity; under `qcfuncs` a
// function is no pointer
#[test]
fn qccx_and_qcfuncs_1_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&QCCX_AND_QCFUNCS.rows()[0..250]);
}

// spec FTEF-30.5: under `qccx` a float or integer dereferenced is an entity; under `qcfuncs` a
// function is no pointer
#[test]
fn qccx_and_qcfuncs_2_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&QCCX_AND_QCFUNCS.rows()[250..]);
}

// spec FTEF-30.3: a conditional's arms are stored and compared as `QCC_PR_ParseTernary` does
// spec FTEF-30.1: `~` of a value of each type
#[test]
fn conditionals_1_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CONDITIONALS.rows()[0..250]);
}

// spec FTEF-30.3: a conditional's arms are stored and compared as `QCC_PR_ParseTernary` does
// spec FTEF-30.1: `~` of a value of each type
#[test]
fn conditionals_2_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CONDITIONALS.rows()[250..500]);
}

// spec FTEF-30.3: a conditional's arms are stored and compared as `QCC_PR_ParseTernary` does
// spec FTEF-30.1: `~` of a value of each type
#[test]
fn conditionals_3_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CONDITIONALS.rows()[500..750]);
}

// spec FTEF-30.3: a conditional's arms are stored and compared as `QCC_PR_ParseTernary` does
// spec FTEF-30.1: `~` of a value of each type
#[test]
fn conditionals_4_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CONDITIONALS.rows()[750..]);
}

/// Unary terms of every basic type on the standard and FTE targets: the pinned FTEQCC's diagnostics for each.
const TERMS: Table = table!("terms.jsonl");

/// Negation, steps, dereference, logical not, `sizeof`, `.length`, vectors, `@`, the
/// conditional and casts of every basic type, on the standard and FTE targets, with `qccx` and
/// `qcfuncs`: the pinned FTEQCC's diagnostics for each.
const UNARY_AND_CASTS: Table = table!("unary_and_casts.jsonl");

/// The same terms under `qccx` and `qcfuncs`: the pinned FTEQCC's diagnostics for each.
const QCCX_AND_QCFUNCS: Table = table!("qccx_and_qcfuncs.jsonl");

/// Conditionals between every pair of basic types, a condition of each and `~` of each, on the
/// standard and FTE targets: the pinned FTEQCC's diagnostics for each.
const CONDITIONALS: Table = table!("conditionals.jsonl");

/// The cases of [`a_constant_condition_picks_its_arm_at_global_scope`], each with the pinned
/// FTEQCC's messages and their lines.
const GLOBAL_TERNARIES_CASES: &[(&str, &[(u32, &str)])] = &[
    (
        "float y; float q = __NULL__ ?: y;\n",
        &[(1, "initializer for 'q' is not constant")],
    ),
    ("float y; string q = \"a\" ?: \"b\";\n", &[]),
    ("float y; string q = \"\" ?: \"b\";\n", &[]),
    ("float y; float ff = 2; float q = ff ?: y;\n", &[]),
    ("float x; float y; float q = sizeof(x) ?: y;\n", &[]),
    (
        "float y; float q = 1 ? y : 2;\n",
        &[(1, "initializer for 'q' is not constant")],
    ),
    ("float y; float q = 0 ? y : 2;\n", &[]),
    ("float y; float q = 1 ?: y;\n", &[]),
    (
        "float y; float q = 0 ?: y;\n",
        &[(1, "initializer for 'q' is not constant")],
    ),
    ("float y; float q = -0.0 ? 3 : y;\n", &[]),
    (
        "float y; float q = -0.0 ?: y;\n",
        &[(1, "initializer for 'q' is not constant")],
    ),
    (
        "float y; vector q = 0 ? y : 2;\n",
        &[(1, "Implicit cast from float to vector")],
    ),
    ("float y; float q = 1i ? 2 : \"x\";\n", &[]),
    (
        "float y; float q = 0 ? y + 1 : 2;\n",
        &[(1, "Unable to generate statements at global scope (ADD_F).")],
    ),
    (
        "float y; float q = y ? 1 : 2;\n",
        &[
            (1, "Unable to generate statements at global scope (IFNOT)."),
            (
                1,
                "Unable to generate statements at global scope (STORE_F).",
            ),
            (1, "Unable to generate statements at global scope (GOTO)."),
            (
                1,
                "Unable to generate statements at global scope (STORE_F).",
            ),
            (1, "initializer for 'q' is not constant"),
        ],
    ),
];

// spec FTEF-30.15: at global scope a constant condition picks its arm with no statement, `?:` by
// its truth and `? :` by its first word
#[test]
fn a_constant_condition_picks_its_arm_at_global_scope() {
    for (source, expected) in GLOBAL_TERNARIES_CASES {
        let expected: Vec<(u32, String)> = expected
            .iter()
            .map(|&(line, m)| (line, m.to_owned()))
            .collect();
        assert_eq!(lined(source), expected, "{source}");
    }
}

// spec FTEF-30.1: `!` and `~` take the types their opcodes do; `~` of an entity is the fatal
// error "Type mismatch: ~TYPE"
// spec QCD-4.34: E0328 for a type `!` or `~` does not take
#[test]
fn logical_and_bitwise_not() {
    for quiet in [
        "a = !a;", "a = !e;", "a = !s;", "a = !v;", "a = ~s;", "a = !i;",
    ] {
        assert_eq!(term_body(quiet), [], "{quiet}");
    }
    assert_eq!(
        term_body("a = ~e;"),
        [d(Code::E0328, "Type mismatch: ~entity")]
    );
}

// spec FTEF-30.1: a void value's test is the fatal error, and under `lax` a warning
// spec QCD-7.90: W0248 for a test of a void value under lax
#[test]
fn a_void_test() {
    let source = |lax: &str| format!("{lax}void() g = {{ local float a; a = !(void)a; }};\n");
    assert_eq!(diags(&source("")), [d(Code::E0328, "Type mismatch: !void")]);
    assert_eq!(
        diags(&source("#pragma flag enable lax\n")),
        [d(Code::W0248, "Type mismatch: !void")]
    );
}

// spec FTEF-30.4: `-` and `+` take numbers and vectors; any other type is "type mismatch for -"
// or "+", a fatal error
// spec QCD-4.2: E0302 "type mismatch for -" for a prefix operator
#[test]
fn negation_and_plus() {
    for quiet in ["v = -v;", "a = -(-3);", "a = +a;"] {
        assert_eq!(term_body(quiet), [], "{quiet}");
    }
    assert_eq!(
        term_body("a = -s;"),
        [d(Code::E0302, "type mismatch for -")]
    );
    assert_eq!(
        term_body("a = -e;"),
        [d(Code::E0302, "type mismatch for -")]
    );
    assert_eq!(
        term_body("a = +s;"),
        [d(Code::E0302, "type mismatch for +")]
    );
    // `0 - i` on the standard target needs `SubInt`, then the temporary is converted.
    assert_eq!(
        term_body("a = -i;")[..2],
        [
            d(
                Code::W0235,
                "SubInt function not defined: cannot emulate int-int"
            ),
            d(
                Code::E0320,
                "Opcode \"-|SUB_I\" not valid for target. Consider the use of: #pragma target fte"
            ),
        ]
    );
}

// spec FTEF-30.4: `++` and `--` of a read-only value or a type with no `+` are fatal errors;
// the value is the operand stored to
// spec QCD-4.35: E0329 for a prefix `++` or `--` refused
#[test]
fn prefix_steps() {
    assert_eq!(term_body("a = ++a;"), []);
    assert_eq!(
        term_body("a = --k;"),
        [d(Code::E0329, "-- operator on read-only value")]
    );
    assert_eq!(
        term_body("a = ++s;"),
        [d(Code::E0329, "++ operator on unsupported type")]
    );
    assert_eq!(
        term_body("a = --i;"),
        [
            d(
                Code::W0235,
                "AddInt function not defined: cannot emulate int+int"
            ),
            d(
                Code::E0320,
                "Opcode \"+|ADD_I\" not valid for target. Consider the use of: #pragma target fte"
            ),
            d(Code::E0125, "itof emulation: denormals are unsafe i"),
        ]
    );
}

// spec FTEF-30.5: `*` of anything but a pointer, a string or a function is a fatal error
// spec QCD-4.36: E0330 for a dereference refused
#[test]
fn dereference() {
    assert_eq!(
        term_body("e = *e;"),
        [d(Code::E0330, "Unable to dereference non-pointer type.")]
    );
    let source = "void() g = { local float *p; *p = 1; };\n";
    assert_eq!(diags(source), []);
}

// spec FTEF-30.6: a written cast refuses only what no cast takes, and an entity and a float
// convert either way
#[test]
fn written_casts() {
    assert_eq!(
        term_body("a = (float)s;"),
        [d(Code::E0213, "Cannot cast from string to float")]
    );
    assert_eq!(
        term_body("a = (float)v;"),
        [d(Code::E0213, "Cannot cast from vector to float")]
    );
    assert_eq!(
        term_body("e = (entity)a;"),
        [d(Code::E0125, "ftoi emulation: denormals are unsafe")]
    );
    assert_eq!(
        term_body("a = (float)i;"),
        [d(Code::E0125, "itof emulation: denormals are unsafe i")]
    );
}

// spec FTEF-30.7: a vector constructor casts each component to a float, and an integer one is
// stored with `OP_STORE_IF`
#[test]
fn vector_constructors() {
    assert_eq!(term_body("v = [1, 2, 3];"), []);
    assert_eq!(
        term_body("v = [a, s, 1];"),
        [d(Code::E0213, "Cannot cast from string to float")]
    );
    assert_eq!(
        term_body("v = [a, e, 1];"),
        [d(Code::E0213, "Cannot cast from entity to float")]
    );
    assert_eq!(
        term_body("v = [i, a, 1];"),
        [d(Code::E0125, "itof emulation: denormals are unsafe i")]
    );
}

// spec FTEF-30.3: arms of types `typecmp_lax` tells apart warn, and an integer arm is made a
// float on the standard target
// spec QCD-7.86: W0244 for a type mismatch on `?:`
#[test]
fn ternaries() {
    for quiet in [
        "a = s ? 1 : 2;",
        "a = v ? 1 : 2;",
        "a = a ?: 2;",
        "e = a ? world : e;",
    ] {
        assert_eq!(term_body(quiet), [], "{quiet}");
    }
    assert_eq!(
        term_body("a = a ? s : 2;"),
        [
            d(
                Code::W0244,
                "Type mismatch on ternary operator: string vs float"
            ),
            d(Code::E0213, "Cannot cast from string to float"),
        ]
    );
    assert_eq!(
        term_body("a = a ? i : 2;"),
        [d(Code::E0125, "itof emulation: denormals are unsafe i")]
    );
}

// spec FTEF-30.21: a condition that is a string warns under F322, off by default
// spec QCD-7.87: W0245 for a string condition
#[test]
fn a_string_condition() {
    assert_eq!(term_body("a = s ? 1 : 2;"), []);
    let warned = diags(
        "#pragma warning enable F322\nvoid() g = { local float a; local string s; \
         a = s ? 1 : 2; };\n",
    );
    assert_eq!(
        warned,
        [d(Code::W0245, "if (string) tests for null, not empty")]
    );
}

// spec FTEF-30.21: with `ifvector` off a vector condition warns that only its first element is
// tested
// spec QCD-7.88: W0246 for a vector condition without ifvector
#[test]
fn a_vector_condition() {
    let source = "#pragma flag disable ifvector\nvoid() g = { local float a; local vector v; \
                  a = v ? 1 : 2; };\n";
    assert_eq!(
        diags(source),
        [d(
            Code::W0246,
            "if (vector) tests only the first element with the current compiler flags"
        )]
    );
}

// spec FTEF-30.21: with `ifvector` off `QCC_Generate_OP_IF` tests a vector's first element with
// no warning: a `do ... while (v)` is quiet where `if (v)` warns
#[test]
fn a_vector_jumped_on_when_true_is_quiet() {
    let source = "#pragma flag disable ifvector\nvoid() g = { local float a; local vector v; \
                  do { a = 1; } while (v); };\n";
    assert_eq!(diags(source), []);
}

// spec FTEF-30.11: `sizeof` of a type or value is a constant; `_length` of a non-constant string
// or a float is a fatal error
// spec QCD-4.38: E0334 for `_length` refused
#[test]
fn sizes_and_lengths() {
    for quiet in [
        "a = sizeof(float);",
        "a = sizeof(v);",
        "a = _length(\"ab\");",
    ] {
        assert_eq!(term_body(quiet), [], "{quiet}");
    }
    assert_eq!(
        term_body("a = _length(s);"),
        [d(
            Code::E0334,
            "_length(string) requires an initialised constant"
        )]
    );
    assert_eq!(
        term_body("a = _length(a);"),
        [d(
            Code::E0334,
            "_length() unsupported argument type for intrinsic"
        )]
    );
}

// spec FTEF-30.11: under `undefwordsize` `sizeof` is an error
// spec QCD-4.32: E0326 for `sizeof` under undefwordsize
#[test]
fn sizeof_under_undefwordsize() {
    let source = "#pragma flag enable undefwordsize\nvoid() g = { local float a; \
                  a = sizeof(float); };\n";
    assert_eq!(
        diags(source),
        [d(
            Code::E0326,
            "sizeof was disabled, use array.length instead."
        )]
    );
}

// spec FTEF-30.3: two function types `typecmp_lax` tells apart only warn; two classes it takes
// as one, but `typecmp` does not, are the fatal error
// spec QCD-4.37: E0332 for arms of mismatching types
#[test]
fn ternary_type_agreement() {
    let functions = "void() f1 = {}; void(float) f2 = {};\n\
                     void() g = { local float a; local void() h; h = a ? f1 : f2; };\n";
    assert_eq!(
        diags(functions),
        [
            d(Code::W0222, "Parameter 1 of f2 is not named"),
            d(
                Code::W0244,
                "Type mismatch on ternary operator: void() vs void(float)"
            ),
        ]
    );
    let classes = "class A {}; class B {};\nvoid() g = { local float a; local A x; local B y; \
                   local entity e; e = a ? x : y; };\n";
    assert_eq!(
        diags(classes),
        [d(Code::E0332, "Ternary operator with mismatching types")]
    );
}

// spec FTEF-30.21: a condition of a type with no test, `void`, warns "conditional type mismatch"
// spec QCD-7.89: W0247 for a condition of no testable type
#[test]
fn a_void_condition() {
    assert_eq!(
        diags("void() g = { local float a; a = (void)a ? 1 : 2; };\n"),
        [d(Code::W0247, "conditional type mismatch: void")]
    );
}

// spec FTEF-30.3: arms of function types compare by their return types, parameters, counts and
// variadic marks, parameters of a class or entity by their names; two structs `typecmp`
// tells apart and `typecmp_lax` does not end FTEQCC, and two classes of the same members too
// spec QCD-7.86: W0244 for a type mismatch on `?:`
#[test]
fn ternaries_of_functions_structs_and_classes() {
    let defs = "class C : entity { float m; }; class D : entity { float m; }; struct S { float a; };\n\
                struct T { float a; }; float(float a) f1; float(string a) f2;\n\
                float(float a, float b) f3; float(float b) f4; float(...) f5; string(float a) f6;\n\
                void(entity e) g1; void(C e) g2; void(D e) g3; S s1; T t1; float c; entity e;\n\
                C cc; D dd;\n";
    let found = |statement: &str| -> Vec<(Code, String)> {
        diags(&format!("{defs}void() f = {{ {statement} }};\n"))
            .into_iter()
            .filter(|(_, m)| !m.ends_with("has no body"))
            .collect()
    };
    let mismatch = |a: &str, b: &str| {
        vec![d(
            Code::W0244,
            &format!("Type mismatch on ternary operator: {a} vs {b}"),
        )]
    };
    assert_eq!(
        found("local float(float) r = c ? f1 : f2;"),
        mismatch("float(float a)", "float(string a)")
    );
    assert_eq!(
        found("local float(float) r = c ? f1 : f3;"),
        mismatch("float(float a)", "float(float a, float b)")
    );
    assert!(found("local float(float) r = c ? f1 : f4;").is_empty());
    assert_eq!(
        found("local float(float) r = c ? f1 : f5;"),
        mismatch("float(float a)", "float(...)")
    );
    assert_eq!(
        found("local float(float) r = c ? f1 : f6;"),
        mismatch("float(float a)", "string(float a)")
    );
    assert_eq!(
        found("local void(entity) r = c ? g1 : g2;"),
        mismatch("void(entity e)", "void(class C e)")
    );
    assert_eq!(
        found("local void(C) r = c ? g2 : g3;"),
        mismatch("void(class C e)", "void(class D e)")
    );
    let fatal = vec![d(Code::E0332, "Ternary operator with mismatching types")];
    assert_eq!(found("local S r = c ? s1 : t1;"), fatal);
    assert_eq!(found("local C r = c ? cc : dd;"), fatal);
    assert_eq!(
        found("local entity r = c ? cc : e;"),
        mismatch("class C", "entity")
    );
}

// spec FTEF-30.11: an array's `sizeof` is its element's times its length and a defined array's
// `_length` its length, constants; a struct's member array's `_length` is none
// spec FTEF-30.7: a vector constructor of constants is a constant, an integer component made a
// float
#[test]
fn array_sizes_and_constant_vectors() {
    let defs = "#pragma target fte\nfloat farr[4]; vector varr[2]; float q; struct S { float m[3]; };\nS s;\n";
    let found = |statement: &str| -> Vec<String> {
        diags(&format!("{defs}void() f = {{ {statement} }};\n"))
            .into_iter()
            .map(|(_, m)| m)
            .collect()
    };
    let past = |i: u32| format!("(constant) array index out of bounds (0 <= {i} < 4)");
    assert_eq!(found("q = farr[sizeof(farr)];"), [past(16)]);
    assert_eq!(found("q = farr[sizeof(farr) / 4];"), [past(4)]);
    assert_eq!(found("q = farr[sizeof(varr)];"), [past(24)]);
    assert_eq!(found("q = farr[sizeof(s.m)];"), [past(12)]);
    assert_eq!(found("q = farr[_length(farr)];"), [past(4)]);
    assert_eq!(
        found("local float la[2]; q = farr[sizeof(la) + _length(la)];"),
        [past(10)]
    );
    assert!(found("q = farr[_length(s.m)];").is_empty());
    assert_eq!(found("q = farr[[5, 0, 0][0]];"), [past(5)]);
    assert_eq!(found("q = farr[[5i, 0i, 0i][0]];"), [past(5)]);
    assert_eq!(found("q = farr[[0, 6i, 0][1]];"), [past(6)]);
}

// spec FTEF-30.12: a truth value as an arm of `?:` is no `int`, and the `?:` is named `ternary`
#[test]
fn a_truth_arm_is_no_integer() {
    let found = |statement: &str| -> Vec<String> {
        diags(&format!(
            "_Bool bb; __bfloat bf; int ii; float q, x;\nvoid() g = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let mismatch = |a: &str, b: &str| format!("Type mismatch on ternary operator: {a} vs {b}");
    assert_eq!(
        found("x = q ? bb : x;"),
        [
            mismatch("__int32", "float"),
            "itof emulation: denormals are unsafe ternary".to_owned()
        ]
    );
    assert_eq!(
        found("ii = q ? ii : bb;"),
        [
            "itof emulation: denormals are unsafe ii".to_owned(),
            mismatch("float", "__int32"),
            "ftoi emulation: denormals are unsafe".to_owned()
        ]
    );
    assert!(found("x = q ? bf : x;").is_empty());
}

/// The cases of [`ternaries_are_typed_as_fteqcc_types_them`], each with the pinned FTEQCC's messages.
const TERNARIES_ARE_TYPED_AS_FTEQCC_TYPES_THEM_CASES: Table = table!("ternaries.jsonl");

// spec FTEF-30.3: each arm pair, a truth value among them (FTEF-30.12), as the pinned FTEQCC
// reports it, and a lax `void` tested (FTEF-23.11)
#[test]
fn ternaries_are_typed_as_fteqcc_types_them() {
    const DEFS: &str = "float q, x, y; vector v, v2; entity e1; string s; int ii; __uint u; __int64 l; __uint64 ul; __bfloat bf; _Bool bb; void() vf = {}; float() ff = { return 1; };";
    for case in TERNARIES_ARE_TYPED_AS_FTEQCC_TYPES_THEM_CASES.rows::<FlaggedCase>() {
        case.check(DEFS);
    }
}

/// The cases of [`ternaries_at_global_scope_are_statements`], each with the pinned FTEQCC's messages.
const TERNARIES_AT_GLOBAL_SCOPE_ARE_STATEMENTS_CASES: Table = table!("global_ternaries.jsonl");

// spec FTEF-30.13: a `?:` at global scope is its jumps and stores, each "Unable to generate
// statements", a vector condition tested by `OP_IF_I` of its `!` (FTEF-30.3)
#[test]
fn ternaries_at_global_scope_are_statements() {
    for case in TERNARIES_AT_GLOBAL_SCOPE_ARE_STATEMENTS_CASES.rows::<SourceCase>() {
        case.check(str::to_owned);
    }
}

/// The cases of [`a_calls_value_is_an_alias_in_an_arm`], each with the pinned FTEQCC's messages.
const A_CALLS_VALUE_IS_AN_ALIAS_IN_AN_ARM_CASES: Table = table!("call_aliases_in_arms.jsonl");

// spec FTEF-30.13: a call's value in a `?:` arm is copied before the first arm's store
#[test]
fn a_calls_value_is_an_alias_in_an_arm() {
    for case in A_CALLS_VALUE_IS_AN_ALIAS_IN_AN_ARM_CASES.rows::<SourceCase>() {
        case.check(str::to_owned);
    }
}

/// The cases of [`types_are_compared_as_fteqcc_compares_them`], each with the pinned FTEQCC's messages.
const TYPES_ARE_COMPARED_AS_FTEQCC_COMPARES_THEM_CASES: Table = table!("type_comparisons.jsonl");

// spec FTEF-30.14: types compared by `typecmp` and `typecmp_lax` as the pinned FTEQCC compares them,
// a function by the parameters both have, any more optional
// spec FTEF-19.74: `T x;` of a name no type has is the expression `T`
#[test]
fn types_are_compared_as_fteqcc_compares_them() {
    for case in TYPES_ARE_COMPARED_AS_FTEQCC_COMPARES_THEM_CASES.rows::<SourceCase>() {
        case.check(str::to_owned);
    }
}
