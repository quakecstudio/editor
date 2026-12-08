// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-34 Statements: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-34.

use qc_diag::{Code, Span};

use crate::tests;
use crate::tests::fixtures::emulation::unable;
use crate::tests::fixtures::statements::{STATEMENT_DEFS, function, lined};
use crate::tests::fixtures::tree::{node, typed_body};
use crate::tests::recorded::{PreludeCase, Table, table};
use crate::tests::{d, diags, fte_index_of};
use crate::tree::{IfTest, Kind, Outcome, Stmt};
use crate::{DefId, SimpleType, Type};

// spec FTEF-34.9: a global's `?:` stores its first arm by its size and its last by its type,
// each a statement at global scope, an `OP_STORE_I64` two `OP_STORE_FLD`s, and a double's last
// arm word by word with no statement reported
#[test]
fn a_global_ternary_stores_each_arm() {
    let scope = |ops: &[&str]| -> Vec<(Code, String)> {
        let mut found: Vec<(Code, String)> = ops
            .iter()
            .map(|op| {
                d(
                    Code::E0345,
                    &format!("Unable to generate statements at global scope ({op})."),
                )
            })
            .collect();
        found.push(d(Code::E0214, "initializer for 'x' is not constant"));
        found
    };
    for (ty, first, last) in [
        ("vector", "STORE_V", "STORE_V"),
        ("string", "STORE_F", "STORE_S"),
        ("entity", "STORE_F", "STORE_ENT"),
        (".float", "STORE_F", "STORE_FLD"),
        ("void()", "STORE_F", "STORE_FNC"),
        ("float*", "STORE_F", "STORE_F"),
    ] {
        let source = format!("float c; var {ty} a, b; {ty} x = c ? a : b;\n");
        assert_eq!(
            diags(&source),
            scope(&["IFNOT", first, "GOTO", last]),
            "{ty}"
        );
    }
    assert_eq!(
        diags("float c; __int64 a, b; __int64 x = c ? a : b;\n"),
        scope(&[
            "IFNOT",
            "STORE_FLD",
            "STORE_FLD",
            "GOTO",
            "STORE_FLD",
            "STORE_FLD"
        ])
    );
    assert_eq!(
        diags("float c; __double a, b; __double x = c ? a : b;\n"),
        scope(&["IFNOT", "STORE_FLD", "STORE_FLD", "GOTO"])
    );
    // An arm the statement before made is stored by that statement.
    assert_eq!(
        diags("float c, a, b; float x = c ? a + 1 : b;\n"),
        scope(&["IFNOT", "ADD_F", "GOTO", "STORE_F"])
    );
}

// spec FTEF-34.9: at global scope a field is read by the load of its type, which the id target
// replaces for an integer or a pointer by `OP_LOAD_F` and makes plain statements for a 64-bit one
// spec FTEF-27.9: `OP_LOAD_I` and `OP_LOAD_P` are `OP_LOAD_F` on a target without them
#[test]
fn a_field_read_at_global_scope_is_its_load() {
    let load = |target: &str, ty: &str| -> Vec<(Code, String)> {
        diags(&format!("{target}\nentity e; .{ty} ff; {ty} x = e.ff;\n"))
            .into_iter()
            .filter(|(code, _)| *code == Code::E0345)
            .collect()
    };
    let fte = "#pragma target fte";
    for (ty, id, on_fte) in [
        ("float", Some("LOADF_F"), Some("LOADF_F")),
        ("vector", Some("LOADF_V"), Some("LOADF_V")),
        ("string", Some("LOADF_S"), Some("LOADF_S")),
        ("entity", Some("LOADF_ENT"), Some("LOADF_ENT")),
        (".float", Some("LOADF_FLD"), Some("LOADF_FLD")),
        ("void()", Some("LOADF_FNC"), Some("LOADF_FNC")),
        ("int", Some("LOADF_F"), Some("LOADF_I")),
        ("__uint", Some("LOADF_F"), Some("LOADF_I")),
        ("float*", Some("LOADF_F"), Some("LOADF_P")),
        ("__int64", None, Some("LOADF_I64")),
        ("__double", None, Some("LOADF_I64")),
    ] {
        assert_eq!(
            load("", ty),
            id.map(unable).into_iter().collect::<Vec<_>>(),
            "{ty}"
        );
        assert_eq!(
            load(fte, ty),
            on_fte.map(unable).into_iter().collect::<Vec<_>>(),
            "fte {ty}"
        );
    }
}

