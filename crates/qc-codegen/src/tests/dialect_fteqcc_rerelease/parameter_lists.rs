// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-18 Parameter lists: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-18.

use qc_progs::Op;
use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{
    AddF, Call1, Call2, DivF, Done, Goto, IfNot, MulF, Return, StoreF, StoreV, SubF,
};

use crate::ir::{Name, StatementIndex};
use crate::tests;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{names_in, names_of, opcodes, ops};
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{body, compile_fteqcc, fte_progs, global, immediate, st, string};

// FTE-18.13, FTEF-29.13: a call's value a later call copied out of the return global is
// named by its copy where an argument store reads it; a postfix's value and its step read the
// copy of the old value, and an element at a constant index is stored to its own word
#[test]
fn a_generated_body_names_copies_of_values() {
    let source = "float(float x) f; float(float a, float b) g; float k; float r[3]; \
        void() t = { k = g(f(1), f(2)); k = (k--) > 0; r[2] = k; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let generated = index.code(def("t")).statements();
    let made = |at: usize| u32::try_from(at).ok().map(Name::Made);
    let copy = generated
        .iter()
        .position(|s| s.op == Op::StoreF && s.a == Some(Name::Return))
        .unwrap();
    assert_eq!(generated[copy].b, made(copy));
    let first = generated
        .iter()
        .position(|s| s.b == Some(Name::Parameter(0)) && s.a == made(copy));
    assert!(first.is_some(), "the copy is stored to g's first parameter");
    let old = generated
        .iter()
        .position(|s| s.op == Op::StoreF && s.a == Some(Name::Def(def("k"), 0)))
        .unwrap();
    assert_eq!(generated[old].b, made(old));
    let step = &generated[old.wrapping_add(1)];
    assert_eq!((step.op, step.a), (Op::AddF, made(old)));
    let test = generated.iter().find(|s| s.op == Op::GtF).unwrap();
    assert_eq!(test.a, made(old));
    let element = generated.iter().rev().find(|s| s.op == Op::StoreF).unwrap();
    assert_eq!(element.b, Some(Name::Def(def("r"), 2)));
}

// FTE-18.6: a variadic function's body starts, before its `STATE`, with `STORE_V` of each of
// the 24 parameter slots after its named ones to the element of its `__va_list`
#[test]
fn a_generated_variadic_body_starts_with_its_va_list() {
    let source = "void() n; void(float a, ...) t = [1, n] { };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let generated = index.code(t).statements();
    let stores: Vec<_> = generated
        .iter()
        .take_while(|s| s.op == Op::StoreV)
        .map(|s| (s.a, s.b))
        .collect();
    assert_eq!(stores.len(), 24);
    assert_eq!(
        stores.first(),
        Some(&(Some(Name::Parameter(1)), Some(Name::VaList(0))))
    );
    assert_eq!(
        stores.last(),
        Some(&(Some(Name::Parameter(24)), Some(Name::VaList(69))))
    );
    assert_eq!(generated[24].op, Op::State);
}

// FTE-18.7: a parameter after the arguments that takes its default is stored its default
// before the call, which counts it
#[test]
fn a_generated_call_stores_its_defaults() {
    let source = "float(float a, string b = \"x\") f; void() t = { f(1); };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let statements: Vec<_> = index
        .code(t)
        .statements()
        .iter()
        .map(|s| (s.op, s.a, s.b))
        .collect();
    assert_eq!(
        statements[1],
        (Op::StoreF, Some(Name::Default(1)), Some(Name::Parameter(1)))
    );
    assert_eq!(statements[2].0, Op::Call2);
}

