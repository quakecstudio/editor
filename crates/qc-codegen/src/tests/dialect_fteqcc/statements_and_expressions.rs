// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-16 Statements and expressions: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-16.

use qc_progs::opcode::Opcode::{BitAnd, Done, EqF, Goto, If, IfNot, StoreF};

use crate::tests::fixtures::fteqcc::{opcodes, ops};
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{
    body, fte_files, fte_progs, global, immediate, immediate_string, st, string, words,
};

// spec FTEF-16.16: a `case` nested in a statement of the body is a label of the switch, tested
// with the others after the body, as the pinned FTEQCC compiles `case 2:` inside an `if`
#[test]
fn a_nested_case_is_a_label_of_its_switch() {
    let p = fte_progs(
        "float a, b;\nvoid() t = { switch (a) { case 1: if (b) { case 2: b = 3; } break; \
         default: b = 4; } };\n",
    );
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[
            Goto, IfNot, StoreF, Goto, StoreF, Goto, EqF, If, EqF, If, Goto, Done
        ])
    );
    // The `GOTO`s jump by their `a`, `IF` and `IFNOT` by their `b`, as FTEQCC wrote them.
    let gotos = [0, 3, 5, 10].map(|at| i64::from(t[at].a));
    let tests = [1, 7, 9].map(|at| i64::from(t[at].b));
    assert_eq!(gotos, [6, 8, 6, -6]);
    assert_eq!(tests, [2, -6, -7]);
}

// spec FTEF-16.2: a type an earlier file of the module declares names a type in a later one,
// so `(Thing) 1` there is a cast, while `(gf0) & 3` of a variable stays a `&`
#[test]
fn a_cast_to_a_type_an_earlier_file_declared_is_a_cast() {
    let p = fte_files(&[
        ("a.qc", "typedef float Thing;\nfloat gf0, x;\n"),
        ("b.qc", "void() t = { x = (Thing) 1; x = (gf0) & 3; };\n"),
    ]);
    let (gf0, x) = (global(&p, "gf0"), global(&p, "x"));
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, immediate(&p, 1.0), x, 0),
            st(BitAnd, gf0, immediate(&p, 3.0), x),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-16.9: a `for`'s first clause may hold expressions and then a declaration, each
// read in its turn: the expressions' stores come before the local's
#[test]
fn a_for_clause_of_expressions_and_a_declaration_keeps_both() {
    let progs = fte_progs(
        "#pragma target fte\nint n;\n\
         void() f = { int v; for (v = 5, n = 2, int i = 1; i <= n; i++) { v++; } n = v; };\n",
    );
    let t = body(&progs, "f");
    let store = u32::try_from(qc_progs::Op::StoreI.number()).unwrap();
    assert_eq!(opcodes(&t)[..3], [store; 3]);
    assert_eq!(words(&progs, t[0].a, 1), [5]);
    assert_eq!(
        (words(&progs, t[1].a, 1), t[1].b),
        (vec![2], global(&progs, "n"))
    );
    assert_eq!(words(&progs, t[2].a, 1), [1]);
}

// spec FTEF-16.8: adjacent string literals are one string, as an argument, a global's value
// and a local's
#[test]
fn adjacent_string_literals_are_one_string() {
    let p = fte_progs(
        "void(string s) say = #1;\nstring g = \"one \" \"two\";\n\
         void() f = { say(\"a \"\n   \"b\\n\"); string l = \"e \" \"f\"; say(l); say(g); };\n",
    );
    let f = body(&p, "f");
    assert_eq!(f[0], st(StoreF, immediate_string(&p, "a b\n"), 4, 0));
    assert!(f.iter().any(|s| s.a == immediate_string(&p, "e f")));
    let g = usize::try_from(global(&p, "g")).unwrap();
    assert_eq!(
        string(&p, i32::try_from(p.globals[g].bits()).unwrap()),
        "one two"
    );
}

// spec FTEF-16.7: `++e` and `--e` update their operand as `e++` and `e--` do, and `+e` is its
// operand unchanged; a parenthesised expression whose value is discarded is discarded whole.
#[test]
fn discarded_forms_lower() {
    let source = "float g; int k; entity e; .float fl; float(float x) r = #9;\n\
         void() t1 = { (g = 1); (r(1)); (e.fl = 2); (g += 1); (g++); };\n\
         void() t2 = { +g; +r(1); g = +g; g = -(+g); autocvar(cl_x, \"0\"); };\n\
         void() t3 = { --g; ++e.fl; --e.fl; };\n\
         void() t4 = { ++k; };\n";
    // The standard target has no `OP_ADD_I` to step an integer by.
    for (pragma, lowered) in [("#pragma target fte", 4), ("#pragma target standard", 3)] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
}