// spec FTEF-34.1: a statement is checked as `QCC_PR_ParseStatement` checks it
// spec FTEF-34.3: a switch's cases are checked against its operand
// spec FTEF-30.21: a condition is tested as `QCC_Generate_OP_IFNOT` tests it
#[test]
fn statements_1_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&STATEMENTS.rows()[0..250]);
}

// spec FTEF-34.1: a statement is checked as `QCC_PR_ParseStatement` checks it
// spec FTEF-34.3: a switch's cases are checked against its operand
// spec FTEF-30.21: a condition is tested as `QCC_Generate_OP_IFNOT` tests it
#[test]
fn statements_2_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&STATEMENTS.rows()[250..]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_1_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CONTROL_FLOW.rows()[0..250]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_2_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CONTROL_FLOW.rows()[250..500]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_3_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CONTROL_FLOW.rows()[500..750]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_4_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CONTROL_FLOW.rows()[750..1000]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_5_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CONTROL_FLOW.rows()[1000..1250]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_6_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CONTROL_FLOW.rows()[1250..1500]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_7_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CONTROL_FLOW.rows()[1500..1750]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_8_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CONTROL_FLOW.rows()[1750..2000]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_9_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CONTROL_FLOW.rows()[2000..2250]);
}

// spec FTEF-34.6: the finished function's missing returns and unreachable code
// spec FTEF-21.24: a stripped arm's breaks and continues are forgotten
#[test]
fn control_flow_10_are_reported_as_fteqcc_reports_them() {
    PreludeCase::check_all(&CONTROL_FLOW.rows()[2250..]);
}

/// Returns, conditions, loops, switches, `thinktime` and expression statements, on the standard
/// and FTE targets: the pinned FTEQCC's diagnostics for each.
const STATEMENTS: Table = table!("statements.jsonl");

/// Returns, breaks, continues, gotos and labels in nested loops, switches and conditions, with
/// and without a return after them: the pinned FTEQCC's diagnostics for each.
const CONTROL_FLOW: Table = table!("control_flow.jsonl");

// spec FTEF-34.1: `return;` in a function that returns a value warns once, and not after
// `return =`, which stores its value with no cast; a value is cast to the return type; a value
// returned from a `void` function warns;
// `__NULL__` returns from any function
// spec QCD-7.98: W0256 for a bare `return;` in a function that returns a value
// spec QCD-7.99: W0257 for a value returned from a `void` function
#[test]
fn returns() {
    let nothing = d(Code::W0256, "'g' returned nothing, expected float");
    assert_eq!(function("float", "return;"), std::slice::from_ref(&nothing));
    assert_eq!(
        function("float", "return; return;"),
        std::slice::from_ref(&nothing)
    );
    assert_eq!(function("float", "if (a) return 1; return;"), [nothing]);
    for quiet in [
        "return = 1; return;",
        "return = a;",
        "return __NULL__;",
        "return 0;",
        "return a;",
    ] {
        assert_eq!(function("float", quiet), [], "{quiet}");
    }
    // FTEF-34.1: `return =` stores with no cast, so another type warns as a store does.
    assert_eq!(
        function("float", "return = s;"),
        [d(Code::W0240, "type mismatch: string s to float ret*")]
    );
    assert_eq!(
        function("float", "return s;"),
        [d(Code::E0213, "Cannot cast from string to float")]
    );
    assert_eq!(
        function("float", "return i;"),
        [d(Code::E0125, "itof emulation: denormals are unsafe i")]
    );
    assert_eq!(
        function("vector", "return 1;"),
        [d(Code::W0220, "Implicit cast from float to vector")]
    );
    for (body, ty) in [
        ("return 1;", "float"),
        ("return s;", "string"),
        ("return a+1;", "float"),
    ] {
        assert_eq!(
            function("void", body),
            [d(Code::W0257, &format!("'g' returned {ty}, expected void"))],
            "{body}"
        );
    }
}