// FTE-18.10: a bare `return` of a function that returns a value returns the `ret*` local,
// which the body returns once more before its `DONE`; the body's locals are listed where they
// are declared, and each statement says which operands it uses and how many words it makes
#[test]
fn a_generated_body_lists_its_locals_and_returns_its_ret_local() {
    let source =
        "float k; float() t = { local float a; a = k * 2; if (a) return; local vector v; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let body = &index.code(def("t"));
    let generated = body.statements();
    let ops: Vec<_> = generated.iter().map(|s| (s.op, s.a)).collect();
    let ret = Some(Name::RetLocal);
    assert_eq!(
        &ops[2..],
        [(Op::Return, ret), (Op::Return, ret), (Op::Done, None)]
    );
    let locals: Vec<_> = index.locals(body).iter().map(|&(at, _)| at).collect();
    assert_eq!(locals, [0, 3]);
    assert_eq!(generated[0].uses(), [true, true, true]);
    assert_eq!(
        generated[0].made_words(StatementIndex::new(0)),
        None,
        "the product folds into a"
    );
    assert_eq!(generated[1].uses(), [true, true, false]);
    assert_eq!(generated[2].uses(), [false; 3]);
}

// FTE-18.13: an assignment of a call's value whose value is read is still the call's value
// in the return global, which a jump copies before it tests the copy
#[test]
fn a_generated_assignment_of_a_call_stays_its_value() {
    let source = "string() f; string s; void() t = { while ((s = f())) s = \"\"; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let statements: Vec<_> = index
        .code(t)
        .statements()
        .iter()
        .map(|s| (s.op, s.a, s.b))
        .collect();
    assert_eq!(
        statements[2],
        (Op::StoreF, Some(Name::Return), Some(Name::Made(2)))
    );
    assert_eq!(statements[3].0, Op::IfnotI);
    assert_eq!(statements[3].1, Some(Name::Made(2)));
}

// spec FTE-18.13: under `qccx` the call `^[f(), h(2)]` discards is freed, so the call after it
// copies no return
#[test]
fn qccx_frees_a_discarded_calls_return() {
    let out = fte_progs(
        "#pragma flag enable qccx\nentity e; float() f = { return 1; };\n\
         float(float a) h = { return a; };\nvoid() main = { local vector x; x = e^[f(), h(2)]; };\n",
    );
    use qc_progs::Op::{Call0, Call1, Done, LoadV, StoreF};
    let op = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let ops: Vec<u32> = body(&out, "main").iter().map(|s| s.op).collect();
    // Read from the pinned FTEQCC's progs of the same source.
    assert_eq!(ops, [op(Call0), op(StoreF), op(Call1), op(LoadV), op(Done)]);
}

// spec FTE-18.4: a call's value is copied out of the return global before a later argument's
// call, after that call's own argument stores, so neither call overwrites the other's slot
// spec FTE-18.9: a one-word argument is stored to its slot by STORE_F
// spec FTE-18.13: the copy is made where the later call clobbers the return global
#[test]
fn a_call_in_an_argument_is_copied_before_the_next() {
    let p = fte_progs(
        "float(float x) g = { return x; };\nvoid(float x, float y) f = {};\n\
         void() t = { f(g(1), g(2)); };\n",
    );
    let g = global(&p, "g");
    let (one, two) = (immediate(&p, 1.0), immediate(&p, 2.0));
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[
            StoreF, Call1, StoreF, StoreF, Call1, StoreF, StoreF, Call2, Done
        ])
    );
    assert_eq!(t[0], st(StoreF, one, 4, 0));
    assert_eq!(t[1], st(Call1, g, 0, 0));
    assert_eq!(
        t[2],
        st(StoreF, two, 4, 0),
        "the second call's argument first"
    );
    let copy = t[3].b;
    assert_eq!(
        t[3],
        st(StoreF, 1, copy, 0),
        "then the first call's value is copied"
    );
    assert_eq!(t[5], st(StoreF, copy, 4, 0));
    assert_eq!(t[6], st(StoreF, 1, 7, 0));
}

// spec FTE-18.4: the first argument of a precache builtin is recorded under FTEQCC too
#[test]
fn an_fteqcc_precache_is_recorded() {
    let compiled = compile_fteqcc(
        "void(string s) precache_model = #20;\nvoid() t = { precache_model(\"progs/a.mdl\"); };\n",
    )
    .unwrap();
    assert_eq!(compiled.precaches.models.len(), 1);
}

