// SPDX-License-Identifier: GPL-3.0-or-later

//! The terms FTEQCC reads before an operator: the prefix operators, truth tests, `?:`, casts,
//! the vector constructor, `sizeof` and `_length` (`docs/spec/dialect-fteqcc.md` FTEF-30). Each
//! case's diagnostics are the pinned FTEQCC's on the standard target (2026-10-27); a warning its
//! settings make an error is `E0125` (F313).

use std::fmt::Write as _;
use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::FileId;

const FILE: FileId = FileId::new(0);

fn diags(source: &str) -> Vec<(Code, String)> {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(FILE, PathBuf::from("t.qc"), source.as_bytes().to_vec());
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FILE],
        command_line: CommandLine::new::<&str>(&[]),
        ..ModuleInput::default()
    });
    analysis
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
}

fn body(statement: &str) -> Vec<(Code, String)> {
    diags(&format!(
        "const float k = 3; entity world;\nvoid() g = {{ local float a; local vector v; \
         local string s; local entity e; local int i; {statement} }};\n"
    ))
}

fn d(code: Code, message: &str) -> (Code, String) {
    (code, message.to_owned())
}

// spec FTEF-30.1: `!` and `~` take the types their opcodes do; `~` of an entity is the fatal
// error "Type mismatch: ~TYPE"
// spec QCD-4.34: E0328 for a type `!` or `~` does not take
#[test]
fn logical_and_bitwise_not() {
    for quiet in [
        "a = !a;", "a = !e;", "a = !s;", "a = !v;", "a = ~s;", "a = !i;",
    ] {
        assert_eq!(body(quiet), [], "{quiet}");
    }
    assert_eq!(body("a = ~e;"), [d(Code::E0328, "Type mismatch: ~entity")]);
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
        assert_eq!(body(quiet), [], "{quiet}");
    }
    assert_eq!(body("a = -s;"), [d(Code::E0302, "type mismatch for -")]);
    assert_eq!(body("a = -e;"), [d(Code::E0302, "type mismatch for -")]);
    assert_eq!(body("a = +s;"), [d(Code::E0302, "type mismatch for +")]);
    // `0 - i` on the standard target needs `SubInt`, then the temporary is converted.
    assert_eq!(
        body("a = -i;")[..2],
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

// spec FTEF-27.2: `~` of an integer with no `SubInt` refuses `OP_SUB_I`, the opcode it became
#[test]
fn bitwise_not_of_an_integer() {
    assert_eq!(
        body("a = ~i;")[..2],
        [
            d(
                Code::W0235,
                "SubInt function not defined: cannot emulate ~int"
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
    assert_eq!(body("a = ++a;"), []);
    assert_eq!(
        body("a = --k;"),
        [d(Code::E0329, "-- operator on read-only value")]
    );
    assert_eq!(
        body("a = ++s;"),
        [d(Code::E0329, "++ operator on unsupported type")]
    );
    assert_eq!(
        body("a = --i;"),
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
        body("e = *e;"),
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
        body("a = (float)s;"),
        [d(Code::E0213, "Cannot cast from string to float")]
    );
    assert_eq!(
        body("a = (float)v;"),
        [d(Code::E0213, "Cannot cast from vector to float")]
    );
    assert_eq!(
        body("e = (entity)a;"),
        [d(Code::E0125, "ftoi emulation: denormals are unsafe")]
    );
    assert_eq!(
        body("a = (float)i;"),
        [d(Code::E0125, "itof emulation: denormals are unsafe i")]
    );
}

// spec FTEF-30.7: a vector constructor casts each component to a float, and an integer one is
// stored with `OP_STORE_IF`
#[test]
fn vector_constructors() {
    assert_eq!(body("v = [1, 2, 3];"), []);
    assert_eq!(
        body("v = [a, s, 1];"),
        [d(Code::E0213, "Cannot cast from string to float")]
    );
    assert_eq!(
        body("v = [a, e, 1];"),
        [d(Code::E0213, "Cannot cast from entity to float")]
    );
    assert_eq!(
        body("v = [i, a, 1];"),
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
        assert_eq!(body(quiet), [], "{quiet}");
    }
    assert_eq!(
        body("a = a ? s : 2;"),
        [
            d(
                Code::W0244,
                "Type mismatch on ternary operator: string vs float"
            ),
            d(Code::E0213, "Cannot cast from string to float"),
        ]
    );
    assert_eq!(
        body("a = a ? i : 2;"),
        [d(Code::E0125, "itof emulation: denormals are unsafe i")]
    );
}

// spec FTEF-30.21: a condition that is a string warns under F322, off by default
// spec QCD-7.87: W0245 for a string condition
#[test]
fn a_string_condition() {
    assert_eq!(body("a = s ? 1 : 2;"), []);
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
        assert_eq!(body(quiet), [], "{quiet}");
    }
    assert_eq!(
        body("a = _length(s);"),
        [d(
            Code::E0334,
            "_length(string) requires an initialised constant"
        )]
    );
    assert_eq!(
        body("a = _length(a);"),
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

// spec FTEF-6.13: a struct's members are laid out bit by bit, each aligned to its type, a
// bitfield only where it would cross its alignment, a union's all at 0, the tail padded to the
// largest alignment; `sizeof` is the bits over 8 when they are no whole words, else 4 a word
#[test]
fn struct_layouts() {
    for (st, size) in [
        ("struct s {float a; vector b;}", 16),
        ("struct s {__int8 a; __int8 b; float c;}", 8),
        ("struct s {__int8 a; __int16 b;}", 4),
        ("struct s {int a:3; int b:5;}", 4),
        ("struct s {int a:30; int b:5;}", 8),
        ("union s {float a; vector b;}", 12),
        ("struct s {float a[4]; __int8 c[3];}", 20),
        ("struct s {int a:40;}", 8),
        ("struct s {__int16 a; int b:20;}", 8),
        ("struct s {__int8 a; int b:20;}", 4),
        ("struct s {__int8 a[3];}", 3),
    ] {
        let source =
            format!("{st}; float arr[1]; void() g = {{ local float n; n = arr[sizeof(s)]; }};\n");
        let message = format!("(constant) array index out of bounds (0 <= {size} < 1)");
        assert_eq!(diags(&source), [d(Code::W0249, &message)], "{st}");
    }
}

// spec FTEF-6.12: a struct is cast to and from nothing but itself, in a body as in an
// initialiser: an operand, a value stored and a written cast
// spec FTEF-30.21: a struct's test is "conditional type mismatch"
#[test]
fn struct_values_in_bodies() {
    let source = |statement: &str| {
        format!("float a; struct st {{float x, y;}}; st t;\nvoid() g = {{ {statement} }};\n")
    };
    let cannot = d(Code::E0213, "Cannot cast from struct st to float");
    assert_eq!(
        diags(&source("a = t + a;")),
        [
            d(Code::E0302, "type mismatch for + (struct st and float)"),
            cannot.clone()
        ]
    );
    assert_eq!(diags(&source("a = t;")), std::slice::from_ref(&cannot));
    assert_eq!(
        diags(&source("a = (float)t;")),
        std::slice::from_ref(&cannot)
    );
    assert_eq!(
        diags(&source("t = 0;")),
        [d(Code::E0213, "Cannot cast from float to struct st")]
    );
    assert_eq!(diags(&source("local st u = t; u = t;")), []);
    for test in ["a = (t ? 1 : 2);", "if (t) a = 1;", "while (t) a = 1;"] {
        assert_eq!(
            diags(&source(test)),
            [d(Code::W0247, "conditional type mismatch: struct")],
            "{test}"
        );
    }
}

// spec FTEF-31.13: under qccx `&` of a float is a float read through it as an address
#[test]
fn a_qccx_address_of_a_float_is_read_through() {
    let found: Vec<String> =
        diags("#pragma flag enable qccx\nfloat f; string x_s; void() g = { x_s = &f; };\n")
            .into_iter()
            .map(|(_, message)| message)
            .collect();
    assert_eq!(
        found,
        [
            "memgetval function not defined: cannot emulate OP_LOADP_*",
            "Opcode \"=|LOADP_F\" not valid for target. Consider the use of: #pragma target fte",
            "Implicit cast from float to string",
        ]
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

// spec FTEF-18.37: a statement that indexes or selects from a value that takes neither is that
// value alone, which does nothing unless it calls or stores
#[test]
fn a_statement_that_stops_at_its_first_value() {
    let found = |statement: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\nfloat x; float() g = {{ return 1; }}; struct S {{ float a; }}; \
             S s2;\nvoid() f = {{ {statement} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let nothing = "Statement does not do anything";
    for (statement, found_at) in [
        ("x[1] = 2;", "["),
        ("x.y = 2;", "."),
        ("s2.a[1] = 2;", "["),
        ("3[1] = 2;", "["),
        ("x[1];", "["),
        ("x[1] + 1;", "["),
        ("x[1]++;", "["),
    ] {
        assert_eq!(
            found(statement),
            [nothing.to_owned(), format!("expected ;, found {found_at}")],
            "{statement}"
        );
    }
    for statement in ["g()[1] = 2;", "x = x[1];"] {
        assert_eq!(found(statement), ["expected ;, found ["], "{statement}");
    }
}

// spec FTEF-18.38: a definition's value ends before a `[` its value does not take, the
// definition is checked with it, then wants its `;` there
#[test]
fn a_definition_that_stops_at_a_stray_index() {
    let found = |source: &str| -> Vec<String> {
        diags(&format!(
            "float x; .float ff; entity e; const float c = 3;\n{source}\nvoid() main = {{}};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let semicolon = "Missing semicolon at end of definition";
    let not_a_type = "\"[\" is not a type";
    assert_eq!(
        found("float q = x[1];"),
        ["initializer for 'q' is not constant", semicolon, not_a_type]
    );
    assert_eq!(found(".float q = ff[1];"), [semicolon, not_a_type]);
    assert_eq!(found("float q = c[1];"), [semicolon, not_a_type]);
    assert_eq!(
        found("float q = e[1];"),
        ["Cannot cast from entity to float"]
    );
    assert_eq!(
        found("void() f = { local float q = x[1]; };"),
        [semicolon, "Statement does not do anything"]
    );
    assert_eq!(
        found("void() f = { local float q = e[1]; };"),
        ["Cannot cast from entity to float"]
    );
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

// spec FTEF-16.15: `(x)` of a name that is no type is the value in parentheses, and what was read
// as the cast's operand follows it
#[test]
fn a_name_in_parentheses_is_its_value() {
    let found = |source: &str| -> Vec<String> {
        diags(&format!(
            "entity self; float x, y; float(float a) f2 = {{ return a; }};\n{source}\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let body = |statement: &str| found(&format!("void() g = {{ {statement} }};"));
    for quiet in [
        "y = (x) - 1;",
        "y = (x) -1;",
        "y = (y) * 2;",
        "y = (f2)(1);",
        "y = (float) 1;",
    ] {
        assert!(body(quiet).is_empty(), "{quiet}");
    }
    assert_eq!(body("y = (x)(1);"), ["not a function"]);
    assert_eq!(
        body("(x)[1] = 2;"),
        ["Statement does not do anything", "expected ;, found ["]
    );
    assert_eq!(body("y = (x) [1];"), ["expected ;, found ["]);
    assert_eq!(
        body("y = (x) 1;"),
        ["Expected punctuation", "expected ;, found 1"]
    );
    assert_eq!(
        body("y = x 1;"),
        ["Expected punctuation", "expected ;, found 1"]
    );
    // FTEQCC stops at the fatal error; this parser goes on to the statement after it.
    assert_eq!(
        body("if (x y) y = 1;").get(..2),
        Some(
            &[
                "Expected punctuation".to_owned(),
                "expected ), found y".to_owned()
            ][..]
        )
    );
    assert_eq!(
        body("y = (x 1);"),
        ["Expected punctuation", "expected ), found 1"]
    );
    assert_eq!(
        body("local float q = (x) y;"),
        [
            "Expected punctuation",
            "Missing semicolon at end of definition",
            "Statement does not do anything"
        ]
    );
    // FTEQCC reports the four in the order it parses; here the parser's three come first and
    // the resolver's "is not constant" after them.
    assert_eq!(
        found("float q = (x) 1;"),
        [
            "Expected punctuation",
            "Missing semicolon at end of definition",
            "\"1\" is not a type",
            "initializer for 'q' is not constant"
        ]
    );
    assert_eq!(
        body("y = (nope) 1;"),
        [
            "Expected punctuation",
            "expected ;, found 1",
            "Unknown value \"nope\"."
        ]
    );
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

/// The cases of [`ternaries_are_typed_as_fteqcc_types_them`], each with the pinned FTEQCC's messages.
const TERNARIES_ARE_TYPED_AS_FTEQCC_TYPES_THEM_CASES: &[(&str, &str, &[&str])] = &[
    (
        "target standard",
        "v = q ? v : 0;",
        &["Type mismatch on ternary operator: vector vs float"],
    ),
    ("target standard", "e1 = q ? e1 : 0;", &[]),
    ("target standard", "e1 = q ? 0 : e1;", &[]),
    ("target standard", "x = q ? 0 : x;", &[]),
    (
        "target standard",
        "v = q ? 0 : v;",
        &[
            "Type mismatch on ternary operator: float vs vector",
            "Implicit cast from float to vector",
        ],
    ),
    ("target standard", "x = q ? (x == y) : x;", &[]),
    ("target standard", "x = q ? x : (x == y);", &[]),
    ("target standard", "bf = q ? bf : x;", &[]),
    ("target standard", "x = q ? x + 1 : y;", &[]),
    ("target standard", "x = q ? x : y + 1;", &[]),
    ("target standard", "v = v ?: v2;", &[]),
    ("target standard", "x = x ?: y;", &[]),
    ("target standard", "e1 = e1 ?: e1;", &[]),
    (
        "target standard",
        "ii = q ? ii : x;",
        &[
            "itof emulation: denormals are unsafe ii",
            "ftoi emulation: denormals are unsafe",
        ],
    ),
    (
        "target standard",
        "x = q ? x : ii;",
        &["itof emulation: denormals are unsafe ii"],
    ),
    (
        "target standard",
        "u = q ? u : ii;",
        &[
            "itof emulation: denormals are unsafe ii",
            "Type mismatch on ternary operator: __uint vs float",
        ],
    ),
    (
        "target standard",
        "ii = q ? ii : u;",
        &[
            "itof emulation: denormals are unsafe ii",
            "itof emulation: denormals are unsafe u",
            "utof emulation: will break if u is big",
            "ftoi emulation: denormals are unsafe",
        ],
    ),
    ("target standard", "l = q ? l : ul;", &[]),
    ("target standard", "ul = q ? l : ul;", &[]),
    (
        "target standard",
        "x = q ? s : x;",
        &[
            "Type mismatch on ternary operator: string vs float",
            "Cannot cast from string to float",
        ],
    ),
    (
        "target standard",
        "x = q ? e1 : x;",
        &[
            "Type mismatch on ternary operator: entity vs float",
            "Cannot cast from entity to float",
        ],
    ),
    ("target standard", "s = q ? s : 0;", &[]),
    (
        "target standard",
        "x = q ? vf : ff;",
        &[
            "Type mismatch on ternary operator: void() vs float()",
            "Cannot cast from void() to float",
        ],
    ),
    (
        "target standard",
        "bb = q ? bb : ii;",
        &[
            "itof emulation: denormals are unsafe ii",
            "Type mismatch on ternary operator: __int32 vs float",
            "ftoi emulation: denormals are unsafe",
            "ftoi emulation: denormals are unsafe",
        ],
    ),
    (
        "target standard",
        "ii = q ? bb : ii;",
        &[
            "itof emulation: denormals are unsafe ii",
            "Type mismatch on ternary operator: __int32 vs float",
        ],
    ),
    (
        "target standard",
        "v = q ? v : x;",
        &["Type mismatch on ternary operator: vector vs float"],
    ),
    (
        "target standard",
        "l = q ? l : 0;",
        &["Type mismatch on ternary operator: __int64 vs float"],
    ),
    (
        "target standard",
        "x = q ? l : 0;",
        &[
            "Type mismatch on ternary operator: __int64 vs float",
            "Opcode \"=|CONV_I64F\" not valid for target. Consider the use of: #pragma target fte",
        ],
    ),
    (
        "target standard",
        "v = q ? 0 : x;",
        &["Implicit cast from float to vector"],
    ),
    (
        "target standard;;flag enable lax",
        "if (!vf()) x = 1;",
        &["Type mismatch: !void"],
    ),
    (
        "target standard;;flag enable lax",
        "bb = (_Bool)vf();",
        &[
            "cast to boolean",
            "ftoi emulation: denormals are unsafe",
            "ftoi emulation: denormals are unsafe",
            "ftoi emulation: denormals are unsafe",
        ],
    ),
    (
        "target standard;;flag enable lax",
        "x = !vf();",
        &["Type mismatch: !void"],
    ),
    (
        "target fte",
        "v = q ? v : 0;",
        &["Type mismatch on ternary operator: vector vs float"],
    ),
    ("target fte", "e1 = q ? e1 : 0;", &[]),
    ("target fte", "e1 = q ? 0 : e1;", &[]),
    ("target fte", "x = q ? 0 : x;", &[]),
    (
        "target fte",
        "v = q ? 0 : v;",
        &[
            "Type mismatch on ternary operator: float vs vector",
            "Implicit cast from float to vector",
        ],
    ),
    ("target fte", "x = q ? (x == y) : x;", &[]),
    ("target fte", "x = q ? x : (x == y);", &[]),
    ("target fte", "bf = q ? bf : x;", &[]),
    ("target fte", "x = q ? x + 1 : y;", &[]),
    ("target fte", "x = q ? x : y + 1;", &[]),
    ("target fte", "v = v ?: v2;", &[]),
    ("target fte", "x = x ?: y;", &[]),
    ("target fte", "e1 = e1 ?: e1;", &[]),
    ("target fte", "ii = q ? ii : x;", &[]),
    ("target fte", "x = q ? x : ii;", &[]),
    ("target fte", "u = q ? u : ii;", &[]),
    ("target fte", "ii = q ? ii : u;", &[]),
    ("target fte", "l = q ? l : ul;", &[]),
    ("target fte", "ul = q ? l : ul;", &[]),
    (
        "target fte",
        "x = q ? s : x;",
        &[
            "Type mismatch on ternary operator: string vs float",
            "Cannot cast from string to float",
        ],
    ),
    (
        "target fte",
        "x = q ? e1 : x;",
        &[
            "Type mismatch on ternary operator: entity vs float",
            "Cannot cast from entity to float",
        ],
    ),
    ("target fte", "s = q ? s : 0;", &[]),
    (
        "target fte",
        "x = q ? vf : ff;",
        &[
            "Type mismatch on ternary operator: void() vs float()",
            "Cannot cast from void() to float",
        ],
    ),
    ("target fte", "bb = q ? bb : ii;", &[]),
    ("target fte", "ii = q ? bb : ii;", &[]),
    (
        "target fte",
        "v = q ? v : x;",
        &["Type mismatch on ternary operator: vector vs float"],
    ),
    (
        "target fte",
        "l = q ? l : 0;",
        &["Type mismatch on ternary operator: __int64 vs float"],
    ),
    (
        "target fte",
        "x = q ? l : 0;",
        &["Type mismatch on ternary operator: __int64 vs float"],
    ),
    (
        "target fte",
        "v = q ? 0 : x;",
        &["Implicit cast from float to vector"],
    ),
    (
        "target fte;;flag enable lax",
        "if (!vf()) x = 1;",
        &["Type mismatch: !void"],
    ),
    (
        "target fte;;flag enable lax",
        "bb = (_Bool)vf();",
        &["cast to boolean"],
    ),
    (
        "target fte;;flag enable lax",
        "x = !vf();",
        &["Type mismatch: !void"],
    ),
];

// spec FTEF-30.3: each arm pair, a truth value among them (FTEF-30.12), as the pinned FTEQCC
// reports it, and a lax `void` tested (FTEF-23.11)
#[test]
fn ternaries_are_typed_as_fteqcc_types_them() {
    const DEFS: &str = "float q, x, y; vector v, v2; entity e1; string s; int ii; __uint u; __int64 l; __uint64 ul; __bfloat bf; _Bool bb; void() vf = {}; float() ff = { return 1; };";
    let cases = TERNARIES_ARE_TYPED_AS_FTEQCC_TYPES_THEM_CASES;
    for (pragmas, statement, expected) in cases {
        let head: String =
            pragmas
                .split(";;")
                .filter(|p| !p.is_empty())
                .fold(String::new(), |mut joined, p| {
                    _ = writeln!(joined, "#pragma {p}");
                    joined
                });
        let source = format!("{head}{DEFS}\nvoid() g = {{ {statement} }};\n");
        let found: Vec<String> = diags(&source).into_iter().map(|(_, m)| m).collect();
        assert_eq!(found, *expected, "{source}");
    }
}

/// The cases of [`ternaries_at_global_scope_are_statements`], each with the pinned FTEQCC's messages.
const TERNARIES_AT_GLOBAL_SCOPE_ARE_STATEMENTS_CASES: &[(&str, &[&str])] = &[
    (
        "vector v, v2; vector q = v ?: v2;\n",
        &[
            "Unable to generate statements at global scope (NOT_V).",
            "Unable to generate statements at global scope (IF).",
            "Unable to generate statements at global scope (STORE_V).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_V).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float x, y; float q = x ?: y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float x, y, c; float q = c ? x : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "vector v, v2; float c; vector q = c ? v : v2;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_V).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_V).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float x, y, c; float q = c ? x + 1 : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (ADD_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float x, y, c; float q = c ? x : y + 1;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (ADD_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "vector v, v2; float c; vector q = c ? v * 2 : v2;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (MUL_VF).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_V).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "__uint64 ul; _Bool b = (_Bool)ul;\n",
        &[
            "Unable to generate statements at global scope (NE_FNC).",
            "Unable to generate statements at global scope (NE_FNC).",
            "Unable to generate statements at global scope (OR_F).",
            "Opcode \"=|CONV_I64I\" not valid for target. Consider the use of: #pragma target fte",
            "Unable to generate statements at global scope (CONV_I64I).",
            "Unable to generate statements at global scope (NE_FNC).",
            "ftoi emulation: denormals are unsafe",
            "Unable to generate statements at global scope (MUL_F).",
            "initializer for 'b' is not constant",
        ],
    ),
    (
        "entity e1, e2; float c; entity q = c ? e1 : e2;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_ENT).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "#pragma flag enable lax\nvoid() vf = {}; _Bool b = (_Bool)vf();\n",
        &[
            "Unable to generate statements at global scope (CALL0).",
            "cast to boolean",
            "Unable to generate statements at global scope (NE_F).",
            "ftoi emulation: denormals are unsafe",
            "Unable to generate statements at global scope (MUL_F).",
            "Unable to generate statements at global scope (NE_FNC).",
            "ftoi emulation: denormals are unsafe",
            "Unable to generate statements at global scope (MUL_F).",
            "initializer for 'b' is not constant",
        ],
    ),
];

// spec FTEF-30.13: a `?:` at global scope is its jumps and stores, each "Unable to generate
// statements", a vector condition tested by `OP_IF_I` of its `!` (FTEF-30.3)
#[test]
fn ternaries_at_global_scope_are_statements() {
    let cases = TERNARIES_AT_GLOBAL_SCOPE_ARE_STATEMENTS_CASES;
    for (source, expected) in cases {
        let found: Vec<String> = diags(source).into_iter().map(|(_, m)| m).collect();
        assert_eq!(found, *expected, "{source}");
    }
}

/// The cases of [`a_calls_value_is_an_alias_in_an_arm`], each with the pinned FTEQCC's messages.
const A_CALLS_VALUE_IS_AN_ALIAS_IN_AN_ARM_CASES: &[(&str, &[&str])] = &[
    (
        "float() ff = { return 1; }; float c, y; float q = c ? ff() : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (CALL0).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float() ff = { return 1; }; float c, y; float q = c ? y : ff();\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (CALL0).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float() ff = { return 1; }; float q = ff() ?: 2;\n",
        &[
            "Unable to generate statements at global scope (CALL0).",
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "vector() fv = { return [1,2,3]; }; float c; vector v; vector q = c ? fv() : v;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (CALL0).",
            "Unable to generate statements at global scope (STORE_V).",
            "Unable to generate statements at global scope (STORE_V).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_V).",
            "initializer for 'q' is not constant",
        ],
    ),
];

// spec FTEF-30.13: a call's value in a `?:` arm is copied before the first arm's store
#[test]
fn a_calls_value_is_an_alias_in_an_arm() {
    let cases = A_CALLS_VALUE_IS_AN_ALIAS_IN_AN_ARM_CASES;
    for (source, expected) in cases {
        let found: Vec<String> = diags(source).into_iter().map(|(_, m)| m).collect();
        assert_eq!(found, *expected, "{source}");
    }
}

/// The cases of [`global_arms_and_stores_are_statements`], each with the pinned FTEQCC's messages.
const GLOBAL_ARMS_AND_STORES_ARE_STATEMENTS_CASES: &[(&str, &[&str])] = &[
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? (float)e : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "itof emulation: denormals are unsafe e",
            "Unable to generate statements at global scope (DIV_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : (float)e;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "itof emulation: denormals are unsafe e",
            "Unable to generate statements at global scope (DIV_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = (float)e ?: y;\n",
        &[
            "itof emulation: denormals are unsafe e",
            "Unable to generate statements at global scope (DIV_F).",
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? __NULL__ : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : __NULL__;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? (c ? x : y) : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : (c ? x : y);\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = (c ? x : y) ?: y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? v_x : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : v_x;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = v_x ?: y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? e.fl : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (LOADF_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : e.fl;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (LOADF_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = e.fl ?: y;\n",
        &[
            "Unable to generate statements at global scope (LOADF_F).",
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? *p : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "memgetval function not defined: cannot emulate OP_LOADP_*",
            "Opcode \"=|LOADP_F\" not valid for target. Consider the use of: #pragma target fte",
            "Unable to generate statements at global scope (LOADP_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : *p;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "memgetval function not defined: cannot emulate OP_LOADP_*",
            "Opcode \"=|LOADP_F\" not valid for target. Consider the use of: #pragma target fte",
            "Unable to generate statements at global scope (LOADP_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = *p ?: y;\n",
        &[
            "memgetval function not defined: cannot emulate OP_LOADP_*",
            "Opcode \"=|LOADP_F\" not valid for target. Consider the use of: #pragma target fte",
            "Unable to generate statements at global scope (LOADP_F).",
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? -x : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (SUB_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : -x;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (SUB_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = -x ?: y;\n",
        &[
            "Unable to generate statements at global scope (SUB_F).",
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? !x : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (NOT_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : !x;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (NOT_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = !x ?: y;\n",
        &[
            "Unable to generate statements at global scope (NOT_F).",
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? x++ : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (ADD_F).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : x++;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (ADD_F).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = x++ ?: y;\n",
        &[
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (ADD_F).",
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? (x = y) : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : (x = y);\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = (x = y) ?: y;\n",
        &[
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? sizeof(x) : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Type mismatch on ternary operator: __uint32 vs float",
            "Unable to generate statements at global scope (STORE_F).",
            "itof emulation: denormals are unsafe ternary",
            "Unable to generate statements at global scope (DIV_F).",
            "utof emulation: will break if ternary is big",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : sizeof(x);\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? ff : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Type mismatch on ternary operator: float() vs float",
            "Unable to generate statements at global scope (STORE_F).",
            "Cannot cast from float() to float",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : ff;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Type mismatch on ternary operator: float vs float()",
            "Unable to generate statements at global scope (STORE_FNC).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? ii : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "itof emulation: denormals are unsafe ii",
            "Unable to generate statements at global scope (DIV_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : ii;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "itof emulation: denormals are unsafe ii",
            "Unable to generate statements at global scope (DIV_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = ii ?: y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? (int)x : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "ftoi emulation: denormals are unsafe",
            "Unable to generate statements at global scope (MUL_F).",
            "itof emulation: denormals are unsafe temp_0",
            "Unable to generate statements at global scope (DIV_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : (int)x;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "ftoi emulation: denormals are unsafe",
            "Unable to generate statements at global scope (MUL_F).",
            "itof emulation: denormals are unsafe temp_0",
            "Unable to generate statements at global scope (DIV_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = (int)x ?: y;\n",
        &[
            "ftoi emulation: denormals are unsafe",
            "Unable to generate statements at global scope (MUL_F).",
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? x * 2 : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (MUL_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : x * 2;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (MUL_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = x * 2 ?: y;\n",
        &[
            "Unable to generate statements at global scope (MUL_F).",
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? \"a\" : y;\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Type mismatch on ternary operator: string vs float",
            "Unable to generate statements at global scope (STORE_F).",
            "Cannot cast from string to float",
        ],
    ),
    (
        "float c, d, x, y; entity e; vector v; string s; .float fl; float *p; int ii; float() ff = { return 1; }; float q = c ? y : \"a\";\n",
        &[
            "Unable to generate statements at global scope (IFNOT).",
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (GOTO).",
            "Type mismatch on ternary operator: float vs string",
            "Unable to generate statements at global scope (STORE_S).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float x; float q = x++;\n",
        &[
            "Unable to generate statements at global scope (STORE_F).",
            "Unable to generate statements at global scope (ADD_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float x, y; float q = (x = y);\n",
        &[
            "Unable to generate statements at global scope (STORE_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float x, y; float q = (x = y + 1);\n",
        &[
            "Unable to generate statements at global scope (ADD_F).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "vector v, w; vector q = (v = w);\n",
        &[
            "Unable to generate statements at global scope (STORE_V).",
            "initializer for 'q' is not constant",
        ],
    ),
    (
        "float x, y; float q = (x += y);\n",
        &[
            "Unable to generate statements at global scope (ADD_F).",
            "initializer for 'q' is not constant",
        ],
    ),
];

// spec FTEF-29.13: a store and a postfix copy are statements, an arm's store folded only into the
// statement whose temporary it stores (FTEF-30.3, FTEF-30.13)
#[test]
fn global_arms_and_stores_are_statements() {
    let cases = GLOBAL_ARMS_AND_STORES_ARE_STATEMENTS_CASES;
    for (source, expected) in cases {
        let found: Vec<String> = diags(source).into_iter().map(|(_, m)| m).collect();
        assert_eq!(found, *expected, "{source}");
    }
}

/// The cases of [`types_are_compared_as_fteqcc_compares_them`], each with the pinned FTEQCC's messages.
const TYPES_ARE_COMPARED_AS_FTEQCC_COMPARES_THEM_CASES: &[(&str, &[&str])] = &[
    ("typedef float float;\n", &[]),
    ("typedef vector vector;\n", &[]),
    ("typedef string string;\n", &[]),
    ("typedef entity entity;\n", &[]),
    (
        "typedef float vector;\n",
        &["Cannot redeclare typedef vector from vector to float"],
    ),
    (
        "typedef vector float;\n",
        &["Cannot redeclare typedef float from float to vector"],
    ),
    (
        "typedef entity string;\n",
        &["Cannot redeclare typedef string from string to entity"],
    ),
    (
        "typedef string entity;\n",
        &["Cannot redeclare typedef entity from entity to string"],
    ),
    ("typedef int int;\n", &[]),
    ("typedef float int;\n", &[]),
    (
        "struct S { float a : 3; };\n",
        &["bitfields must be integer types"],
    ),
    ("struct S { int a : 3; };\n", &[]),
    ("struct S { __uint a : 3; };\n", &[]),
    ("struct S { __int64 a : 3; };\n", &[]),
    (
        "struct S { __int8 a : 3; };\n",
        &["bitfields must be integer types"],
    ),
    (
        "struct S { vector a : 3; };\n",
        &["bitfields must be integer types"],
    ),
    (
        "#pragma target fte\n__int8 c; __uint8 uc; __int16 s16; __uint16 us; float x; void() g = { x = c; x = uc; x = s16; x = us; };\n",
        &[
            "utof emulation: will break if temp_0 is big",
            "utof emulation: will break if temp_0 is big",
        ],
    ),
    (
        "#pragma target fte\n__int8 c; string s; void() g = { s = c; };\n",
        &["Implicit cast from __int32 to string"],
    ),
    (
        "#pragma target fte\n__uint8 c; string s; void() g = { s = c; };\n",
        &["Implicit cast from __uint32 to string"],
    ),
    (
        "float(float a) f; float(float b) f;\n",
        &["function f has no body"],
    ),
    (
        "float(float a, ...) f; float(float a) f;\n",
        &["function f has no body"],
    ),
    (
        ".float f; .vector f;\n",
        &["Type mismatch on redeclaration of f. .vector, should be .float"],
    ),
    (".float f; .float f;\n", &[]),
    ("float *p; float *p;\n", &[]),
    (
        "float *p; int *p;\n",
        &["Type mismatch on redeclaration of p. __int32*, should be float*"],
    ),
    (
        "class A : entity {}; class B : entity {}; A a; B a;\n",
        &["Optional arguments differ on redeclaration of a. class B, should be class A"],
    ),
    (
        "class A : entity {}; class B : entity {}; float c; A a; B b; entity e; void() g = { e = c ? a : b; };\n",
        &["Ternary operator with mismatching types"],
    ),
    (
        "class A : entity { float x; }; class B : entity { float x; }; float c; A a; B b; entity e; void() g = { e = c ? a : b; };\n",
        &["Ternary operator with mismatching types"],
    ),
    (
        "class A : entity { float x; }; class B : entity { vector x; }; float c; A a; B b; entity e; void() g = { e = c ? a : b; };\n",
        &["Type mismatch on ternary operator: class A vs class B"],
    ),
    (
        "float c; void() f1 = {}; float() f2 = { return 1; }; void() g = { local void() r; r = c ? f1 : f2; };\n",
        &["Type mismatch on ternary operator: void() vs float()"],
    ),
    (
        "float c; void(float a) f1 = {}; void(float b) f2 = {}; void() g = { local void(float a) r; r = c ? f1 : f2; };\n",
        &[],
    ),
    (
        "float c; void(float a) f1 = {}; void(vector b) f2 = {}; void() g = { local void(float a) r; r = c ? f1 : f2; };\n",
        &["Type mismatch on ternary operator: void(float a) vs void(vector b)"],
    ),
    (
        "float c; void(float a, ...) f1 = {}; void(float b) f2 = {}; void() g = { local void(float a) r; r = c ? f1 : f2; };\n",
        &["Ternary operator with mismatching types"],
    ),
    (
        "float c; .float f1; .vector f2; void() g = { local .float r; r = c ? f1 : f2; };\n",
        &["Type mismatch on ternary operator: .float vs .vector"],
    ),
    (
        "float c; float *p1; int *p2; void() g = { local float *r; r = c ? p1 : p2; };\n",
        &["Type mismatch on ternary operator: float* vs __int32*"],
    ),
    (
        "enum E { A, B }; enum F { C, D }; float c; void() g = { local float r; r = c ? A : C; };\n",
        &[],
    ),
    ("enum E { A, B }; E e; float e;\n", &[]),
    (
        "struct S { float a; }; struct T { float a; }; S s; T s;\n",
        &["Optional arguments differ on redeclaration of s. struct T, should be struct S"],
    ),
    ("struct S { float a; }; S s; S s;\n", &[]),
    (
        "float c; void(float a, ...) f1 = {}; void(float b) f2 = {}; void() g = { local void(float a) r; r = c ? f1 : f2; };\n",
        &["Ternary operator with mismatching types"],
    ),
    (
        "float c; void(float a, float b) f1 = {}; void(float b) f2 = {}; void() g = { local void(float a) r; r = c ? f1 : f2; };\n",
        &[
            "Type mismatch on ternary operator: void(float a, float b) vs void(float b)",
            "Implicit cast from void(float a, float b) to void(float a)",
        ],
    ),
    (
        "float c; void(float a, optional float b) f1 = {}; void(float b) f2 = {}; void() g = { local void(float a) r; r = c ? f1 : f2; };\n",
        &["Ternary operator with mismatching types"],
    ),
    (
        "float c; void(float a) f1 = {}; void() f2 = {}; void() g = { local void(float a) r; r = c ? f1 : f2; };\n",
        &["Type mismatch on ternary operator: void(float a) vs void()"],
    ),
    (
        "void(float a) f; void(float a, optional float b) f;\n",
        &[
            "Optional arguments differ on redeclaration of f. void(float a, optional float b), should be void(float a)",
            "function f has no body",
        ],
    ),
    (
        "void(float a) f1 = {}; void(float a, float b) fp; void() g = { fp = f1; };\n",
        &[
            "Assignment to const",
            "Implicit cast from void(float a) to void(float a, float b)",
            "Assignment to constant fp",
            "function fp has no body",
        ],
    ),
    (
        "void(float a) f1 = {}; void(float a, optional float b) fp; void() g = { fp = f1; };\n",
        &[
            "Assignment to const",
            "Assignment to constant fp",
            "function fp has no body",
        ],
    ),
    (
        "void(float a, optional float b) f1 = {}; void(float a) fp; void() g = { fp = f1; };\n",
        &[
            "Assignment to const",
            "Assignment to constant fp",
            "function fp has no body",
        ],
    ),
    (
        "void(float a, ...) f1 = {}; void(float a) fp; void() g = { fp = f1; };\n",
        &[
            "Assignment to const",
            "Assignment to constant fp",
            "function fp has no body",
        ],
    ),
    (
        "void() f1 = {}; void(float a) fp; void() g = { fp = f1; };\n",
        &[
            "Assignment to const",
            "Implicit cast from void() to void(float a)",
            "Assignment to constant fp",
            "function fp has no body",
        ],
    ),
    (
        "void() g = { T x; };\n",
        &[
            "Unknown value \"T\".",
            "Expected punctuation",
            "Statement does not do anything",
            "expected ;, found x",
        ],
    ),
    ("void() g = { local T x; };\n", &["\"T\" is not a type"]),
    (
        "void() g = { T x = 1; };\n",
        &[
            "Unknown value \"T\".",
            "Expected punctuation",
            "Statement does not do anything",
            "expected ;, found x",
        ],
    ),
    (
        "void() g = { T x, y; };\n",
        &[
            "Unknown value \"T\".",
            "Expected punctuation",
            "Statement does not do anything",
            "expected ;, found x",
        ],
    ),
    (
        "float T; void() g = { T x; };\n",
        &[
            "Expected punctuation",
            "Statement does not do anything",
            "expected ;, found x",
        ],
    ),
    (
        "void() g = { { typedef float T; } T x; };\n",
        &[
            "Unknown value \"T\".",
            "Expected punctuation",
            "Statement does not do anything",
            "expected ;, found x",
        ],
    ),
    ("typedef float T; void() g = { T x; };\n", &[]),
    ("class C : entity {}; void() g = { C x; };\n", &[]),
    (
        "#pragma target fte\nclass A : entity { float x; }; float c; A a; __variant v; void() g = { v = c ? a : v; };\n",
        &["Ternary operator with mismatching types"],
    ),
    (
        "#pragma target fte\nclass A : entity { float x; }; float c; A a; __variant v; void() g = { v = c ? v : a; };\n",
        &["Ternary operator with mismatching types"],
    ),
    (
        "#pragma target fte\nclass A : entity { float x; }; float c; A a; __variant v; entity e; void() g = { e = c ? a : v; };\n",
        &["Ternary operator with mismatching types"],
    ),
];

// spec FTEF-30.14: types compared by `typecmp` and `typecmp_lax` as the pinned FTEQCC compares them,
// a function by the parameters both have, any more optional
// spec FTEF-19.74: `T x;` of a name no type has is the expression `T`
#[test]
fn types_are_compared_as_fteqcc_compares_them() {
    let cases = TYPES_ARE_COMPARED_AS_FTEQCC_COMPARES_THEM_CASES;
    for (source, expected) in cases {
        let found: Vec<String> = diags(source).into_iter().map(|(_, m)| m).collect();
        assert_eq!(found, *expected, "{source}");
    }
}