// spec FTEF-34.2: `if !()` and `if not()` warn that they are FTEQCC's, `WARN_FTE_SPECIFIC`, which
// is off by default
// spec QCD-7.103: W0261 for `if !()` and `if not()`
#[test]
fn negated_ifs() {
    let body = "void() g = { if !(a) a = 1; if not(a) a = 2; };\n";
    assert_eq!(diags(&format!("{STATEMENT_DEFS}{body}")), []);
    assert_eq!(
        diags(&format!(
            "{STATEMENT_DEFS}#pragma warning enable F311\n{body}"
        )),
        [
            d(Code::W0261, "if !() is specific to fteqcc"),
            d(Code::W0261, "if not() is specific to fteqcc or hexen2")
        ]
    );
}

// spec FTEF-34.2: a condition is tested for its type; an assignment at its top is "suggest
// parenthesis"
// spec FTEF-34.3: `while` and `do` test their conditions as `if` does
// spec FTEF-34.4: a `for` condition is tested with no test of its type
#[test]
fn conditions() {
    for quiet in [
        "if (s) a = 1;",
        "if !(s) a = 1;",
        "if (v) a = 1;",
        "while (s) a = 1;",
        "do a = 1; while (s);",
        "for (; s;) a = 1;",
        "for (; vr;) a = 1;",
        "if (\"x\") a = 1;",
        "while (1) a = 1;",
    ] {
        assert_eq!(function("void", quiet), [], "{quiet}");
    }
    for mismatch in [
        "if (vr) a = 1;",
        "while (vr) a = 1;",
        "do a = 1; while (vr);",
    ] {
        assert_eq!(
            function("void", mismatch),
            [d(Code::W0247, "conditional type mismatch: variant")],
            "{mismatch}"
        );
    }
    assert_eq!(
        function("void", "do a = 1; while (a = 2);"),
        [d(
            Code::W0242,
            "suggest parenthesis for assignment used as truth value"
        )]
    );
}

// spec FTEF-34.5: each case value is made the switch's type, a formula is refused, a type no
// comparison takes is "Bad switch type", and a range of no number warns
// spec QCD-4.47: E0342 for a case value that generates code
// spec QCD-4.48: E0343 for a switch on a type no comparison takes
// spec QCD-7.102: W0260 for a case range of no number
#[test]
fn switches() {
    for quiet in [
        "switch (a) { case a: break; case self.nextthink: break; }",
        "switch (a) { case 1 + 2: break; case 1 .. 2: break; }",
        "switch (v) { case 1: break; }",
        "switch (a) { case 0: break; }",
    ] {
        assert_eq!(function("void", quiet), [], "{quiet}");
    }
    let cases = [
        (
            "switch (a) { case 1: a = 2; break; case s: break; }",
            d(
                Code::E0227,
                "Implicit type mismatch. Needed float, got string.",
            ),
        ),
        (
            "switch (a) { case 1: break; case a+1: break; }",
            d(Code::E0342, "Case statements may not use formulas"),
        ),
        (
            "switch (s) { case 1 .. 2: break; }",
            d(
                Code::E0227,
                "Implicit type mismatch. Needed string, got float.",
            ),
        ),
        (
            "switch (a) { case 1 .. 2: break; case i: break; }",
            d(Code::E0125, "itof emulation: denormals are unsafe i"),
        ),
        (
            "switch (i) { case 1: break; case 2.5: break; }",
            d(
                Code::W0234,
                "Numerical overflow. 2.500000 will be rounded to 2",
            ),
        ),
        (
            "switch (s) { case \"a\" .. \"b\": break; }",
            d(Code::W0260, "switch caserange MUST be a float or integer"),
        ),
        (
            "switch (vr) { case 1: break; }",
            d(Code::E0343, "Bad switch type"),
        ),
        (
            "switch (self) { case self: break; }",
            d(Code::W0239, "Result of comparison is constant"),
        ),
    ];
    for (body, expected) in cases {
        assert_eq!(function("void", body), [expected], "{body}");
    }
}

