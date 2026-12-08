// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-13 Function definitions: the tests that pin `docs/spec/language.md`, section QC-13.

use qc_progs::Op;
use qc_progs::opcode::Opcode::{Done, State};

use crate::ir::{Effect, Name, StringIndex};
use crate::tests;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::declarations::defs_named;
use crate::tests::fixtures::lowering::{PROGRAM, lowered};
use crate::tests::{body, errors, fte_progs, function, global, immediate, progs, st, string};

// QC-13.7: a body is its statements in order, its closing `DONE` included
#[test]
fn a_body_is_its_statements_in_order() {
    let source = "float a; vector v; void() t = { a = a + 1; v = v * a; a = !a; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    assert_eq!(
        index
            .code(t)
            .statements()
            .iter()
            .map(|statement| statement.op)
            .collect::<Vec<_>>(),
        [Op::AddF, Op::MulVf, Op::NotF, Op::Done]
    );
}

// spec QC-13.6, QC-13.7, QC-14.3, QC-14.4, QC-17.3, QC-17.7, QC-18.3, QC-18.4: a vanilla
// body is generated as `qcc` emits it: its `STATE` first, a field assignment's load turned to
// `ADDRESS` and stored through, a vector field's address keeping the two further words its
// load took, each argument stored with `STORE_V` as it is read, then `CALLn`, an `if`'s jumps,
// a `return` and the closing `DONE`
#[test]
fn a_vanilla_body_is_generated_as_qcc_emits_it() {
    let source = ".vector o; .float fl; entity e; float a; void(float x, vector y) f; \
        void() t = [1, t] { e.o = '1 2 3'; e.fl = a; a = e.fl + 2; f(a, e.o); \
        if (a) a = 1; else a = 2; return a; };";
    let index = Module::vanilla(source);
    let def = |name: &str| index.id(name);
    let body = &index.code(def("t"));
    let generated = body.statements();
    assert_eq!(
        generated.iter().map(|s| s.op).collect::<Vec<_>>(),
        [
            Op::State,
            Op::Address,
            Op::StorepV,
            Op::Address,
            Op::StorepF,
            Op::LoadF,
            Op::AddF,
            Op::StoreF,
            Op::StoreV,
            Op::LoadV,
            Op::StoreV,
            Op::Call2,
            Op::IfnotI,
            Op::StoreF,
            Op::Goto,
            Op::StoreF,
            Op::Return,
            Op::Done,
        ]
    );
    let a = Some(Name::Def(def("a"), 0));
    assert_eq!(generated[0].b, Some(Name::Def(def("t"), 0)));
    assert_eq!(
        (generated[1].a, generated[1].b, generated[1].c),
        (
            Some(Name::Def(def("e"), 0)),
            Some(Name::Def(def("o"), 0)),
            Some(Name::Made(1))
        )
    );
    assert_eq!(generated[2].b, Some(Name::Made(1)));
    assert!(body.effects().contains(&(2, Effect::Temp(2))));
    assert_eq!((generated[4].a, generated[4].b), (a, Some(Name::Made(3))));
    assert_eq!(
        (generated[6].a, generated[7].a, generated[7].b),
        (Some(Name::Made(5)), Some(Name::Made(6)), a)
    );
    assert_eq!(
        (generated[8].a, generated[8].b),
        (a, Some(Name::Parameter(0)))
    );
    assert_eq!(
        (generated[10].a, generated[10].b),
        (Some(Name::Made(9)), Some(Name::Parameter(1)))
    );
    assert_eq!(generated[11].a, Some(Name::Def(def("f"), 0)));
    assert_eq!(
        (generated[12].a, generated[12].b),
        (a, Some(Name::Jump(15)))
    );
    assert_eq!(generated[14].a, Some(Name::Jump(16)));
    assert_eq!(generated[16].a, a);
}

