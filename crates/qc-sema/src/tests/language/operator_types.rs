// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-16 Operator types: the tests that pin `docs/spec/language.md`, section QC-16.

use qc_diag::Code;
use qc_progs::Op;

use crate::DefId;
use crate::tests::fixtures::tree::{PROGRAM, node, typed_body};
use crate::tests::fixtures::vanilla_checks::{vanilla_body, vanilla_diags};
use crate::tests::{d, index_of};
use crate::tree::{BinaryOp, Expr, Kind};

// spec QC-16.1: each operator is a node with the opcode of its row of the table.
#[test]
fn a_vanilla_body_is_its_statements_and_their_expressions() {
    let index = index_of(PROGRAM);
    let t = typed_body(&index, "t");
    let tree = t.tree();
    assert_eq!(tree.statements().len(), 5);
    let assign = node(tree, node(tree, tree.statements()[1]).children[0]);
    assert_eq!(assign.kind, Kind::Expr(Expr::Assign(BinaryOp::Assign)));
    let sum = node(tree, assign.children[1]);
    assert_eq!(sum.kind, Kind::Expr(Expr::Binary(Some(BinaryOp::Add))));
    assert_eq!(sum.typed.opcode, Some(Op::AddF));
    let h = node(tree, sum.children[0]);
    let h_def = index
        .defs
        .iter()
        .position(|d| d.name == "h")
        .map(DefId::new);
    assert_eq!((h.kind, h.typed.def), (Kind::Expr(Expr::Name), h_def));
}

// spec QC-16.1: the operators take exactly the operand types of their rows
// spec QC-16.2: no `vector / float`, no ordering of vectors, no equality of fields, no `&&` but
// of floats
// spec QC-16.4: `!` of a field is a mismatch
// spec QCD-4.2: E0302 "type mismatch for OP"
#[test]
fn operators_take_their_rows_types() {
    for quiet in [
        "a = v * v; v = v * a; v = a * v;",
        "a = s == \"x\"; a = e != e; a = !s; a = !e; a = !v;",
        "e.fl = a; a = e.fl + 1;",
    ] {
        assert_eq!(vanilla_body(quiet), [], "{quiet}");
    }
    for (statement, op) in [
        ("v = v / 2;", "/"),
        ("a = v < v;", "<"),
        ("a = fl == fl;", "=="),
        ("if (e && a) a = 1;", "&&"),
        ("a = !fl;", "!"),
        ("a = e.fl + s;", "+"),
    ] {
        assert_eq!(
            vanilla_body(statement),
            [d(Code::E0302, &format!("type mismatch for {op}"))],
            "{statement}"
        );
    }
}

// spec QC-16.8: rows match by basic types alone, an assignment's two sides must be of one basic
// type and `.` takes an entity and a field
#[test]
fn basic_types_decide_the_row() {
    assert_eq!(vanilla_body("a = g == g; a = f1 == g;"), []);
    for (statement, op) in [("a = s;", "="), ("e.fl = s;", "="), ("a = e.a;", ".")] {
        assert_eq!(
            vanilla_body(statement),
            [d(Code::E0302, &format!("type mismatch for {op}"))],
            "{statement}"
        );
    }
}