// spec FTE-18.5: a call's value as a left operand is copied out of the return global before the
// right operand's call, so `f() + g()` adds the two calls' values; under id's qcc the second
// call's value is added to itself (QC-18.6)
#[test]
fn a_calls_value_as_a_left_operand_survives_the_next_call() {
    let source = "float() f = #1;\nfloat() g = #2;\nfloat x;\nvoid() t = { x = f() + g(); };\n";
    let p = fte_progs(source);
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[Opcode::Call0, Opcode::StoreF, Opcode::Call0, AddF, Done])
    );
    assert_eq!(t[1].a, 1, "the copy reads the return global");
    assert_eq!(t[3].a, t[1].b, "the sum reads the copy");
    assert_eq!(t[3].b, 1, "and the second call's value");
    assert_eq!(t[3].c, global(&p, "x"), "and writes x (FTEF-29.13)");
    let vanilla = tests::progs(source);
    let v = body(&vanilla, "t");
    assert_eq!(opcodes(&v)[..3], ops(&[Opcode::Call0, Opcode::Call0, AddF]));
    assert_eq!(
        (v[2].a, v[2].b),
        (1, 1),
        "qcc adds the return global to itself"
    );
}

// spec FTE-18.6: a variadic function first copies the slots after its named parameters into a
// static `__va_list` of 24 vectors, a slot past the eighth from its `$parmN` global
#[test]
fn a_variadic_function_copies_its_slots_to_va_list() {
    let p = fte_progs("float(float a, ...) f = { return a; };\n");
    let s = body(&p, "f");
    let list = global(&p, "__va_list");
    for (i, statement) in (0_i32..).zip(&s[..7]) {
        assert_eq!(*statement, st(StoreV, 7 + 3 * i, list + 3 * i, 0));
    }
    assert_eq!(s[7], st(StoreV, global(&p, "$parm8"), list + 21, 0));
    assert_eq!(s[23], st(StoreV, global(&p, "$parm24"), list + 69, 0));
    assert_eq!(s[24].op, u32::from(Return.number()));
    let elements = p
        .global_defs
        .iter()
        .filter(|d| string(&p, d.s_name).starts_with("__va_list["))
        .count();
    assert_eq!(elements, 24);
}

// spec FTE-18.7: a call passes a parameter's default for an empty slot and for each trailing
// parameter with one that is not optional
#[test]
fn a_call_passes_its_parameters_defaults() {
    let p = fte_progs(
        "float x;\nfloat(float a, float b = 7, float c = 9) f = { return a; };\n\
         void() t = { x = f(1); x = f(1, , 2); };\n",
    );
    let t = body(&p, "t");
    let (one, two, seven, nine) = (
        immediate(&p, 1.0),
        immediate(&p, 2.0),
        immediate(&p, 7.0),
        immediate(&p, 9.0),
    );
    assert_eq!(t[0], st(StoreF, one, 4, 0));
    assert_eq!(t[1], st(StoreF, seven, 7, 0));
    assert_eq!(t[2], st(StoreF, nine, 10, 0));
    assert_eq!(t[3].op, u32::from(Opcode::Call3.number()));
    assert_eq!(t[6], st(StoreF, seven, 7, 0));
    assert_eq!(t[7], st(StoreF, two, 10, 0));
}

// spec FTE-18.7: a default that is a cast within its basic type passes its operand's value
#[test]
fn a_cast_default_passes_its_operand() {
    let p = fte_progs(
        "float(...) yes = { return 1; };\n\
         void(float(entity e) p = (float(entity e))yes) f = {};\nvoid() t = { f(); };\n",
    );
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, global(&p, "yes"), 4, 0));
}