// spec FTEF-34.7: `thinktime e : t;` makes `t` a float, and refuses an `e` that is no entity
// spec QCD-4.49: E0344 for a `thinktime` of no entity or no float
#[test]
fn thinktime() {
    assert_eq!(function("void", "__thinktime self : 1;"), []);
    let cases = [
        (
            "__thinktime a : 1;",
            d(Code::E0344, "thinktime type mismatch"),
        ),
        (
            "__thinktime self : s;",
            d(
                Code::E0227,
                "Implicit type mismatch. Needed float, got string.",
            ),
        ),
        (
            "__thinktime self : i;",
            d(Code::E0125, "itof emulation: denormals are unsafe i"),
        ),
        (
            "__thinktime self : v;",
            d(
                Code::E0227,
                "Implicit type mismatch. Needed float, got vector.",
            ),
        ),
    ];
    for (body, expected) in cases {
        assert_eq!(function("void", body), [expected], "{body}");
    }
}

// spec FTEF-34.6: a function that returns a value warns when its last statement is no return or
// backward jump, or when a condition jumps to its end
// spec QCD-7.100: W0258 for a function some path through which returns no value
#[test]
fn missing_returns() {
    let missing = d(Code::W0258, "g: not all control paths return a value");
    for body in [
        "a = 1;",
        "",
        "if (a) return 1;",
        "return 1; a = 2;",
        "do { return 1; } while (a);",
        "while (a) { return 1; }",
    ] {
        assert_eq!(
            function("float", body),
            std::slice::from_ref(&missing),
            "{body}"
        );
    }
    assert_eq!(
        function(
            "float",
            "if (a < 0) return 1; if ((a == 3) && (3 >= 0)) return 1;"
        ),
        [d(Code::W0239, "Result of comparison is constant"), missing]
    );
    for body in [
        "if (a) return 1; else return 2;",
        "while (1) { return 1; }",
        "while (1) { a = 1; }",
        "for (;;) { a = 1; }",
        "switch (a) { case 1: return 1; default: return 2; }",
        "if (a) { return 1; } else { if (a) return 2; else return 3; }",
        "if (1) return 1;",
        "switch (a) { case 1: return 1; } return 2;",
        "while (a) return 1; return 2;",
        "while (1) { if (a) break; } return 1;",
        "if (a < 0) return 1; if (a) return 1;",
        "return = 1;",
    ] {
        assert_eq!(function("float", body), [], "{body}");
    }
}

// spec FTEF-34.6: a statement after a `return` or a `goto` that no jump reaches is unreachable
// spec QCD-7.101: W0259 for code no path reaches
#[test]
fn unreachable_code() {
    let unreachable = d(Code::W0259, "g: contains unreachable code (line 2)");
    for body in [
        "for (a = 1; ; a = 2) break;",
        "return; a = 2;",
        "while (a) { break; a = 3; }",
        "goto l; a = 1; l: a = 2;",
        "goto l; a = 1; a = 3; l: a = 2;",
    ] {
        assert_eq!(
            function("void", body),
            std::slice::from_ref(&unreachable),
            "{body}"
        );
    }
    assert_eq!(
        function("float", "return 1; a = 2; return 3;"),
        [unreachable]
    );
    for quiet in [
        "switch (a) { case 1: }",
        "switch (a) { }",
        "switch (a) { case 1: return; }",
        "switch (a) { case 1: a = 2; break; default: return; }",
        "return; return;",
    ] {
        assert_eq!(function("void", quiet), [], "{quiet}");
    }
}