/// The cases of [`expressions_as_qcc_reports_them`], each with the pinned `qcc`'s messages.
const EXPRESSIONS_AS_QCC_REPORTS_THEM_CASES: &[(&str, &[&str])] = &[
    ("x = v * s;", &["type mismatch for *"]),
    ("x = v / x;", &["type mismatch for /"]),
    ("x = s + x;", &["type mismatch for +"]),
    ("x = s - x;", &["type mismatch for -"]),
    ("x = v == x;", &["type mismatch for =="]),
    ("x = v != x;", &["type mismatch for !="]),
    ("x = v <= x;", &["type mismatch for <="]),
    ("x = v >= x;", &["type mismatch for >="]),
    ("x = v < x;", &["type mismatch for <"]),
    ("x = v > x;", &["type mismatch for >"]),
    ("x = v && x;", &["type mismatch for ="]),
    ("x = v || x;", &["type mismatch for ="]),
    ("x = v & x;", &["type mismatch for &"]),
    ("x = v | x;", &["type mismatch for |"]),
    ("x = x * x;", &[]),
    ("v = v - v;", &[]),
    ("x = s == s;", &[]),
    ("x = e1 != e1;", &[]),
    ("x = f2 == f2;", &[]),
    ("return;", &[]),
    ("{ x = v / x; }", &["type mismatch for /"]),
    ("while (x) x = v / x;", &["type mismatch for /"]),
    ("do x = v / x; while (x);", &["type mismatch for /"]),
    ("x = (v / x);", &["type mismatch for /"]),
    ("x = e1.vf;", &["type mismatch for ="]),
    ("x = e1.ff;", &[]),
    ("x = e1.x;", &["type mismatch for ."]),
    ("x = f2(1, 2);", &["too many parameters"]),
    ("x = f2();", &[]),
    ("f8(1,2,3,4,5,6,7,8,9);", &["too many parameters"]),
    ("x = f2(v);", &["type mismatch on parm 0"]),
    ("x = x(1);", &["not a function"]),
    ("if (x) x = v / x; else x = 1;", &["type mismatch for /"]),
    ("if (x) x = 1; else x = v / x;", &["type mismatch for /"]),
    ("x = x / x;", &[]),
    ("x = x <= x;", &[]),
    ("x = x >= x;", &[]),
    ("x = x < x;", &[]),
    ("x = x > x;", &[]),
    ("x = x && x;", &[]),
    ("x = x || x;", &[]),
    ("x = x & x;", &[]),
    ("x = x | x;", &[]),
    ("x = e1 || x;", &["type mismatch for ="]),
    ("x = s || x;", &["type mismatch for ="]),
    ("x = x || s;", &["type mismatch for ||"]),
    ("x = x || v;", &["type mismatch for ||"]),
    ("x = (v);", &["type mismatch for ="]),
    ("x = (x);", &[]),
    ("v = e1.vf;", &[]),
    ("s = e1.fs;", &[]),
    ("e1 = e1.fe;", &[]),
    ("e1.fthink = f8;", &[]),
    ("x = e1.f2;", &["type mismatch for ."]),
    ("x = x.ff;", &["type mismatch for ."]),
    ("va(1,2,3,4,5,6,7,8);", &[]),
    ("va(1,2,3,4,5,6,7,8,9);", &["More than eight parameters"]),
    ("f8(1,2,3,4,5,6,7,8);", &[]),
    ("f8(1,2,3,4,5,6,7);", &["too few parameters"]),
    ("return x / v;", &["type mismatch for /"]),
    ("x = nope.ff;", &["Unknown value \"nope\""]),
    ("x = e1.nope;", &["Unknown value \"nope\""]),
    ("x = e1.fvo;", &[]),
];

// spec QC-16.1: each operator, statement and call as the pinned `qcc` reports it
// spec QC-16.8: a `.void` field read is a float
#[test]
fn expressions_as_qcc_reports_them() {
    const DEFS: &str = "float x; vector v; string s; entity e1; .vector vf; .float ff; .void() fthink; .string fs; .entity fe; .void fvo; float(float a) f2 = { return a; }; void(float a, float b, float c, float d, float e, float f, float g, float h) f8 = {}; void(...) va = {};";
    for (statement, expected) in EXPRESSIONS_AS_QCC_REPORTS_THEM_CASES {
        let found: Vec<String> = vanilla_diags(&format!("{DEFS}\nvoid() g = {{ {statement} }};\n"))
            .into_iter()
            .map(|(_, m)| m)
            .collect();
        assert_eq!(found, *expected, "{statement}");
    }
}

// spec QC-16.1: `qcc` checks no `return`'s value against the function's type
#[test]
fn a_return_value_is_not_checked() {
    for statement in ["return v;", "return;", "return x;", "return s;"] {
        let source = format!("float x; vector v; string s;\nfloat() h = {{ {statement} }};\n");
        assert_eq!(vanilla_diags(&source), [], "{statement}");
    }
}

// spec QC-16.1: a field access whose entity has a type that did not resolve is checked no
// further, the type's own error reported where it is written; a `.void` field reads as a
// float (QC-16.8)
#[test]
fn a_field_of_an_unresolved_type_is_not_checked() {
    let mismatch = d(Code::E0302, "type mismatch for .");
    let unresolved_entity =
        vanilla_diags("bogus b; .float hp; void() g = { local float a; a = b.hp; };");
    assert!(
        !unresolved_entity.contains(&mismatch),
        "{unresolved_entity:?}"
    );
    assert_eq!(
        vanilla_diags(".void fv; entity e; void() g = { local float a; a = e.fv; };"),
        []
    );
}