// spec FTE-18.8: with autoprototyping a default naming a function is no default, so the call
// passes nothing for it, and a literal or a field default is still passed
#[test]
fn autoprototyping_drops_a_named_default() {
    let p = fte_progs(
        "#pragma autoproto\nfloat(entity e) yes = { return 1; };\n.string target;\n\
         void(float a = 5, .string s = target, float(entity e) p = yes) f = {};\n\
         void() t = { f(); };\n",
    );
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, immediate(&p, 5.0), 4, 0));
    assert_eq!(t[1], st(StoreF, global(&p, "target"), 7, 0));
    assert_eq!(t[2].op, u32::from(Opcode::Call2.number()));
}

// spec FTE-18.10: a bare return in a function that returns a value returns its `ret*` local,
// the same one each time, the body ends with one more RETURN of it before DONE, and in a void
// function a bare return returns 0
#[test]
fn a_bare_return_returns_the_ret_local() {
    let p =
        fte_progs("float x;\nfloat() f = { if (x) return; return; };\nvoid() g = { return; };\n");
    let ret = global(&p, "ret*");
    let f = body(&p, "f");
    let returns: Vec<i32> = f
        .iter()
        .filter(|s| s.op == u32::from(Return.number()))
        .map(|s| s.a)
        .collect();
    assert_eq!(returns, [ret, ret, ret]);
    assert_eq!(opcodes(&f), ops(&[IfNot, Return, Return, Return, Done]));
    assert_eq!(body(&p, "g")[0], st(Return, 0, 0, 0));
}

/// Functions of each type, and what takes their values.
const CALLS: &str = "typedef struct { float a; float b; } two_t;\n\
    float i, x; vector v; __int64 k; __uint64 u; two_t w; float arr[4];\n\
    float() one = #1; vector() vec = #2; __int64() big = #3; __uint64() ubig = #4;\n\
    two_t() pair = #5; void(float a, float b) take = #6;\n\
    void(two_t a, two_t b, two_t c) pairs = #7; void(__int64 a, __int64 b) bigs = #8;\n";

/// The statements of each body of `bodies` among [`CALLS`] for `target`, by their opcodes.
fn check_bodies(target: &str, bodies: &[(&str, &[&str])]) {
    for &(text, expected) in bodies {
        let p = fte_progs(&format!(
            "#pragma target {target}\n{CALLS}void() t = {{ {text} }};\n"
        ));
        assert_eq!(names_in(&p, "t"), expected, "{text} for {target}");
    }
}