// spec FTEF-34.6: an error in a body ends FTEQCC's parse of its function, which is not checked
// for its returns
#[test]
fn an_error_skips_the_return_checks() {
    assert_eq!(
        function("float", "a = s; a = 1;"),
        [d(Code::E0213, "Cannot cast from string to float")]
    );
}

// spec FTEF-34.1: `return;` and `return =` in a function returning a type larger than a vector
// are fatal errors
// spec FTEF-34.8: such a function needs `OP_STORE_P`, and warns that it is inefficient
// spec QCD-4.50: E0341 for `return;` or `return =` of a type larger than a vector
// spec QCD-7.104: W0262 for a function returning a type larger than a vector
#[test]
fn large_returns() {
    let source = |target: &str, body: &str| {
        format!("{target}struct s {{float a, b, c, d;}};\ns() g = {{ {body} }};\n")
    };
    let fte = "#pragma target fte\n";
    assert_eq!(
        diags(&source("", "return;")),
        [d(
            Code::E0320,
            "Opcode \"=|STORE_P\" not valid for target. Consider the use of: #pragma target fte"
        )]
    );
    assert_eq!(
        diags(&source(fte, "return;")),
        [d(Code::E0341, "'g' returned nothing, expected s")]
    );
    assert_eq!(
        diags(&source(fte, "return = 1;")),
        [d(Code::E0341, "'g' not supported when returning s")]
    );
    assert_eq!(
        diags(&source(fte, "local s x; return x;")),
        [d(
            Code::W0262,
            "Function g returns (large) struct s. This is inefficient."
        )]
    );
    // A struct of no more words than a vector returns as a value does.
    assert_eq!(
        diags("struct s {float a, b;};\ns() g = { return; };\n"),
        [d(Code::W0256, "'g' returned nothing, expected s")]
    );
}

// spec FTEF-34.5: a switch on a strict enum warns of each item no case covers, the last
// first; a `default` covers them all
// spec QCD-7.105: W0263 for an item of a strict enum no case of its switch covers
// spec FTEF-30.21: a strict enum's test is "conditional type mismatch"
#[test]
fn enum_switches() {
    let source = |cases: &str| {
        format!(
            "enum class E : float {{A, B, C}}; E e;\nvoid() g = {{ switch (e) {{ {cases} }} }};\n"
        )
    };
    let mismatch = d(Code::W0247, "conditional type mismatch: enum");
    assert_eq!(
        diags(&source("case E::A: break;")),
        [
            d(Code::W0263, "E::C not part of switch"),
            d(Code::W0263, "E::B not part of switch"),
            mismatch.clone()
        ]
    );
    assert_eq!(
        diags(&source("case E::A: break; default: break;")),
        std::slice::from_ref(&mismatch)
    );
    assert_eq!(
        diags(&source(
            "case E::A: break; case E::B: break; case E::C: break;"
        )),
        std::slice::from_ref(&mismatch)
    );
    assert_eq!(
        diags("enum class E : float {A, B}; E e; float a;\nvoid() g = { if (e) a = 1; };\n"),
        [mismatch]
    );
    assert_eq!(
        diags(&source("case 0: break;")),
        [d(
            Code::E0227,
            "Implicit type mismatch. Needed enum, got float."
        )]
    );
}

