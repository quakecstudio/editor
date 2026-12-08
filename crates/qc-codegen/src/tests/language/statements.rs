// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-14 Statements: the tests that pin `docs/spec/language.md`, section QC-14.

use qc_progs::Op;
use qc_progs::opcode::Opcode::{AddF, Done, Goto, If, IfNot, Lt, Return, StoreF, SubF};

use crate::ir::Name;
use crate::tests;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::lowering::{PROGRAM, expect_lowered, lowered};
use crate::tests::{body, global, immediate, progs, st};

// QC-14.4, QC-14.5, FTEF-34.16: the generated body holds its jumps: an `if`'s `IFNOT`, an
// `IF` where the test was `!x` of a float, a `while`'s test and `GOTO` back, a `return`'s
// `RETURN`
#[test]
fn a_generated_body_holds_its_jumps() {
    let source =
        "float a; void() t = { if (a) a = 1; if (!a) a = 2; while (a) a = a - 1; return; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    assert_eq!(
        index
            .code(t)
            .statements()
            .iter()
            .map(|statement| statement.op)
            .collect::<Vec<_>>(),
        [
            Op::IfnotI,
            Op::StoreF,
            Op::IfI,
            Op::StoreF,
            Op::IfnotI,
            Op::SubF,
            Op::Goto,
            Op::Return,
            Op::Done,
        ]
    );
}

// QC-14.4, QC-14.5: each jump names its target, the generated statement it goes to, and a
// conditional jump its condition: an `if`'s `IFNOT` past its arm, a `while`'s test to its end,
// `break` to the loop's end, `continue` and the loop's `GOTO` back to its test
#[test]
fn a_generated_body_names_its_jumps() {
    let source = "float a; void() t = { if (a) a = 1; while (a) { if (a) break; continue; } };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let a = Some(Name::Def(def("a"), 0));
    let jumps: Vec<_> = index
        .code(def("t"))
        .statements()
        .iter()
        .map(|statement| (statement.op, statement.a, statement.b))
        .filter(|(op, _, _)| matches!(op, Op::IfnotI | Op::Goto))
        .collect();
    let to = |at| Some(Name::Jump(at));
    assert_eq!(
        jumps,
        [
            (Op::IfnotI, a, to(2)),
            (Op::IfnotI, a, to(7)),
            (Op::IfnotI, a, to(5)),
            (Op::Goto, to(7), None),
            (Op::Goto, to(2), None),
            (Op::Goto, to(2), None),
        ]
    );
}

/// Asserts every body of `source` lowers as recorded for the running test, and that there is at
/// least one.
fn assert_lowered_as_recorded(source: &str) {
    let bodies: Vec<_> = lowered(source)
        .into_iter()
        .map(|(name, body)| (name, Ok(body)))
        .collect();
    assert!(!bodies.is_empty());
    expect_lowered(&bodies);
}

// spec QC-14.3: `if`, `while`, `do` and `return` lower to `qcc`'s jumps and `RETURN`.
// spec QC-16.1: each operator is its opcode's one statement into a new temporary.
// spec QC-17.3: a field target's `LOAD_*` becomes `ADDRESS`, stored through.
// spec QC-18.3: each argument is stored to its parameter slot as it is read.
#[test]
fn every_vanilla_construct_lowers_as_recorded() {
    let compiled = tests::compile_source(PROGRAM);
    assert!(compiled.is_ok(), "{:?}", compiled.err());
    assert_lowered_as_recorded(PROGRAM);
}

// spec QC-14.4, QC-22.1, QC-22.2: `if (e) s1 else s2` is `IFNOT e` to s2, s1, `GOTO` past s2;
// IFNOT's branch is operand b, GOTO's operand a, each relative to the branch statement.
#[test]
fn if_else_branches_past_each_arm() {
    let p = progs("float a, b;\nvoid() f = { if (a) b = 1; else b = 2; };\n");
    let (a, b) = (global(&p, "a"), global(&p, "b"));
    let (one, two) = (immediate(&p, 1.0), immediate(&p, 2.0));
    assert_eq!(
        body(&p, "f"),
        [
            st(IfNot, a, 3, 0),
            st(StoreF, one, b, 0),
            st(Goto, 2, 0, 0),
            st(StoreF, two, b, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec QC-14.4: `else` binds to the nearest `if`; an `if` with no `else` branches past its
// statement.
#[test]
fn else_binds_to_the_nearest_if() {
    let p = progs("float a, b, c;\nvoid() f = { if (a) if (b) c = 1; else c = 2; };\n");
    let (a, b, c) = (global(&p, "a"), global(&p, "b"), global(&p, "c"));
    let (one, two) = (immediate(&p, 1.0), immediate(&p, 2.0));
    assert_eq!(
        body(&p, "f"),
        [
            st(IfNot, a, 5, 0),
            st(IfNot, b, 3, 0),
            st(StoreF, one, c, 0),
            st(Goto, 2, 0, 0),
            st(StoreF, two, c, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec QC-14.5, QC-22.1: `while (e) s` is the condition, `IFNOT` past the loop, the body, and
// a `GOTO` back to the condition's first statement.
#[test]
fn while_tests_first_and_jumps_back() {
    let p = progs("float a;\nvoid() f = { while (a) a = a - 1; };\n");
    let a = global(&p, "a");
    let one = immediate(&p, 1.0);
    let t = one + 1;
    assert_eq!(
        body(&p, "f"),
        [
            st(IfNot, a, 4, 0),
            st(SubF, a, one, t),
            st(StoreF, t, a, 0),
            st(Goto, -3, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec QC-14.6, QC-22.1: `do s while (e);` is the body, the condition, then `IF` back to the
// body's first statement.
#[test]
fn do_while_tests_last_and_jumps_back() {
    let p = progs("float a;\nvoid() f = { do a = a + 1; while (a < 3); };\n");
    let a = global(&p, "a");
    let one = immediate(&p, 1.0);
    let three = immediate(&p, 3.0);
    let (t, u) = (one + 1, three + 1);
    assert_eq!(
        body(&p, "f"),
        [
            st(AddF, a, one, t),
            st(StoreF, t, a, 0),
            st(Lt, a, three, u),
            st(If, u, -3, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec QC-14.3: `return;` is `RETURN` with no operand, `return e;` is `RETURN e`.
#[test]
fn return_with_and_without_a_value() {
    let p = progs("float() f = { return 1; };\nvoid() g = { return; };\n");
    let one = immediate(&p, 1.0);
    assert_eq!(body(&p, "f"), [st(Return, one, 0, 0), st(Done, 0, 0, 0)]);
    assert_eq!(body(&p, "g"), [st(Return, 0, 0, 0), st(Done, 0, 0, 0)]);
}

// spec QC-14.9: an expression statement emits its statements, none for a lone name.
#[test]
fn an_expression_statement_with_no_effect_is_emitted() {
    let p = progs("float a;\nvoid() f = { a; a + 1; };\n");
    let a = global(&p, "a");
    let one = immediate(&p, 1.0);
    assert_eq!(
        body(&p, "f"),
        [st(AddF, a, one, one + 1), st(Done, 0, 0, 0)]
    );
}