// spec FTE-18.13: a call's value an operator read word by word is copied by the next statement,
// whichever operand it is, and nothing is copied when neither is one
// spec FTEF-27.20: so is one stored as two words where the target lacks `OP_STORE_I64`
// The statements are read from the pinned FTEQCC's progs of the same sources.
#[test]
fn a_call_value_read_in_words_is_copied_by_the_next_statement() {
    let and = ["BITAND"; 3];
    let cross = ["MUL_F", "MUL_F", "SUB_F"].repeat(3);
    let of = |parts: &[&[&'static str]]| parts.concat();
    for target in ["id", "fte_5768"] {
        let read = |words: &[&'static str]| {
            of(&[
                &["CALL0"],
                words,
                &["STORE_V", "STORE_V", "CALL0", "STORE_F"],
            ])
        };
        let own = |words: &[&'static str]| {
            of(&[
                &["CALL0", "STORE_F"],
                words,
                &["STORE_V", "CALL0", "STORE_F"],
            ])
        };
        check_bodies(
            target,
            &[
                ("v = vec() & v; x = one();", &read(&and)),
                ("v = v & vec(); x = one();", &read(&and)),
                ("x = one(); v = v & v; x = one();", &own(&and)),
                ("v = vec() >< v; x = one();", &read(&cross)),
                ("v = v >< vec(); x = one();", &read(&cross)),
                ("x = one(); v = v >< v; x = one();", &own(&cross)),
            ],
        );
    }
    let split = of(&[&["CALL0"], &["STORE_FLD"; 4], &["CALL0", "STORE_F"]]);
    check_bodies(
        "id",
        &[
            ("k = big(); x = one();", &split),
            ("u = ubig(); x = one();", &split),
            (
                "big(); k = k; x = one();",
                &["CALL0", "STORE_FLD", "STORE_FLD", "CALL0", "STORE_F"],
            ),
            (
                "w = pair(); x = one();",
                &["CALL0", "STORE_F", "STORE_F", "CALL0", "STORE_F"],
            ),
        ],
    );
    let whole = ["CALL0", "STORE_I64", "CALL0", "STORE_F"];
    check_bodies(
        "fte_5768",
        &[
            ("k = big(); x = one();", &whole),
            ("u = ubig(); x = one();", &whole),
            ("w = pair(); x = one();", &whole),
        ],
    );
}

// spec FTE-18.5: a 64-bit value is copied by `OP_STORE_I64` where the target has it, and a
// struct's copy, one word of it, has a temporary of all its words
// The statements are read from the pinned FTEQCC's progs of the same sources.
#[test]
fn a_call_value_is_copied_to_a_temporary_of_its_words() {
    check_bodies(
        "fte_5768",
        &[
            (
                "bigs(big(), big());",
                &["CALL0", "STORE_I64", "CALL0", "CALL2H"],
            ),
            (
                "bigs(k = big(), big());",
                &["CALL0", "STORE_I64", "STORE_I64", "CALL0", "CALL2H"],
            ),
        ],
    );
    let p = fte_progs(&format!(
        "#pragma target id\n{CALLS}void() t = {{ pairs(pair(), pair(), pair()); }};\n"
    ));
    assert_eq!(
        names_in(&p, "t"),
        [
            "CALL0", "STORE_F", "CALL0", "STORE_F", "CALL0", "STORE_V", "STORE_V", "STORE_V",
            "CALL3"
        ]
    );
    let t = body(&p, "t");
    assert_eq!(
        t[3].b,
        t[1].b + 2,
        "the second copy is after the first's two words"
    );
}

// spec FTE-18.13: an assignment's value that is no call's is read where it is
// The statements are read from the pinned FTEQCC's progs of the same source.
#[test]
fn an_assignments_own_value_is_not_copied() {
    check_bodies(
        "id",
        &[(
            "one(); pairs(w = w, pair(), pair());",
            &[
                "CALL0", "STORE_F", "STORE_F", "CALL0", "STORE_F", "CALL0", "STORE_V", "STORE_V",
                "STORE_V", "CALL3",
            ],
        )],
    );
}

// spec FTE-18.13: the value stored to an array's element is copied before its setter is called,
// and an index that is still a call's value is read where it is
// The statements are read from the pinned FTEQCC's progs of the same sources.
#[test]
fn a_call_value_an_arrays_setter_takes_is_copied_first() {
    check_bodies(
        "id",
        &[
            ("arr[one()] = x;", &["CALL0", "STORE_F", "STORE_F", "CALL2"]),
            (
                "arr[one()] = one();",
                &[
                    "CALL0", "STORE_F", "CALL0", "STORE_F", "STORE_F", "STORE_F", "CALL2",
                ],
            ),
            (
                "take(arr[one()] = one(), one());",
                &[
                    "CALL0", "STORE_F", "CALL0", "STORE_F", "STORE_F", "STORE_F", "CALL2", "CALL0",
                    "STORE_F", "STORE_F", "CALL2",
                ],
            ),
        ],
    );
    check_bodies(
        "h2",
        &[
            ("arr[one()] = x;", &["CALL0", "CALL2"]),
            (
                "x = arr[one()] = x; one();",
                &["CALL0", "CALL2", "STORE_F", "CALL0"],
            ),
        ],
    );
}

// spec FTE-18.13: a field argument's entity that is a call's value stays referenced until
// the field is loaded, so a later call's clobber copies it first, for a store through it too
#[test]
fn a_field_references_entity_is_copied_before_a_later_call() {
    let p = fte_progs(
        ".vector origin; entity() spawn = #14; float() bar = #5; vector() barv = #6;\n\
         void(vector a, float b) foo = #7;\n\
         void() t = { foo(spawn().origin, bar()); spawn().origin = barv(); };\n",
    );
    let (spawn, bar, barv, foo) = (
        global(&p, "spawn"),
        global(&p, "bar"),
        global(&p, "barv"),
        global(&p, "foo"),
    );
    let origin = global(&p, "origin");
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Opcode::Call0, spawn, 0, 0),
            st(StoreF, 1, t[1].b, 0),
            st(Opcode::Call0, bar, 0, 0),
            st(Opcode::LoadV, t[1].b, origin, 4),
            st(StoreF, 1, 7, 0),
            st(Call2, foo, 0, 0),
            st(Opcode::Call0, spawn, 0, 0),
            st(StoreF, 1, t[7].b, 0),
            st(Opcode::Call0, barv, 0, 0),
            st(Opcode::Address, t[7].b, origin, t[9].c),
            st(Opcode::StorepV, 1, t[9].c, 0),
            st(Done, 0, 0, 0)
        ]
    );
    assert_ne!(t[1].b, 1);
}