// spec FTEF-34.9: an initialiser of a global that needs code is "Unable to generate statements
// at global scope" for each statement, then "is not constant"; a constant one is neither
// spec QCD-4.51: E0345 for a statement generated at global scope
// spec FTEF-30.7: a vector of one non-null component is that component times its axis; a
// component left out is 0
#[test]
fn global_initialisers() {
    let unable = |op: &str| {
        d(
            Code::E0345,
            &format!("Unable to generate statements at global scope ({op})."),
        )
    };
    let not_constant = |name: &str| {
        d(
            Code::E0214,
            &format!("initializer for '{name}' is not constant"),
        )
    };
    let cases: [(&str, Vec<(Code, String)>); 7] = [
        (
            "float a; float b = a + 1;",
            vec![unable("ADD_F"), not_constant("b")],
        ),
        ("float b = 1 + 2;", vec![]),
        ("const vector v = [19, 20];", vec![]),
        (
            "float a; vector w = [a];",
            vec![unable("MUL_VF"), not_constant("w")],
        ),
        (
            "float a; vector w = [a, 1];",
            vec![
                unable("STORE_F"),
                unable("STORE_F"),
                unable("STORE_F"),
                not_constant("w"),
            ],
        ),
        (
            "string(float x, string y, vector z) f = #1; string b = f(1, \"a\", [1,2,3]);",
            vec![
                unable("STORE_F"),
                unable("STORE_F"),
                unable("STORE_V"),
                unable("CALL3"),
                not_constant("b"),
            ],
        ),
        (
            "float a; float b = a ? 1 : 2;",
            vec![
                unable("IFNOT"),
                unable("STORE_F"),
                unable("GOTO"),
                unable("STORE_F"),
                not_constant("b"),
            ],
        ),
    ];
    for (source, expected) in cases {
        assert_eq!(diags(&format!("{source}\n")), expected, "{source}");
    }
    assert_eq!(
        diags("entity self; .float fl; float b = self.fl;\n"),
        [unable("LOADF_F"), not_constant("b")]
    );
    assert_eq!(
        diags("int i; float b = i + 1;\n"),
        [
            d(Code::E0125, "itof emulation: denormals are unsafe i"),
            unable("DIV_F"),
            unable("ADD_F"),
            not_constant("b")
        ]
    );
}

// spec FTEF-34.10, QCD-4.56: a second `default` is "Duplicated default case", after the errors
// of the cases before it
#[test]
fn a_second_default_is_refused() {
    let found = |source: &str| -> Vec<(Code, String)> {
        diags(source)
            .into_iter()
            .filter(|(code, _)| *code != Code::W0204)
            .collect()
    };
    assert_eq!(
        found("void() g = { switch (1) { default: case 1: default: ; } };\n"),
        [d(Code::E0352, "Duplicated default case")]
    );
    assert_eq!(
        found("void() g = { switch (1) { default: break; } switch (2) { default: ; } };\n"),
        []
    );
    assert_eq!(
        found("void() g = { switch (1) { case \"a\": default: default: ; } };\n"),
        [d(
            Code::E0227,
            "Implicit type mismatch. Needed float, got string."
        )]
    );
}

// spec FTEF-34.9: at global scope an argument of more than three words is copied three words a
// parameter as it is read, the others stored after; `OP_CALL1H` passes the first two parameters
// with no store and calls by `OP_CALLnH`
#[test]
fn global_calls_store_their_arguments() {
    let unable = |op: &str| {
        d(
            Code::E0345,
            &format!("Unable to generate statements at global scope ({op})."),
        )
    };
    let defs = "struct st { vector a, b; }; struct s5 { vector a; float b, c; }; st S; s5 S5; \
                __int64 L;\nfloat(float f, s5 s) q5 = #6; float(st s) q = #4; \
                float(__int64 l, vector v, float x) q7 = #8; float() z = #3;\n";
    let at = |target: &str, init: &str| {
        let found = diags(&format!("{target}\n{defs}float r = {init};\n"));
        found
            .into_iter()
            .filter(|(code, _)| *code == Code::E0345)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        at("", "q5(1, S5)"),
        ["STORE_V", "STORE_F", "STORE_F", "STORE_F", "CALL3"].map(unable)
    );
    assert_eq!(at("", "q(S)"), ["STORE_V", "STORE_V", "CALL2"].map(unable));
    assert_eq!(
        at("", "q7(L, '1 1 1', 2)"),
        ["STORE_V", "STORE_V", "STORE_F", "CALL3"].map(unable)
    );
    assert_eq!(at("", "z()"), [unable("CALL0")]);
    let fte = "#pragma target fte";
    assert_eq!(
        at(fte, "q5(1, S5)"),
        ["STORE_V", "STORE_I64", "CALL3H"].map(unable)
    );
    assert_eq!(
        at(fte, "q7(L, '1 1 1', 2)"),
        ["STORE_F", "CALL3H"].map(unable)
    );
    assert_eq!(at(fte, "z()"), [unable("CALL0")]);
}