// QC-13.6, FTEF-29.13: the generated body names STATE's think function, a local's initialiser
// store the local, a string literal argument its bytes, and `random`'s call its builtin, its scaling
// `low + (high - low) * value` reading the return global, the store folding into its last step
#[test]
fn a_generated_body_names_states_locals_strings_and_random() {
    let source = "float() random; void(string s) print; void() n; float h; \
        void() t = [1, n] { float l = 0; print(\"\\xff\"); l = random(2, h); };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let body = &index.code(def("t"));
    let generated = body.statements();
    let named = |name| Some(Name::Def(def(name), 0));
    let at = |op| generated.iter().position(|s| s.op == op).unwrap();
    let state = &generated[at(Op::State)];
    assert_eq!(state.b, named("n"));
    let local = &generated[at(Op::StoreF)];
    assert_eq!(local.b, named("l"));
    let string = &generated[at(Op::Call1).wrapping_sub(1)];
    let Some(Name::String(index)) = string.a else {
        panic!("the string is unnamed: {string:?}");
    };
    assert_eq!(body.string(index), Some(&b"\xff"[..]));
    assert_eq!(
        body.string(StringIndex::new(index.get().wrapping_add(9))),
        None
    );
    let call = at(Op::Call0);
    assert_eq!(generated[call].a, named("random"));
    let made = |offset: usize| {
        u32::try_from(call.wrapping_add(offset))
            .ok()
            .map(Name::Made)
    };
    let scaling: Vec<_> = generated[call.wrapping_add(1)..call.wrapping_add(4)]
        .iter()
        .map(|s| (s.op, s.a, s.c))
        .collect();
    assert_eq!(
        scaling,
        [
            (Op::SubF, named("h"), made(1)),
            (Op::MulF, Some(Name::Return), made(2)),
            (Op::AddF, made(2), named("l")),
        ]
    );
}

// spec QC-13.11: the parameters a body uses are named in its defining declaration's type.
#[test]
fn a_body_uses_its_own_parameter_names() {
    let p = progs("float(float x) f;\nfloat(float y) f = { return y; };\n");
    let y = global(&p, "y");
    assert_eq!(body(&p, "f")[0].a, y);
    assert!(defs_named(&p, "x").is_empty());
}

// spec QC-13.11: a parameter of function type, or of a field of one, writes its parameters'
// names from index 0 before its own is written; the body has only as many as its type
#[test]
fn a_function_parameter_writes_over_the_names() {
    let p = progs("float r;\nvoid(float b, void(float q) cb) f = { r = q; };\n");
    assert_eq!(global(&p, "q"), function(&p, "f").parm_start);
    assert!(defs_named(&p, "b").is_empty());
    let e = errors("float r;\nvoid(float b, void(float q) cb) f = { r = b; };\n");
    assert!(e.iter().any(|m| m.contains("Unknown value \"b\"")), "{e:?}");
    let p = progs("float r;\nvoid(float a, .void(float q, float s) fl) f = { r = q; };\n");
    assert_eq!(global(&p, "q"), function(&p, "f").parm_start);
    assert!(defs_named(&p, "s").is_empty());
    let p =
        progs("float r;\nvoid(float x, float y, void(float a, float b) cb) f = { r = a + b; };\n");
    assert_eq!(global(&p, "a"), function(&p, "f").parm_start);
    assert!(defs_named(&p, "x").is_empty() && defs_named(&p, "y").is_empty());
    let p = progs("void(void(float a, float b) cb) f = { cb(1, 2); };\n");
    assert_eq!(global(&p, "cb"), function(&p, "f").parm_start);
    assert!(defs_named(&p, "b").is_empty() && defs_named(&p, "a").is_empty());
}

// spec QC-13.11: FTEQCC names each parameter as it is written
#[test]
fn fteqcc_keeps_each_parameter_name() {
    let p = fte_progs("float r;\nvoid(float b, void(float q) cb) f = { r = b; };\n");
    assert_eq!(global(&p, "b"), function(&p, "f").parm_start);
}