// spec FTE-18.11: an argument that is a field reference is loaded straight into its parameter
// slot, LOAD_V for three words and LOAD_F for one, after every argument's own statements and
// before any argument is stored
#[test]
fn a_field_argument_is_loaded_into_its_slot() {
    let p = fte_progs(
        ".vector v; .float f; .entity owner; entity e;\n\
         void(entity a, vector b) so = {};\nvoid(float a, float b) ff = {};\n\
         void() t = { so(e, e.owner.v); ff(e.f, e.v.y); };\n",
    );
    let e = global(&p, "e");
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Opcode::LoadEnt, e, global(&p, "owner"), t[0].c),
            st(Opcode::LoadV, t[0].c, global(&p, "v"), 7),
            st(StoreF, e, 4, 0),
            st(Call2, global(&p, "so"), 0, 0),
            st(Opcode::LoadF, e, global(&p, "f"), 4),
            st(Opcode::LoadF, e, global(&p, "v_y"), 7),
            st(Call2, global(&p, "ff"), 0, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-18.11: a field a variable selects, `e.(f)`, is a field reference too, loaded straight
// into its slot (the pinned FTEQCC gives these statements)
#[test]
fn a_selected_field_argument_is_loaded_into_its_slot() {
    let p = fte_progs(
        "entity e;\nfloat(float a, float b) r = #3;\nfloat x;\n\
         void(.float f) t = { x = r(e.(f), e.(f)); };\n",
    );
    let (e, r) = (global(&p, "e"), global(&p, "r"));
    let t = body(&p, "t");
    let f = t[0].b;
    assert_eq!(
        t,
        [
            st(Opcode::LoadF, e, f, 4),
            st(Opcode::LoadF, e, f, 7),
            st(Call2, r, 0, 0),
            st(StoreF, 1, global(&p, "x"), 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-18.12: a store of the temporary the statement before made writes that statement to
// the target instead: a parameter slot, a local vector's component, a `?:`'s temporary; not
// when another statement came between, nor for an element at a constant index
#[test]
fn a_store_of_the_statement_befores_temporary_folds_into_it() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat x, y; vector v; float arr[12];\n\
         void(float a, float b) foo = {};\n\
         void() t = { foo(x - 1, x); foo(x, x - 1); v_z = x * -1; y = x ? x / 2 : y;\n\
         v = [x, x + 1, x]; y = arr[9]; };\n",
    );
    let (x, y, v, foo) = (
        global(&p, "x"),
        global(&p, "y"),
        global(&p, "v"),
        global(&p, "foo"),
    );
    let one = immediate(&p, 1.0);
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(SubF, x, one, 4),
            st(StoreF, x, 7, 0),
            st(Call2, foo, 0, 0),
            st(SubF, x, one, t[3].c),
            st(StoreF, x, 4, 0),
            st(StoreF, t[3].c, 7, 0),
            st(Call2, foo, 0, 0),
            st(MulF, x, immediate(&p, -1.0), v + 2),
            st(IfNot, x, 3, 0),
            st(DivF, x, immediate(&p, 2.0), t[9].c),
            st(Goto, 2, 0, 0),
            st(StoreF, y, t[9].c, 0),
            st(StoreF, t[9].c, y, 0),
            st(AddF, x, one, t[13].c),
            st(StoreF, x, t[14].b, 0),
            st(StoreF, t[13].c, t[14].b + 1, 0),
            st(StoreF, x, t[14].b + 2, 0),
            st(StoreV, t[14].b, v, 0),
            st(StoreF, global(&p, "arr") + 9, y, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-18.12, QC-21.5: a vector constructor stores each component to its word of a vector
// temporary, the first folded into the statement that made it when that is the last one, and a
// component left out is the float 0
#[test]
fn a_vector_constructor_folds_its_first_word() {
    let p = fte_progs("float a, b;\nvector() t = { return [a * b, b]; };\n");
    let t = body(&p, "t");
    let (a, b) = (global(&p, "a"), global(&p, "b"));
    let v = t[0].c;
    assert_eq!(
        t,
        [
            st(MulF, a, b, v),
            st(StoreF, b, v + 1, 0),
            st(StoreF, immediate(&p, 0.0), v + 2, 0),
            st(Return, v, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-18.7: a call stops before an `optional` parameter though it has a default, and
// passes the defaults before it, as the pinned FTEQCC's program does
#[test]
fn an_optional_parameter_s_default_is_not_passed() {
    let p = fte_progs(
        "#pragma target fte\n\
         float(vector position, string pic, vector size, vector rgb='1 1 1', float alpha=1, \
         optional float drawflag=7) drawpic = #322;\n\
         void() f = {\n\
         \tdrawpic('1 2 3', \"a\", '4 5 6', '7 8 9', 2);\n\
         \tdrawpic('1 2 3', \"a\", '4 5 6');\n\
         };\n",
    );
    let ops: Vec<u32> = body(&p, "f").iter().map(|s| s.op).collect();
    // STORE_V, STORE_V, STORE_F and the call by operands, twice: nothing stored for drawflag.
    assert_eq!(ops, [32, 32, 31, 109, 32, 32, 31, 109, 0]);
    let stored: Vec<i32> = body(&p, "f").iter().map(|s| s.b).collect();
    assert_eq!(stored.get(..3), Some(&[10, 13, 16][..]));
    assert_eq!(stored.get(4..7), Some(&[10, 13, 16][..]));
}

// spec FTE-18.13: a call's value a vector constructor's store or `OP_RAND*` read is out of the
// return global, so the call after it copies nothing
#[test]
fn a_calls_value_read_by_a_store_is_not_copied_again() {
    let head = "#pragma target fte\nfloat() random = #7;\nfloat(float a) one = #5;\n\
                void(vector a) setsize = #2;\nvoid(float a, float b) two = #3;\nfloat x, y;\n";
    let of = |body: &str| names_of(&format!("{head}void() f = {{ {body} }};\n"));
    assert_eq!(
        of("setsize([one(x), 16]);"),
        ["CALL1H", "STORE_F", "STORE_F", "STORE_F", "CALL1H"]
    );
    assert_eq!(
        of("two(x, random(0, one(y)));"),
        ["CALL1H", "RAND2", "CALL2H"]
    );
}

// spec FTE-18.9: an argument to a `__variant` parameter, or a field of one, is stored by its
// three words, `STORE_V`, whatever its own type (FTEQCC's output, `#pragma target standard`).
#[test]
fn an_argument_to_a_variant_parameter_is_stored_by_three_words() {
    let p = fte_progs(
        "#pragma target standard\nvoid(__variant a) f = #1; .__variant vf;\n\
         void(.__variant a) h = #2; float g;\nvoid() t = { f(g); f(1); h(vf); };\n",
    );
    // OFS_PARM0.
    let parm0 = 4;
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreV, global(&p, "g"), parm0, 0),
            st(Call1, global(&p, "f"), 0, 0),
            st(StoreV, immediate(&p, 1.0), parm0, 0),
            st(Call1, global(&p, "f"), 0, 0),
            st(StoreV, global(&p, "vf"), parm0, 0),
            st(Call1, global(&p, "h"), 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-18.7: a parameter after a struct in pieces takes its default in the slot after the
// struct's, whether it is left empty or not written.
// spec FTEF-32.25: the struct takes a slot for each three of its words.
#[test]
fn defaults_after_wide_arguments_lower() {
    let source = "typedef struct { float a, b, c, d, e; } s5; s5 x;\n\
         void(float g, s5 a, float h = 7) f2 = {}; void(s5 a, float h = 2, float i = 3) f8 = {};\n\
         var void(s5 a, float h = 5) g;\n\
         void() t1 = { f2(1, x); }; void() t2 = { f2(1, x, ); }; void() t3 = { f8(x); };\n\
         void() t4 = { f8(x, , 4); }; void() t5 = { g(x); };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 7, "{pragma}: {report:?}");
        assert!(report.gaps.is_empty(), "{pragma}: {report:?}");
    }
}

// spec FTE-18.6: a call counts at most the engine's eight slots, its arguments past them stored to
// their `$parmN` globals, so one of all of them settles the defaults after its arguments only
// when none is left or every one left fits; a call whose defaults it cannot settle is not
// lowered.
#[test]
fn calls_past_the_engine_slots_lower() {
    let source = "typedef struct { float a, b, c, d, e; } s5; s5 x;\n\
         void(float a, float b, float c, float d, float e, float f, float g, s5 s) w = {};\n\
         void(float a, float b, float c, float d, float e, float f, s5 s, float h = 9) v = {};\n\
         void(float a, float b, float c, float d, float e, float f, float g, float h = 9) u = {};\n\
         void(float a, float b, float c, float d, float e, float f, float g, float h = 9, \
         float i = 8) y = {};\n\
         void() tw = { w(1, 2, 3, 4, 5, 6, 7, x); }; void() tu = { u(1, 2, 3, 4, 5, 6, 7); };\n\
         void() tv = { v(1, 2, 3, 4, 5, 6, x); }; void() ty = { y(1, 2, 3, 4, 5, 6, 7); };\n\
         void(float a, float b, float c, float d, float e, float f, float g, float h, s5 s) w9 \
         = {};\n\
         void(float a, float b, float c, float d, float e, float f, float g, float h, float i, \
         float j = 3) n = {};\n\
         void() tw9 = { w9(1, 2, 3, 4, 5, 6, 7, 8, x); };\n\
         void() tn = { n(1, 2, 3, 4, 5, 6, 7, 8, 9, 10); };\n\
         void() tn9 = { n(1, 2, 3, 4, 5, 6, 7, 8, 9); };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 10, "{pragma}: {report:?}");
        let mut gaps: Vec<&str> = report.gaps.values().flatten().map(String::as_str).collect();
        gaps.sort_unstable();
        assert_eq!(gaps, ["tn9", "tv", "ty"], "{pragma}: {report:?}");
    }
}

// spec FTE-18.6: a variadic function first stores each parameter slot after its named ones to
// its element of the function's `__va_list`.
#[test]
fn variadic_prologues_lower() {
    let source = "float g;\n\
         void(float a, ...) tv = { g = a; };\n\
         void(...) tn = { g = 1; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 2, "{pragma}: {report:?}");
    }
}

// spec FTE-18.13: a call's value an update reads is copied out before the next call; one an
// argument reads, whole or a word of it, into its slot is not, and a copy's first word is the
// copy.
#[test]
fn call_values_read_by_updates_and_arguments_lower() {
    let report = fteqcc_report(
        b"vector(vector a, float b) f = { return a; };\nfloat(float a) h = { return a; };\n\
          vector va[4]; vector v; float g, k;\n\
          void() t = { va[k] += f(v, h(g)); v = f(v, (f(v, g)).y); \
          if ((f(v, g)).x) g = 1; g = (f(v, g)).x + h(g); };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (3, 0), "{report:?}");
}