/// The cases of [`gotos_find_their_labels_at_the_function_s_end`], each with the pinned
/// FTEQCC's messages and their lines.
const GOTOS_CASES: &[(&str, &[(u32, &str)])] = &[
    ("void() f = { if (0) { goto nowhere; } };\n", &[]),
    ("void() f = { if (0) goto nowhere; else return; };\n", &[]),
    ("void() f = { if (1) {} else goto nowhere; };\n", &[]),
    (
        "void() f = { goto nowhere; };\n",
        &[(1, "Goto statement with no matching label \"nowhere\"")],
    ),
    ("void() f = { if (0) { goto a; } a: return; };\n", &[]),
    ("void() f = { if (0) { a: return; } goto a; };\n", &[]),
    (
        "float() f = {\n\tgoto x;\n\tgoto y;\n\tif (0) continue;\n\twhile (1) break;\n\tcontinue;\n\n};\nvoid() g = { goto z; };\n",
        &[
            (8, "Goto statement with no matching label \"x\""),
            (9, "Goto statement with no matching label \"z\""),
        ],
    ),
    (
        "float a;\nvoid() f = { goto top;\na = 1;\ntop:\na = 2; };\n",
        &[(3, "f: contains unreachable code (line 3)")],
    ),
    (
        "float a;\nvoid() g = { top: a = 1; };\nvoid() f = { goto top; };\n",
        &[(3, "Goto statement with no matching label \"top\"")],
    ),
    (
        "float a;\nvoid() f = { goto out; void() h = { out: a = 1; }; };\n",
        &[(2, "f: contains unreachable code (line 2)")],
    ),
    (
        "float a;\nvoid() f = { goto out; void() h = { a = 1; }; out: a = 2; };\n",
        &[(2, "Goto statement with no matching label \"out\"")],
    ),
    (
        "float a;\nvoid() f = { top: a = 1; void() h = { a = 2; }; goto top; };\n",
        &[(2, "Goto statement with no matching label \"top\"")],
    ),
    (
        "const float K = 0;\nvoid() f = { if (K) goto nowhere; };\n",
        &[],
    ),
    (
        "void() f = { while (0) goto nowhere; };\n",
        &[(1, "Goto statement with no matching label \"nowhere\"")],
    ),
    (
        "void() f = { goto nowhere; continue; };\n",
        &[(1, "Goto statement with no matching label \"nowhere\"")],
    ),
    (
        "float a;\nvoid() f = { goto out; void() h = { goto in; a = 1; }; in: a = 2; };\n",
        &[(2, "Goto statement with no matching label \"out\"")],
    ),
    (
        "float a;\nvoid() f = { void() h = { goto in; a = 1; }; in: a = 2; };\n",
        &[(2, "Goto statement with no matching label \"in\"")],
    ),
    (
        "float a;\nvoid() f = { void() h = { in: a = 1; }; goto in; };\n",
        &[(2, "Goto statement with no matching label \"in\"")],
    ),
    (
        "float a;\nvoid() f = { goto x; void() h = { x: a = 1; void() k = { a = 3; }; }; };\n",
        &[(2, "f: contains unreachable code (line 2)")],
    ),
    (
        "float a;\nvoid() f = { goto nowhere; void() h = { a = 1; }; };\n",
        &[(2, "Goto statement with no matching label \"nowhere\"")],
    ),
    (
        "void() f = {\n\treturn;\n\tlocal float a = 1;\n};\n",
        &[(3, "f: contains unreachable code (line 3)")],
    ),
    (
        "void() f = {\n\treturn;\n\n\tprint(\"x\");\n\tprint(\"y\");\n};\n",
        &[(4, "Unknown value \"print\".")],
    ),
    (
        "float() f = {\n\tif (1) return 1;\n\tlocal float x;\n\tx = 2;\n};\n",
        &[(5, "f: not all control paths return a value")],
    ),
];