// spec QC-13.3, QC-13.10: `#n` is builtin `n`, `first_statement` `-n`, the literal's float
// value; a builtin makes no parameter or local storage.
#[test]
fn a_builtin_has_a_negative_first_statement() {
    let p = progs("void() o = #7;\nfloat(float a, vector b) q = #8;\nvoid() r = #16777217;\n");
    assert_eq!(function(&p, "o").first_statement, -7);
    let q = function(&p, "q");
    assert_eq!(
        (q.first_statement, q.numparms, q.locals, q.parm_size),
        (-8, 2, 0, [1, 3, 0, 0, 0, 0, 0, 0])
    );
    assert_eq!(q.parm_start, 30, "the next free global");
    assert_eq!(function(&p, "r").first_statement, -16_777_216);
    assert!(defs_named(&p, "a").is_empty());
}

// spec QC-13.9: a function record holds its first statement, parameters, locals, name and
// file; a variadic function's `numparms` is -1.
#[test]
fn a_function_record() {
    let p = progs("void(float p, vector q) f = {};\nvoid(...) g = #1;\n");
    let f = function(&p, "f");
    assert_eq!(f.first_statement, 1);
    assert_eq!((f.numparms, f.parm_size), (2, [1, 3, 0, 0, 0, 0, 0, 0]));
    assert_eq!(string(&p, f.s_name), "f");
    assert_eq!(string(&p, f.s_file), "t.qc");
    assert_eq!(function(&p, "g").numparms, -1);
}

// spec QC-13.5, QC-12.3: a parameter that is an earlier global reuses it; one below the
// previous parameter is "bad parm order".
#[test]
fn parameters_may_reuse_globals() {
    let p = progs("float x;\nvoid(float x) g = { x = 2; };\n");
    let x = global(&p, "x");
    assert_eq!(body(&p, "g")[0].b, x);
    assert_eq!(defs_named(&p, "x").len(), 1);
    assert_eq!(
        tests::errors("float b;\nvoid(float a, float b) f = {};\n"),
        ["bad parm order"]
    );
}

// spec QC-13.6: the state header is the body's first statement.
#[test]
fn a_state_header_lowers_to_the_first_statement() {
    let bodies = lowered(PROGRAM);
    let (_, body) = bodies.iter().find(|(name, _)| name == "t").unwrap();
    assert_eq!(body.statements()[0].op, qc_progs::Op::State);
}

// spec QC-13.1, QC-13.7: an empty body is allowed and is a `DONE`; every body ends with one.
#[test]
fn a_body_ends_with_done() {
    let p = progs("void() f = {};\nfloat a;\nvoid() g = { { a = 1; } };\n");
    assert_eq!(body(&p, "f"), [st(Done, 0, 0, 0)]);
    let g = body(&p, "g");
    assert_eq!(g.last(), Some(&st(Done, 0, 0, 0)));
    assert_eq!(g.len(), 2);
}

// spec QC-13.6, QC-22.1: a state function's first statement is `STATE frame, next`, the frame a
// shared literal and the next function a global `void()`.
#[test]
fn a_state_header_is_the_first_statement() {
    let p = progs("void() th2;\n$frame s1 s2\nvoid() th1 = [$s2, th2] { };\nvoid() th2 = {};\n");
    let frame = immediate(&p, 1.0);
    let th2 = global(&p, "th2");
    assert_eq!(
        body(&p, "th1"),
        [st(State, frame, th2, 0), st(Done, 0, 0, 0)]
    );
}

// spec QC-13.6, QC-12.6: a next function not yet declared is declared at the header, a global
// after the function's parameters.
#[test]
fn a_new_next_function_is_declared_at_the_header() {
    let p = progs("$frame s1\nvoid(float x) th1 = [$s1, th3] { };\nvoid() th3 = {};\n");
    let (x, th3) = (global(&p, "x"), global(&p, "th3"));
    assert_eq!(th3, x + 2, "x, then the frame's literal 0, then th3");
    let zero = immediate(&p, 0.0);
    assert_eq!(body(&p, "th1")[0], st(State, zero, th3, 0));
}
