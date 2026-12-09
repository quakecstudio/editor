// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-15 Declarations: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-15.

use qc_progs::Op;
use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{Done, StoreF};

use crate::ir::Name;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{opcodes, ops};
use crate::tests::{body, fte_progs, global, st, string, words};

// FTEF-15.11: a `__wrap` body's `prior` is the function it wraps, called with the wrapper's
// own type
#[test]
fn a_generated_wrap_calls_its_prior() {
    let source = "void(string m) objerror = #11; \
        __wrap void(string msg) objerror = { prior(msg); };";
    let index = Module::fteqcc(source);
    let objerror = index.id("objerror");
    let statements: Vec<_> = index
        .code(objerror)
        .statements()
        .iter()
        .map(|s| (s.op, s.a))
        .collect();
    assert_eq!(statements[1], (Op::Call1, Some(Name::Prior)));
}

// spec FTEF-15.11: a wrap definition takes over its function's number, the wrapped body moves
// to `prior*NAME` at the end of the table, and `prior` is a constant of that record's number
#[test]
fn a_wrap_calls_the_body_it_moved() {
    let p = fte_progs(
        "void() a = #1;\nvoid() b = #2;\nvoid() f = { a(); };\n\
         __wrap void() f = { prior(); b(); };\n",
    );
    let number =
        usize::try_from(p.globals[usize::try_from(global(&p, "f")).unwrap()].bits()).unwrap();
    let wrapper = &p.functions[number];
    assert_eq!(string(&p, wrapper.s_name), "f");
    let moved = p.functions.last().unwrap();
    assert_eq!(string(&p, moved.s_name), "prior*f");
    let first = usize::try_from(moved.first_statement).unwrap();
    assert_eq!(
        p.statements[first],
        st(Opcode::Call0, global(&p, "a"), 0, 0)
    );
    let start = usize::try_from(wrapper.first_statement).unwrap();
    let call = p.statements[start];
    assert_eq!(call.op, u32::from(Opcode::Call0.number()));
    let prior = usize::try_from(p.globals[usize::try_from(call.a).unwrap()].bits()).unwrap();
    assert_eq!(prior, p.functions.len() - 1);
    assert_eq!(
        p.statements[start + 1],
        st(Opcode::Call0, global(&p, "b"), 0, 0)
    );
}

// spec FTEF-15.5: a weak definition of a function already defined is left out, its body's
// statements with it; one before the function's own is written and replaced
#[test]
fn a_weak_body_after_the_functions_own_writes_no_statement() {
    let after = fte_progs(
        "float x;\nvoid() f = { x = 1; x = 2; };\n__weak void() f = { x = 3; };\n\
         void() g = { f(); };\n",
    );
    assert_eq!(opcodes(&body(&after, "f")), ops(&[StoreF, StoreF, Done]));
    // Statement 0, `f`'s three and `g`'s two.
    assert_eq!(after.statements.len(), 6);
    let before = fte_progs(
        "float x;\n__weak void() f = { x = 3; };\nvoid() f = { x = 1; x = 2; };\n\
         void() g = { f(); };\n",
    );
    // The definition holds the number of its own body's record, the later one.
    let number = usize::try_from(words(&before, global(&before, "f"), 1)[0]).unwrap();
    let start = usize::try_from(before.functions[number].first_statement).unwrap();
    assert_eq!(
        opcodes(&before.statements[start..start + 3]),
        ops(&[StoreF, StoreF, Done])
    );
    assert_eq!(before.statements.len(), 8);
}

// spec FTEF-15.5: a `ret*` local a body set stays the function's to return at its end though a
// body between does not name it, as the pinned FTEQCC returns 1 from `f`
#[test]
fn a_middle_body_keeps_the_returned_local() {
    let out = fte_progs(
        "float g;\nfloat f(float a) { return = 1; };\n\
         __accumulate float f(float a) { g = 2; };\n\
         __accumulate float f(float a) { g = 3; };\n",
    );
    let f = body(&out, "f");
    let set = f
        .iter()
        .find(|s| s.op == u32::from(StoreF.number()))
        .map(|s| s.b)
        .unwrap();
    let ret = &f[f.len() - 2];
    assert_eq!((ret.op, ret.a), (u32::from(Opcode::Return.number()), set));
}

// spec FTE-21.10: an accumulated function's record counts its parameters among its locals, as
// the pinned FTEQCC's record of `g` holds 2 locals, `a` and `b`
#[test]
fn an_accumulated_function_counts_its_parameters() {
    let out = fte_progs(
        "float depth;\nvoid g(float a, float b) { };\n\
         __accumulate void g(float a, float b) { depth = a; };\n",
    );
    let g = out
        .functions
        .iter()
        .find(|f| string(&out, f.s_name) == "g")
        .unwrap();
    assert_eq!(g.locals, 2);
}

// spec FTEF-15.13: an accumulated function is one record, its bodies' statements one after
// another with one `DONE` after the last; a later body names the first's parameters and copies
// none again, as the pinned FTEQCC compiles it
#[test]
fn accumulated_bodies_are_one_function() {
    let params = "entity t, float a, vector b, float c, float d, float e, float h, float i, \
                  float j";
    let out = fte_progs(&format!(
        "float g; entity f({params}) {{ return t; }}; \
         __accumulate entity f({params}) {{ g = j; }};\n"
    ));
    let records = out
        .functions
        .iter()
        .filter(|f| string(&out, f.s_name) == "f")
        .count();
    assert_eq!(records, 1);
    let f = body(&out, "f");
    let (parm8, g) = (global(&out, "$parm8"), global(&out, "g"));
    let j = f[0].b;
    assert_eq!(
        f,
        [
            st(StoreF, parm8, j, 0),
            st(Opcode::Return, f[1].a, 0, 0),
            st(StoreF, j, g, 0),
            st(Done, 0, 0, 0),
        ]
    );
}