// spec FTEF-34.12: the first `goto` generated with no label read since the last function's end
// is fatal at the function's `}`; a stripped arm's `goto` is not checked, and a function defined
// inside another checks the gotos and labels read since the last end, then forgets them
// spec QCD-4.81: E0308 "Goto statement with no matching label \"NAME\"" at the closing brace
// spec FTEF-34.13: unreachable code is reported at its own line
#[test]
fn gotos_find_their_labels_at_the_function_s_end() {
    for (source, expected) in GOTOS_CASES {
        let expected: Vec<(u32, String)> = expected
            .iter()
            .map(|&(line, m)| (line, m.to_owned()))
            .collect();
        assert_eq!(lined(source), expected, "{source}");
    }
}

// spec FTEF-34.14: the profile's own text for a program FTEQCC refuses too: `typedef ;` at its own
// line; and FTEF-16.2: `(T *)0` with `T` no type is no cast, so FTEQCC's two errors follow
#[test]
fn programs_both_refuse_keep_this_profile_s_text() {
    assert_eq!(
        lined("typedef ;\n"),
        [(1, "typedef defines no types".to_owned())]
    );
    assert_eq!(
        lined("void() f = { local float y = (T *)0; };\n"),
        [
            (1, "\")\" - not a name".to_owned()),
            (1, "Unknown value \"T\".".to_owned())
        ]
    );
}

// spec FTEF-34.2: `if`, `if not` and `if !` are told apart, the last two acting when the
// condition fails.
#[test]
fn an_if_records_how_it_tests_its_condition() {
    let index =
        fte_index_of("float g;\nvoid() t = { if (g) g = 1; if not (g) g = 2; if !(g) g = 3; };\n");
    let t = typed_body(&index, "t");
    let tree = t.tree();
    let tests: Vec<(IfTest, Outcome)> = tree
        .statements()
        .iter()
        .filter_map(|&id| match node(tree, id).kind {
            Kind::Stmt(Stmt::If(test)) => Some((test, test.outcome())),
            _ => None,
        })
        .collect();
    assert_eq!(
        tests,
        [
            (IfTest::Holds, Outcome::Holds),
            (IfTest::Not, Outcome::Fails),
            (IfTest::Bang, Outcome::Fails),
        ]
    );
}

// spec FTEF-34.9: the check stage keeps the type of each expression it reads, by its span
#[test]
fn a_checked_body_keeps_its_expression_types() {
    let source = "float a; string s; void() g = { a = a + 1; s = \"x\"; };";
    let index = tests::fte_index_of(source);
    let g = index
        .defs
        .iter()
        .position(|d| d.name == "g")
        .map(DefId::new)
        .unwrap();
    let body = &index.bodies[&g];
    let at = |text: &str| {
        let start = source.find(text).unwrap();
        body.tree().type_at(Span::new(start, start + text.len()))
    };
    assert_eq!(at("a + 1"), Some(&Type::Simple(SimpleType::Float)));
    assert_eq!(at("\"x\""), Some(&Type::Simple(SimpleType::String)));
    assert_eq!(at("g = {"), None);
}
