// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-32 Calls: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-32.

use qc_diag::Code;
use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{
    AddF, BitAnd, Call1, Call2, DivF, Done, MulF, StoreF, StoreS, StoreV, SubF,
};
use qc_progs::{ProgsFile, Statement};

use crate::CompileError;
use crate::tests::fixtures::fteqcc::{
    CLASS_HEADER, FIELD_FORMS, HEXEN2_ARRAYS, STRUCT_FIELDS, global_words, menu_progs, names_in,
    names_of, numbers, opcodes, ops, statement_names, string_word,
};
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{
    body, compile_fteqcc, fte_progs, function, global, immediate, immediate_int, immediate_string,
    st, string, words,
};

// spec FTEF-32.4: a local's initialiser is a store each time the function runs
#[test]
fn a_local_initialiser_is_a_store() {
    let p = fte_progs("void() t = { local float a = 2; };\n");
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, immediate(&p, 2.0), global(&p, "a"), 0));
}

// spec FTEF-32.31: an argument past the last parameter is stored and counted as any other, and
// fewer arguments leave the rest
// spec FTE-18.4: every argument is read before any is stored to its slot
#[test]
fn extra_arguments_are_passed() {
    let p = fte_progs("void(float x) f = {};\nfloat a;\nvoid() t = { f(a, a + 1); f(); };\n");
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[AddF, StoreF, StoreF, Opcode::Call2, Opcode::Call0, Done])
    );
    assert_eq!(t[1], st(StoreF, global(&p, "a"), 4, 0));
    assert_eq!(t[2], st(StoreF, t[0].c, 7, 0));
}

// spec FTEF-32.16: a body's static locals and initialised constant ones take storage before its
// parameters, outside the locals its record names; its other locals are among them
#[test]
fn static_and_constant_locals_are_outside_the_record() {
    let source = "void(float d) f = { const string tab[] = {\"a\", \"b\"}; static float s; \
                  local float x; const float c; x = d + s + c; };\n";
    let p = fte_progs(source);
    let f = function(&p, "f");
    let range = f.parm_start..f.parm_start + f.locals;
    for name in ["tab[0]", "tab[1]", "s"] {
        let at = global(&p, name);
        assert!(!range.contains(&at), "{name} at {at} in {range:?}");
        assert!(at < f.parm_start, "{name}");
    }
    for name in ["d", "x", "c"] {
        assert!(range.contains(&global(&p, name)), "{name}");
    }
}

// spec FTEF-32.24: an out argument that is an element at a constant index is stored back from
// its parameter's slot after the call, as FTEQCC writes it
#[test]
fn an_out_element_is_stored_back_from_its_slot() {
    let p = compile_fteqcc(
        "#pragma target fte_5768\nfloat a[3];\nvoid(__out float b) f = #1;\n\
         void() t = { f(a[1]); };\n",
    )
    .unwrap()
    .progs;
    let t = body(&p, "t");
    // `OFS_PARM0`, the first parameter's slot.
    let parm0 = 4;
    assert_eq!(t[1], st(StoreF, parm0, global(&p, "a") + 1, 0));
}

// spec FTEF-32.13: a constant local's aggregate initialiser is its value at compile time, with
// no statement
#[test]
fn a_constant_locals_aggregate_is_its_value() {
    let p = fte_progs("float x;\nvoid() t = { const float tab[] = { 4, 5 }; x = tab[1]; };\n");
    let tab = global(&p, "tab");
    assert_eq!(words(&p, tab, 2), [4.0_f32, 5.0].map(f32::to_bits));
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, tab + 1, global(&p, "x"), 0));
}

// spec FTEF-32.32: in a body a call of a constant FTEQCC folds by its name makes no call
#[test]
fn a_folded_builtin_call_makes_no_call() {
    let p = fte_progs(
        "float(float f) floor = #1;\nfloat(float f) sqrt = #2;\nfloat x;\n\
         void() t = { x = floor(2.5); x = sqrt(x); };\n",
    );
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, immediate(&p, 2.0), global(&p, "x"), 0));
    assert_eq!(t[1], st(StoreF, global(&p, "x"), 4, 0));
}

// spec FTEF-32.15: a local array's braced initialiser stores each element in turn, a value an
// operator made folded into its element, and a string element by STORE_S
#[test]
fn a_local_arrays_initialiser_stores_each_element() {
    let p = fte_progs(concat!(
        "entity self;\n.float f;\nfloat Q = 4;\n",
        "void() t = { float a[3] = { Q, 2, self.f }; string s[2] = { \"x\", \"y\" }; };\n",
    ));
    let t = body(&p, "t");
    let a = global(&p, "a");
    let s = global(&p, "s");
    assert_eq!(
        t,
        [
            st(StoreF, global(&p, "Q"), a, 0),
            st(StoreF, immediate(&p, 2.0), a + 1, 0),
            st(Opcode::LoadF, global(&p, "self"), global(&p, "f"), a + 2),
            st(StoreS, immediate_string(&p, "x"), s, 0),
            st(StoreS, immediate_string(&p, "y"), s + 1, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-32.15: a local array's initialiser with more elements than the array is FTEQCC's
// `QCC_PR_Expect("}")` error after the last element it takes; one with fewer stores only those
#[test]
fn a_local_arrays_initialiser_is_read_up_to_its_size() {
    let error = compile_fteqcc("void() t = { float a[2] = { 1, 2, 3 }; };\n").unwrap_err();
    let CompileError::Diagnostics(found) = error else {
        panic!("{error:?}");
    };
    assert!(
        found.iter().any(|d| d.diagnostic.code == Code::E0204),
        "{found:?}"
    );
    let p = fte_progs("void() t = { float a[3] = { 1 }; };\n");
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(StoreF, immediate(&p, 1.0), global(&p, "a"), 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-32.32: `floor`, `ceil`, `sin`, `cos`, `log` and `sqrt` of a constant float fold to
// the constant, a folded argument too; of a value, or by another name, they are called
#[test]
fn some_builtins_of_a_constant_fold() {
    let p = fte_progs(
        "float f; const float K = 2.5; float(float v) ceil = #38; float(float v) floor = #37; \
         float(float v) sqrt = #99; float(float v) rint = #36;\n\
         void() t = { f = ceil(0.4); f = floor(K); f = sqrt((16)); f = rint(0.4); f = ceil(f); \
         f = ceil(!0.117); f = sqrt(2 * 2); f = floor(-K); };\n",
    );
    let (f, rint, ceil) = (global(&p, "f"), global(&p, "rint"), global(&p, "ceil"));
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, immediate(&p, 1.0), f, 0));
    assert_eq!(t[1], st(StoreF, immediate(&p, 2.0), f, 0));
    assert_eq!(t[2], st(StoreF, immediate(&p, 4.0), f, 0));
    assert_eq!(t[3], st(StoreF, immediate(&p, 0.4), 4, 0));
    assert_eq!(t[4], st(Opcode::Call1, rint, 0, 0));
    assert_eq!(t[6], st(StoreF, f, 4, 0));
    assert_eq!(t[7], st(Opcode::Call1, ceil, 0, 0));
    assert_eq!(t[9], st(StoreF, immediate(&p, 0.0), f, 0));
    assert_eq!(t[10], st(StoreF, immediate(&p, 2.0), f, 0));
    assert_eq!(t[11], st(StoreF, immediate(&p, -3.0), f, 0));
}

// spec FTEF-32.17: a call of a constant vector's component, `v[0]` or `v.x`, is made, not
// folded, so an operator of its value is a statement reading the call's value
// spec FTEF-31.9: the component at a constant index is still a constant an operator folds
#[test]
fn a_call_of_a_vector_component_is_made() {
    let p = fte_progs(
        "float(float f) floor = #37; float a;\n\
         void() t = { a = floor(('3 0 0')[0]) + 1; a = floor(('4 0 0').x) & 1; \
         a = ('3 0 0')[0] + 1; };\n",
    );
    let a = global(&p, "a");
    let f = body(&p, "t");
    assert_eq!(
        opcodes(&f),
        ops(&[StoreF, Call1, AddF, StoreF, Call1, BitAnd, StoreF, Done])
    );
    assert_eq!(f[2].a, 1, "the call's value is added");
    assert_eq!(f[2].c, a);
    assert_eq!(f[5].a, 1, "the call's value is masked");
    assert_eq!(
        words(&p, f[6].a, 1),
        [4.0_f32.to_bits()],
        "3 + 1 folds to 4"
    );
    assert_eq!(f[6].b, a);
}

// spec FTEF-32.17: the component at a non-zero constant index is the call's argument, its own
// word, and the call is made
#[test]
fn a_call_of_a_later_component_passes_that_component() {
    let p = fte_progs(
        "float(float f) floor = #37; float a;\nvoid() t = { a = floor(('3 4 5')[1]) + 1; };\n",
    );
    let f = body(&p, "t");
    assert_eq!(opcodes(&f), ops(&[StoreF, Call1, AddF, Done]));
    assert_eq!(
        words(&p, f[0].a, 1),
        [4.0_f32.to_bits()],
        "the second word is passed"
    );
}

// spec FTEF-32.12: `autocvar(NAME, default)` reads the global `autocvar_NAME`, given the default
// when nothing initialised it, a call whose value is discarded too, as the pinned FTEQCC
// compiles `autocvar(foo, "0");` (2026-11-04)
#[test]
fn an_autocvar_call_gives_its_global_the_default() {
    let p =
        fte_progs("string s;\nvoid() t = { autocvar(foo, \"0\"); s = autocvar(bar, \"1\"); };\n");
    let (foo, bar, s) = (
        global(&p, "autocvar_foo"),
        global(&p, "autocvar_bar"),
        global(&p, "s"),
    );
    let text = |global: i32| string(&p, i32::try_from(words(&p, global, 1)[0]).unwrap());
    assert_eq!(text(foo), "0");
    assert_eq!(text(bar), "1");
    assert_eq!(body(&p, "t"), [st(StoreS, bar, s, 0), st(Done, 0, 0, 0)]);
}

// spec FTEF-32.19: on a target with `OP_CALL1H` a call passes its first parameter as its own
// operand, a field argument loaded by its own type's load into a temporary: `take(w.m_other)`
// is `LOAD_ENT w, m_other, temp`, `CALL1H take, temp`
#[test]
fn a_class_field_argument_is_the_calls_own_operand() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nentity self;\nentity() spawn = #14;\nvoid(entity e) take = #1;\n\
         class W { W m_other; virtual void(void) Draw; };\nvoid W::Draw(void) {};\n\
         void t(void) { W w = spawn(W); take(w.m_other); };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let statements = body(p, "t");
    let field = global(p, "W::__mm_other");
    let load = statements.iter().find(|s| s.b == field).unwrap();
    assert_eq!(load.op, u32::from(Opcode::LoadEnt.number()));
    let call = statements
        .iter()
        .find(|s| s.a == global(p, "take"))
        .unwrap();
    assert_eq!(call.op, u32::try_from(Op::Call1h.number()).unwrap());
    assert_eq!(call.b, load.c);
    assert_ne!(load.c, 4, "not the parameter's slot");
}

// spec FTEF-32.19: the first two parameters are the call's operands and each later one is
// stored to its slot; a call with no parameter is `CALL0`
#[test]
fn a_calls_first_two_parameters_are_its_operands() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nfloat a; float b; float c;\nvoid(float x, float y, float z) three = #1;\n\
         void() none = #2;\nvoid t(void) { three(a, b, c); none(); };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let statements = body(p, "t");
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let call = statements
        .iter()
        .find(|s| s.a == global(p, "three"))
        .unwrap();
    assert_eq!(call.op, number(Op::Call3h));
    assert_eq!((call.b, call.c), (global(p, "a"), global(p, "b")));
    // The third parameter's slot is the third of the parameters', three words each from 4.
    let stored = statements.iter().find(|s| s.a == global(p, "c")).unwrap();
    assert_eq!(stored.b, 10);
    let none = statements
        .iter()
        .find(|s| s.a == global(p, "none"))
        .unwrap();
    assert_eq!(none.op, u32::from(Opcode::Call0.number()));
}

// spec FTEF-32.20: a field argument a parameter of another type converts is loaded where it is
// read, and the temporary converted: `takei(self.fl)` is `LOAD_F self, fl, temp`,
// `CONV_FTOI temp, temp2`, `CALL1H takei, temp2`
#[test]
fn a_converted_field_argument_is_loaded_then_converted() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nentity self;\nvoid(int i) takei = #2;\n.float fl;\n\
         void t(void) { takei(self.fl); };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let statements = body(p, "t");
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let load = statements.first().unwrap();
    let conv = &statements[1];
    let call = &statements[2];
    assert_eq!(load.op, u32::from(Opcode::LoadF.number()));
    assert_eq!((conv.op, conv.a), (number(Op::ConvFtoi), load.c));
    assert_eq!(
        (call.op, call.a, call.b),
        (number(Op::Call1h), global(p, "takei"), conv.c)
    );
}

// spec FTEF-32.21: a `static` local given an aggregate has it as its initial value, in the
// globals, and no statement stores it when the function runs
#[test]
fn a_static_locals_aggregate_is_its_initial_value() {
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nvoid t(void) { static string tab[] = {\"aa\", \"bb\"}; };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let (first, second) = (string_word(p, "aa"), string_word(p, "bb"));
    assert!(
        p.globals
            .windows(2)
            .any(|pair| pair[0].bits() == first && pair[1].bits() == second),
        "the two strings side by side in the globals"
    );
    // Nothing but the function's end.
    assert!(body(p, "t").len() <= 1, "{:?}", body(p, "t").len());
}

// spec FTEF-32.22: `_("text")` in an expression is the `dotranslate_N` global of the text, no
// constant, one for each text; a global it initialises holds the text and has a second
// record named by the same count.
#[test]
fn a_translated_string_is_a_dotranslate_global() {
    let p = fte_progs(
        "string g = _(\"hi\");\nvoid f(void) { string a; string b; a = _(\"one\"); b = _(\"two\"); \
         a = _(\"one\"); }\n",
    );
    let (g, a, b) = (global(&p, "g"), global(&p, "a"), global(&p, "b"));
    let (one, two) = (global(&p, "dotranslate_2"), global(&p, "dotranslate_3"));
    // The global's own text, under both of its names.
    assert_eq!(global(&p, "dotranslate_1"), g);
    assert_eq!(words(&p, g, 1), [string_word(&p, "hi")]);
    assert_eq!(words(&p, one, 1), [string_word(&p, "one")]);
    assert_eq!(words(&p, two, 1), [string_word(&p, "two")]);
    assert_eq!(
        body(&p, "f"),
        [
            st(StoreS, one, a, 0),
            st(StoreS, two, b, 0),
            st(StoreS, one, a, 0),
            st(Done, 0, 0, 0),
        ]
    );
    // FTEQCC writes each as a string with no save bit.
    for def in &p.global_defs {
        if string(&p, def.s_name).starts_with("dotranslate_") {
            assert_eq!(def.type_bits, 1, "{}", string(&p, def.s_name));
        }
    }
    assert_eq!(
        p.global_defs
            .iter()
            .filter(|def| string(&p, def.s_name).starts_with("dotranslate_"))
            .count(),
        3
    );
}

// spec FTEF-32.23: a function named by an initialiser before its body, alone or in an
// aggregate, gives the global its number once it has one; one defined before gives it at once.
#[test]
fn an_initialiser_names_a_function_before_its_body() {
    let p = fte_progs(
        "typedef struct { void(void) init; void(void) draw; } page_t;\nvoid a(void);\n\
         void b(void);\npage_t pages[] = { { b, a } };\nvoid(void) fp = b;\nvoid a(void) { }\n\
         void b(void) { }\nvoid(void) late = b;\n\
         void use(void) { pages[0].init(); fp(); late(); }\n",
    );
    let number = |name: &str| {
        let at = p
            .functions
            .iter()
            .position(|f| f.first_statement != 0 && string(&p, f.s_name) == name)
            .unwrap();
        u32::try_from(at).unwrap()
    };
    // The pinned FTEQCC numbers them 1 and 2, and writes 2, 1, 2 and 2.
    assert_eq!((number("a"), number("b")), (1, 2));
    assert_eq!(global_words(&p, "pages", 2), [2, 1]);
    assert_eq!(global_words(&p, "fp", 1), [2]);
    assert_eq!(global_words(&p, "late", 1), [2]);
}

// spec FTEF-32.19: a call by operands is a call to everything that reads a body: a value live
// across it is kept in the function's own block, a parameter's kept default is the call's
// operand, and a precache's file is recorded
#[test]
fn a_call_by_operands_is_a_call_to_what_reads_a_body() {
    use qc_progs::Op;
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let source = |target: &str| {
        format!(
            "{target}float a; float b; float c; float r;\nvoid(string s) precache_model = #20;\n\
             float sq(float x) {{ return x * x; }}\nvoid two(float x, float y = 5) {{ }}\n\
             void t(void) {{ r = (a + b) * sq(c); two(1); precache_model(\"progs/a.mdl\"); }}\n"
        )
    };
    let compiled = compile_fteqcc(&source("#pragma target fte_5768\n")).unwrap();
    let p = &compiled.progs;
    let statements = body(p, "t");
    let call = statements.iter().find(|s| s.a == global(p, "sq")).unwrap();
    assert_eq!(call.op, number(Op::Call1h));
    // The sum is not where the callee's own product goes.
    let sum = statements
        .iter()
        .find(|s| s.op == u32::from(Opcode::AddF.number()))
        .unwrap();
    let product = body(p, "sq")
        .iter()
        .find(|s| s.op == u32::from(MulF.number()))
        .map(|s| s.c)
        .unwrap();
    assert_ne!(sum.c, product);
    // As with a call by slots, the sum is held where the call cannot reach it.
    let by_slots = compile_fteqcc(&source("")).unwrap();
    let held = |compiled: &crate::Compiled| {
        let p = &compiled.progs;
        let sum = body(p, "t")
            .iter()
            .find(|s| s.op == u32::from(Opcode::AddF.number()))
            .map(|s| s.c)
            .unwrap();
        let product = body(p, "sq")
            .iter()
            .find(|s| s.op == u32::from(MulF.number()))
            .map(|s| s.c)
            .unwrap();
        sum != product
    };
    assert!(held(&by_slots) && held(&compiled));
    // The default is the call's third operand.
    let two = statements.iter().find(|s| s.a == global(p, "two")).unwrap();
    assert_eq!(two.op, number(Op::Call2h));
    assert_eq!(words(p, two.c, 1), [5.0_f32.to_bits()]);
    assert_eq!(compiled.precaches.models.len(), 1);
}

// spec FTEF-32.19: only an argument that is the call's own operand is loaded by its field's
// own load; one stored to a slot is loaded by its size, `LOAD_F` (FTE-18.11)
#[test]
fn a_field_argument_past_the_operands_is_loaded_by_its_size() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nentity self;\n.string target;\nfloat a; float b;\n\
         void(float x, float y, string s) three = #1;\n\
         void t(void) { three(a, b, self.target); };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let statements = body(p, "t");
    let load = statements
        .iter()
        .find(|s| s.b == global(p, "target"))
        .unwrap();
    assert_eq!(load.op, u32::from(Opcode::LoadF.number()));
    // The third parameter's slot.
    assert_eq!(load.c, 10);
    let call = statements
        .iter()
        .find(|s| s.a == global(p, "three"))
        .unwrap();
    assert_eq!(call.op, u32::try_from(Op::Call3h.number()).unwrap());
}

// spec FTEF-32.21: a local that only `#pragma defaultstatic` makes static has its aggregate
// written as one written `static` has
#[test]
fn a_defaultstatic_locals_aggregate_is_written_as_a_static_ones() {
    let written = compile_fteqcc("void t(void) { static string tab[] = {\"aa\", \"bb\"}; };\n");
    let defaulted = compile_fteqcc(
        "#pragma defaultstatic 1\nvoid t(void) { string tab[] = {\"aa\", \"bb\"}; };\n",
    );
    let (written, defaulted) = (written.unwrap().progs, defaulted.unwrap().progs);
    assert_eq!(written.statements, defaulted.statements);
    assert_eq!(written.globals, defaulted.globals);
}

// spec FTEF-32.12: an `autocvar` whose default is a vector written in brackets holds the
// vector the default folds to
#[test]
fn an_autocvar_s_bracketed_default_is_its_value() {
    let p = fte_progs(
        "#pragma target fte\nvector out;\n\
         void t(void) {\n\tout = autocvar(pm_angle, [1, 2, 3]);\n}\n",
    );
    assert_eq!(
        global_words(&p, "autocvar_pm_angle", 3),
        [1.0_f32, 2.0, 3.0].map(f32::to_bits)
    );
}

// spec FTEF-32.24: a function stores its out parameters to their slots where it returns, and
// before its last `DONE` only when its last statement is no `RETURN`, as the pinned FTEQCC does
#[test]
fn a_function_stores_its_out_parameters_where_it_returns() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\n\
         float f(float a, __out float b, __inout vector c) {\n\tb = a;\n\tif (a)\n\
         \t\treturn 1;\n\tc = c * 2;\n\treturn 2;\n}\n\
         void g(float a, __inout float b) {\n\tif (a)\n\t\treturn;\n\tb = b + 1;\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let ops =
        |name: &str| -> Vec<(u32, i32)> { body(&p, name).iter().map(|s| (s.op, s.b)).collect() };
    let (store_f, store_v) = (number(Op::StoreF), number(Op::StoreV));
    let f = ops("f");
    // `b` to the second parameter's slot and `c` to the third's, before each `RETURN`.
    assert_eq!(
        f.get(2..5),
        Some(&[(store_f, 7), (store_v, 10), (number(Op::Return), 0)][..])
    );
    assert_eq!(
        f.get(6..9),
        Some(&[(store_f, 7), (store_v, 10), (number(Op::Return), 0)][..])
    );
    assert_eq!(f.len(), 10, "no store before the last DONE: {f:?}");
    let g = ops("g");
    assert_eq!(
        g.get(1..3),
        Some(&[(store_f, 7), (number(Op::Return), 0)][..])
    );
    assert_eq!(g.get(4..), Some(&[(store_f, 7), (number(Op::Done), 0)][..]));
}

// spec FTEF-32.24: a call passes nothing for an `__out` argument and stores each out argument
// from its slot after the call, before the call's own value is read, as the pinned FTEQCC does
#[test]
fn a_call_stores_its_out_arguments_back() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\nentity self;\n.float health;\n.vector origin;\n\
         void end_sys_fields;\nfloat gf;\n\
         float f(float a, __out float b, __inout vector c) = #1;\n\
         void t(entity e) {\n\tfloat lf;\n\tvector lv;\n\tgf = f(1, lf, lv);\n\
         \tf(3, e.health, e.origin);\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let statements = body(&p, "t");
    let (lf, lv) = (statements[2].b, statements[0].a);
    let e = statements[5].a;
    let made = |op: Op, a: i32, b: i32, c: i32| Statement {
        op: number(op),
        a,
        b,
        c,
    };
    let one = statements[1].b;
    let three = statements[6].b;
    assert_eq!(
        statements,
        [
            made(Op::StoreV, lv, 10, 0),
            made(Op::Call3h, global(&p, "f"), one, 0),
            made(Op::StoreF, 7, lf, 0),
            made(Op::StoreV, 10, lv, 0),
            made(Op::StoreF, 1, global(&p, "gf"), 0),
            made(Op::LoadV, e, global(&p, "origin"), 10),
            made(Op::Call3h, global(&p, "f"), three, 0),
            made(Op::StorefF, e, global(&p, "health"), 7),
            made(Op::StorefV, e, global(&p, "origin"), 10),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-32.24: an out parameter is found by its name, so one with no name before it does
// not shift it
#[test]
fn an_out_parameter_after_one_with_no_name_is_stored_from_its_own_local() {
    let p = fte_progs("#pragma target fte\nvoid f(float, __out float o) = { o = 1; };\n");
    let statements = body(&p, "f");
    let o = statements[0].b;
    assert_eq!((statements[1].a, statements[1].b), (o, 7), "{statements:?}");
}

// spec FTEF-32.25: a struct of more than a vector's words takes a slot for each three words:
// in the function's record, in the call's pieces and count, and where an out parameter of its
// type is stored and stored back, as the pinned FTEQCC writes them
#[test]
fn a_wide_struct_is_passed_a_slot_for_each_three_words() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\n\
         typedef struct { int a; int b; int c; vector v; float f; int g; string s; } font_s;\n\
         font_s g_font;\nfloat gf;\n\
         void load(string f, font_s &fnt) {\n\tfnt.a = 0;\n}\n\
         float id(font_s fnt) {\n\treturn (float)fnt.a;\n}\n\
         void t(void) {\n\tload(\"a\", g_font);\n\tgf = id(g_font);\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let made = |op: Op, a: i32, b: i32, c: i32| Statement {
        op: number(op),
        a,
        b,
        c,
    };
    let record = |name: &str| {
        let f = function(&p, name);
        (f.numparms, f.parm_size)
    };
    assert_eq!(record("load"), (4, [1, 3, 3, 3, 0, 0, 0, 0]));
    assert_eq!(record("id"), (3, [3, 3, 3, 0, 0, 0, 0, 0]));
    // The out parameter's nine words to the second, third and fourth slots before `DONE`.
    let load: Vec<(u32, i32)> = body(&p, "load").iter().map(|s| (s.op, s.b)).collect();
    let store_v = number(Op::StoreV);
    assert_eq!(
        load.get(1..),
        Some(
            &[
                (store_v, 7),
                (store_v, 10),
                (store_v, 13),
                (number(Op::Done), 0)
            ][..]
        )
    );
    let font = global(&p, "g_font");
    let statements = body(&p, "t");
    let (text, first, second) = (statements[3].b, statements[0].b, statements[8].b);
    assert_eq!(
        statements,
        [
            made(Op::StoreV, font, first, 0),
            made(Op::StoreV, font + 3, 10, 0),
            made(Op::StoreV, font + 6, 13, 0),
            made(Op::Call4h, global(&p, "load"), text, first),
            made(Op::StoreV, 7, font, 0),
            made(Op::StoreV, 10, font + 3, 0),
            made(Op::StoreV, 13, font + 6, 0),
            made(Op::StoreV, font, statements[7].b, 0),
            made(Op::StoreV, font + 3, second, 0),
            made(Op::StoreV, font + 6, 10, 0),
            made(Op::Call3h, global(&p, "id"), statements[7].b, second),
            made(Op::StoreF, 1, global(&p, "gf"), 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-32.26: a slot past the eighth is a `$parmN` global, which the function copies its
// parameter from first, the call is `CALL8H`, and the record sizes eight parameters
#[test]
fn slots_past_the_eighth_are_copied_from_their_globals() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\n\
         typedef struct { int a; int b; int c; vector v; float f; int g; string s; } font_s;\n\
         font_s g1;\nfloat gf;\n\
         float nine(float a, float b, float c, float d, float e, float f, float g, float h, \
         float i, vector j) {\n\treturn a + i + j_y;\n}\n\
         float take7(float a, float b, float c, float d, float e, float f, float g, \
         font_s fnt) {\n\treturn fnt.f + a;\n}\n\
         void t(void) {\n\tgf = nine(1, 2, 3, 4, 5, 6, 7, 8, 9, \'1 2 3\');\n\
         \tgf = take7(1, 2, 3, 4, 5, 6, 7, g1);\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let (store_f, store_v) = (number(Op::StoreF), number(Op::StoreV));
    assert_eq!(function(&p, "nine").numparms, 8);
    assert_eq!(function(&p, "take7").parm_size, [1, 1, 1, 1, 1, 1, 1, 3]);
    let nine = body(&p, "nine");
    let (eighth, ninth) = (nine[0].a, nine[1].a);
    assert_eq!((nine[0].op, nine[1].op), (store_f, store_v));
    // The struct's second and third pieces come from the same two globals.
    let take7 = body(&p, "take7");
    assert_eq!(
        [(take7[0].op, take7[0].a), (take7[1].op, take7[1].a)],
        [(store_v, eighth), (store_v, ninth)]
    );
    let t = body(&p, "t");
    let calls: Vec<usize> = (0..t.len())
        .filter(|&at| t[at].op == number(Op::Call8h))
        .collect();
    assert_eq!(calls.len(), 2, "{t:?}");
    // The ninth and tenth arguments are stored to the globals, last before the call.
    let first = calls[0];
    assert_eq!(
        [
            (t[first - 2].op, t[first - 2].b),
            (t[first - 1].op, t[first - 1].b)
        ],
        [(store_f, eighth), (store_v, ninth)]
    );
    // The struct's pieces are copied first, to the eighth slot and the two globals.
    let font = global(&p, "g1");
    let pieces: Vec<(i32, i32)> = t[first + 2..first + 5].iter().map(|s| (s.a, s.b)).collect();
    assert_eq!(pieces, [(font, 25), (font + 3, eighth), (font + 6, ninth)]);
}

// spec FTEF-32.25, FTEF-19.78: on the standard target a struct of more than a vector's words
// stored to an element at an index that is no constant is the array's setter's argument in
// pieces, a slot each from the second, stored before the index, and the call counts the slots
#[test]
fn a_wide_struct_is_the_setters_argument_in_pieces() {
    let progs = compile_fteqcc(
        "void(string s) error = #10;\ntypedef struct { float a; vector b; } w_t;\n\
         w_t g;\nw_t arr[3];\nfloat i;\nvoid() f = { arr[i] = g; };\n",
    )
    .unwrap()
    .progs;
    let g = global(&progs, "g");
    let t = body(&progs, "f");
    assert_eq!(
        t[0].op,
        u32::from(MulF.number()),
        "the index scaled by the words"
    );
    assert_eq!(t[1], st(StoreV, g, 7, 0));
    assert_eq!(t[2], st(StoreF, g + 3, 10, 0));
    assert_eq!(t[3], st(StoreF, t[0].c, 4, 0));
    assert_eq!(t[4].op, u32::from(Opcode::Call3.number()));
    assert_eq!(t[4].a, global(&progs, "ArraySet*arr"));
}

// spec FTEF-32.27: an argument is stored to its slot by its size: `OP_STORE_V` for three words,
// for two `OP_STORE_I64` or else `OP_STORE_V`, `OP_STORE_F` for one; one of more than a
// vector's words is stored first, in pieces, each to its word of its slot
#[test]
fn an_argument_is_stored_by_its_size() {
    let source = "typedef struct { float a; vector b; float c; } five;\n\
                  typedef struct { float a; float b; } two;\n\
                  __double k;\nfive g5;\ntwo g2;\nfloat x;\n\
                  void(__double p, five q, two r, float s) take = { x = s; };\n\
                  void() f = { take(k, g5, g2, x); };\n";
    let progs = compile_fteqcc(source).unwrap().progs;
    let (k, g5, g2, x) = (
        global(&progs, "k"),
        global(&progs, "g5"),
        global(&progs, "g2"),
        global(&progs, "x"),
    );
    let t = body(&progs, "f");
    assert_eq!(
        t[..6],
        [
            st(StoreV, g5, 7, 0),
            st(StoreF, g5 + 3, 10, 0),
            st(StoreF, g5 + 4, 11, 0),
            st(StoreV, k, 4, 0),
            st(StoreV, g2, 13, 0),
            st(StoreF, x, 16, 0),
        ]
    );
    assert_eq!(
        t[6].op,
        u32::from(Opcode::Call5.number()),
        "the call counts the slots"
    );
    let fte = compile_fteqcc(&format!("#pragma target fte\n{source}"))
        .unwrap()
        .progs;
    // Where the target has `OP_STORE_I64`, the struct of two words is stored by it.
    let store_i64 = numbers([qc_progs::Op::StoreI64])[0];
    let g2 = global(&fte, "g2");
    let pair = body(&fte, "f").into_iter().find(|s| s.a == g2).unwrap();
    assert_eq!(pair.op, store_i64);
}

// spec FTEF-32.27, FTEF-32.24: an `__out` parameter of two words is stored to its slot's two
// words where the function returns, and back from them after the call
#[test]
fn an_out_parameter_of_two_words_uses_its_slots_words() {
    let progs = compile_fteqcc(
        "__double k;\n__double d;\nvoid(__out __double p) o = { p = k; };\n\
         void() f = { o(d); };\n",
    )
    .unwrap()
    .progs;
    let o = body(&progs, "o");
    assert_eq!((o[2].op, o[2].b), (u32::from(StoreF.number()), 4));
    assert_eq!((o[3].op, o[3].b), (u32::from(StoreF.number()), 5));
    assert_eq!(o[3].a, o[2].a + 1);
    let d = global(&progs, "d");
    let f = body(&progs, "f");
    assert_eq!(f[1], st(StoreF, 4, d, 0));
    assert_eq!(f[2], st(StoreF, 5, d + 1, 0));
}

// spec FTEF-32.27, FTEF-19.78: a struct of two words stored to an element at an index that is
// no constant on the standard target is the setter's second argument, one `OP_STORE_V`
#[test]
fn a_struct_of_two_words_is_the_setters_argument() {
    let progs = compile_fteqcc(
        "void(string s) error = #10;\ntypedef struct { float a; float b; } two;\n\
         two g;\ntwo arr[3];\nfloat i;\nvoid() f = { arr[i] = g; };\n",
    )
    .unwrap()
    .progs;
    let t = body(&progs, "f");
    let stores: Vec<&Statement> = t.iter().filter(|s| s.b == 7).collect();
    assert_eq!(stores.len(), 1);
    assert_eq!(*stores[0], st(StoreV, global(&progs, "g"), 7, 0));
    assert!(t.iter().any(|s| s.op == u32::from(Call2.number())));
}

// spec FTEF-32.34: a `__variant` called in a body is an ordinary call of its arguments as they
// are, its value a variant read from `RETURN`; the opcodes are the pinned FTEQCC's (`-Tfte`).
// spec FTEF-24.19: a variant field is loaded by `OP_LOAD_FLD`.
#[test]
fn a_variant_is_called_as_a_function_of_any_arguments() {
    let p = fte_progs(
        "#pragma target fte\nvoid end_sys_globals;\n.__variant fv; entity e; float g; \
         __variant v; vector w;\n\
         void() t = { v(1, 2); g = v(3); w = v(g); e.fv(1); v = e.fv; g = e.fv(w); \
         w = e.fv(); };\n",
    );
    assert_eq!(
        names_in(&p, "t"),
        [
            "CALL2H",
            "CALL1H",
            "STORE_F",
            "CALL1H",
            "STORE_V",
            "LOADF_FLD",
            "CALL1H",
            "LOADF_FLD",
            "LOADF_FLD",
            "CALL1H",
            "STORE_F",
            "LOADF_FLD",
            "CALL0",
            "STORE_V"
        ]
    );
}

// spec FTEF-32.28: a field argument of another type than its parameter's is loaded by its own
// type's opcode where it is written, a class's member passed as an `entity` by `OP_LOAD_ENT`;
// one of the parameter's type is loaded by size into the slot
#[test]
fn a_field_argument_of_another_type_is_loaded_by_its_own_type() {
    let progs = fte_progs(&format!(
        "{CLASS_HEADER}void(float a, float b, entity c) take = #2;\n\
         class base {{ base peer; entity plain; virtual void() Run; }};\n\
         void base::Run(void) {{ take(1, 2, peer); take(1, 2, plain); }}\n"
    ));
    assert_eq!(
        names_in(&progs, "base::Run"),
        ["LOADF_ENT", "CALL3H", "LOADF_F", "CALL3H"]
    );
}

// spec FTEF-32.28: the program's `ftoi` stands for `OP_CONV_FTOI` only where the target has no
// such opcode
#[test]
fn ftoi_is_called_only_without_the_conversion_opcode() {
    let source = "int(float f) ftoi = #1;\nvoid(float a, float b, int c) take = #2;\n\
                  class base { float m; virtual void() Run; };\n\
                  void base::Run(void) { take(1, 2, m); }\n";
    let fte = fte_progs(&format!("{CLASS_HEADER}{source}"));
    assert_eq!(
        names_in(&fte, "base::Run"),
        ["LOADF_F", "CONV_FI", "CALL3H"]
    );
}

// spec FTEF-32.29: an array element argument at an index no constant is loaded after `self`
// is set for the call, its index checked where it is written; one of the call's operands by
// its element's opcode, any other by its size into the slot
#[test]
fn an_array_element_argument_is_loaded_as_the_arguments_are_stored() {
    let progs = fte_progs(&format!(
        "{CLASS_HEADER}int i;\nstring names[4];\nvoid(float a, float b, string c) three = #2;\n\
         class base {{ int id; virtual void(string m) SetModel; virtual void() Run; }};\n\
         void base::SetModel(string m) {{ }}\n\
         void base::Run(void) {{ SetModel(names[id]); three(1, 2, names[i]); }}\n"
    ));
    assert_eq!(
        names_in(&progs, "base::Run"),
        [
            "LOADF_FNC",
            "LOADF_I",
            "BOUNDCHECK",
            "STORE_ENT",
            "STORE_ENT",
            "LOADA_S",
            "CALL1H",
            "STORE_ENT",
            "BOUNDCHECK",
            "LOADA_F",
            "CALL3H"
        ]
    );
}

// spec FTEF-32.29, FTEF-9.26: what a pointer points at, passed to a method, is loaded after
// `self` is set, and an argument's store folds into no statement before the stores of `self`
#[test]
fn a_methods_arguments_are_stored_after_self_is_set() {
    let progs = fte_progs(&format!(
        "{CLASS_HEADER}float time;\nentity e;\nint i;\n\
         typedef struct {{ string name; float n; }} rec_t;\nrec_t *recs;\n\
         class base {{ virtual void(string m) SetModel; \
         virtual void(float a, float b, float c) Three; virtual void() Run; }};\n\
         void base::SetModel(string m) {{ }}\nvoid base::Three(float a, float b, float c) {{ }}\n\
         void base::Run(void) {{ base o = (base)e; SetModel(recs[i].name); \
         o.Three(1, 2, time - x); }}\n"
    ));
    let names = names_in(&progs, "base::Run");
    let at = |name: &str| names.iter().position(|n| *n == name).unwrap();
    // The dereference follows the two stores of `self`.
    assert_eq!(
        names[at("LOADP_S") - 2..=at("LOADP_S")],
        ["STORE_ENT", "STORE_ENT", "LOADP_S"]
    );
    // The difference is stored to its slot after them, not made in it.
    let tail = &names[at("SUB_F")..];
    assert_eq!(
        tail[..5],
        ["SUB_F", "STORE_ENT", "STORE_ENT", "STORE_F", "CALL3H"]
    );
}

// spec FTEF-32.29: an array passed bare has its address made as the arguments are stored,
// after a field argument before it is loaded, straight into its parameter's slot
#[test]
fn an_arrays_address_is_made_as_the_arguments_are_stored() {
    let source = "#pragma target fte\nentity world;\n.float modelindex;\nvector faces[6];\n\
                  float dists[6];\nvoid(float a, vector *b, float *c, float d) take = #1;\n\
                  void() f = { take(world.modelindex, faces, dists, 2); };\n";
    assert_eq!(
        names_of(source),
        [
            "LOADF_F",
            "GLOBALADDRESS",
            "GLOBALADDRESS",
            "STORE_F",
            "CALL4H"
        ]
    );
}

// spec FTEF-32.30: a call through a value of a function type passes the type's default for an
// argument left out
#[test]
fn a_typed_call_passes_its_types_defaults() {
    let progs = fte_progs(
        "#pragma target fte\nfloat x;\nint i;\ntypedef struct { int GetClip(entity w = __NULL__); \
         float Two(float a, float b = 5); } api_t;\napi_t weapon;\n\
         void() f = { i = weapon.GetClip(); x = weapon.Two(1); };\n",
    );
    assert_eq!(
        names_in(&progs, "f"),
        ["CALL1H", "STORE_I", "CALL2H", "STORE_F"]
    );
    let t = body(&progs, "f");
    assert_eq!(words(&progs, t[0].b, 1), [0]);
    assert_eq!(
        (words(&progs, t[2].b, 1), words(&progs, t[2].c, 1)),
        (vec![1.0_f32.to_bits()], vec![5.0_f32.to_bits()])
    );
}

// spec FTEF-32.29: a string's character passed as an argument is loaded as the arguments are
// stored, after every argument is read
#[test]
fn a_character_argument_is_loaded_as_the_arguments_are_stored() {
    assert_eq!(
        names_in(&menu_progs(), "vb"),
        ["ADD_F", "LOADP_C", "LOADP_C", "CALL3H", "RETURN"]
    );
}

// spec FTEF-32.32: `strlen` and `stof` of a string constant fold, adjacent parts joined and
// escapes read; a byte with its high bit set leaves `strlen` called
// spec FTEF-32.32: two arguments are floats as they are passed, cast to their parameters' types
#[test]
fn a_call_of_a_string_constant_folds() {
    let p = menu_progs();
    let returned = |name: &str| {
        let f = body(&p, name);
        assert_eq!(names_in(&p, name), ["RETURN"], "{name}");
        f[0].a
    };
    assert_eq!(returned("fa"), immediate(&p, 6.0));
    assert_eq!(returned("fb"), immediate(&p, 109.5));
    assert_eq!(returned("fc"), immediate(&p, 16.0));
    assert_eq!(names_in(&p, "fd"), ["CALL1H", "RETURN"]);
}

// spec FTEF-32.33: a struct's words left for a slot that is the call's operand are stored a
// word at a time to the words of one value, which is the operand
#[test]
fn a_structs_last_words_are_stored_to_the_operands_value() {
    let p = fte_progs(&format!(
        "#pragma target h2\n{HEXEN2_ARRAYS}void() f = {{ take(one); }};\n"
    ));
    assert_eq!(
        names_in(&p, "f"),
        ["STORE_V", "STORE_F", "STORE_F", "CALL2"]
    );
    let f = body(&p, "f");
    let one = global(&p, "one");
    assert_eq!((f[0].a, f[1].a, f[2].a), (one, one + 3, one + 4));
    assert_eq!(f[2].b, f[1].b + 1);
    assert_eq!((f[3].b, f[3].c), (f[0].b, f[1].b));
}

// spec FTEF-32.24: an `__out` argument takes one slot whatever its words, so the call counts
// it once and the argument after it is in the second slot
#[test]
fn an_out_struct_takes_one_slot() {
    let p = fte_progs(&format!(
        "{STRUCT_FIELDS}{FIELD_FORMS}void() f = {{ give5(self.sf); give5(sts[1]); }};\n\
         void() g = {{ give5f(one, 3); }};\n"
    ));
    let names = names_in(&p, "f");
    assert_eq!(names.iter().filter(|n| **n == "CALL1").count(), 2);
    assert!(!names.contains(&"CALL2"));
    assert_eq!(
        names_in(&p, "g"),
        ["STORE_F", "CALL2", "STORE_V", "STORE_F", "STORE_F"]
    );
    assert_eq!(body(&p, "g")[0].b, 7);
}

// spec FTEF-32.29: only a load is held back until the arguments are stored: a 16-bit element
// read by its word, shifted and masked where the target has no 16-bit load, is made where it
// is, before the next argument's statements (FTEQCC's opcodes, `#pragma target fte_5744`).
#[test]
fn only_a_load_is_held_back_past_the_next_argument() {
    let p = fte_progs(
        "#pragma target fte_5744\n__int16 a[4]; float g; void(int x, float y) f = #1;\n\
         void() t = { f(a[g], g * 2); };\n",
    );
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    assert_eq!(
        opcodes(&body(&p, "t")),
        [
            qc_progs::Op::ConvFtoi,
            qc_progs::Op::Boundcheck,
            qc_progs::Op::Globaladdress,
            qc_progs::Op::MulI,
            qc_progs::Op::AddI,
            qc_progs::Op::LoadpI,
            qc_progs::Op::LshiftI,
            qc_progs::Op::RshiftI,
            qc_progs::Op::MulF,
            qc_progs::Op::Call2h,
            qc_progs::Op::Done,
        ]
        .map(number)
    );
}

/// Calls of every kind, `random` and `randomv` included, after `pragma`.
fn calls_under(pragma: &str) -> String {
    format!(
        "{pragma}\nfloat g; vector v; entity e; .float fl; .vector vl; .entity en;\n\
         float(...) random = #7; vector(...) randomv = #8; float(float x) r = #9;\n\
         void(float a, vector b, float c, float d = 4) f = #10;\n\
         void(vector a, float b = 2, float c = 3) h = #11;\n\
         void() t = {{ g = r(1); r(g); g = r(r(1)); f(r(1), '1 2 3', r(2)); f(g, v, 3); \
         f(e.fl, e.vl, e.fl); f(1, v, g, 5); h(v); h(e.vl); f(e.en.fl, v, 1); h(v, , 5); \
         g = random(); g = random(3); g = random(-30, -20); g = random(0, g); \
         g = random(r(1), r(2)); g = r(random()); g = random(r(2)) + random(); }};\n\
         void() u = {{ v = randomv(); v = randomv(v); v = randomv(v, '1 1 1'); }};\n"
    )
}

// spec FTEF-32.19: on a target with `OP_CALL1H` the first two arguments are the call's own
// operands, read where they are; a field's is its own load to a value.
// spec FTE-18.7: an argument left empty is its parameter's default.
// spec FTEF-27.26: `random` is the target's `OP_RAND*`, into `RETURN` on a Hexen II format,
// else a call of the function scaled by its arguments.
#[test]
fn calls_lower_on_every_target() {
    for (pragma, lowered) in [
        ("#pragma target hexen2", 2),
        ("#pragma target fte", 2),
        ("#pragma target standard", 2),
    ] {
        let report = fteqcc_report(calls_under(pragma).as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
}

// spec FTEF-27.26: an argument of `random` that is not a float is made one as soon as it is read,
// before the next argument, as the pinned FTEQCC writes it: `random(0, iv)` is `OP_CONV_ITOF` of
// `iv` then `OP_RAND2`, and a constant argument is converted where it is
#[test]
fn random_makes_its_arguments_floats() {
    let p = fte_progs(
        "#pragma target fte\nfloat g; int iv;\n\
         void() a = { g = random(0, iv); };\nvoid() c = { g = random(iv, 3i); };\n",
    );
    for name in ["a", "c"] {
        let ops: Vec<u32> = body(&p, name).iter().map(|s| s.op).collect();
        assert_eq!(
            ops,
            [
                u32::try_from(qc_progs::Op::ConvItof.number()).unwrap(),
                u32::try_from(qc_progs::Op::Rand2.number()).unwrap(),
                u32::try_from(qc_progs::Op::Done.number()).unwrap(),
            ],
            "{name}"
        );
    }
}

// spec FTE-18.11: an integer, `__uint` or pointer field passed as an argument is loaded once
// every argument is read, by `OP_LOAD_I` or `OP_LOAD_P` as any read of the field is, as the
// pinned FTEQCC writes it
// spec FTEF-24.2: a field's load is its basic type's `OP_LOAD_*`
#[test]
fn integer_and_pointer_fields_are_loaded_as_arguments() {
    use qc_progs::Op::{Call1h, Call2h, Done, LoadF, LoadI, LoadP};
    let p = fte_progs(
        "#pragma target fte\nentity ent; .int mi; .float mf; .__uint mu; .float *mp;\n\
         void(int a, float b) f2 = #1; void(__uint a) fu = #3; void(float *p) fp = #4;\n\
         void() u = { f2(ent.mi, ent.mf); };\nvoid() v = { fu(ent.mu); fp(ent.mp); };\n",
    );
    let ops = |name: &str| -> Vec<u32> { body(&p, name).iter().map(|s| s.op).collect() };
    let numbers = |list: &[qc_progs::Op]| -> Vec<u32> {
        list.iter()
            .map(|op| u32::try_from(op.number()).unwrap())
            .collect()
    };
    assert_eq!(ops("u"), numbers(&[LoadI, LoadF, Call2h, Done]));
    assert_eq!(ops("v"), numbers(&[LoadI, Call1h, LoadP, Call1h, Done]));
}

// spec FTEF-32.27: each argument is stored to its slot by its parameter's size, the call's
// value in `RETURN` of its return type's words.
// spec FTEF-29.21: an argument of another basic type than its parameter's is converted first.
// spec FTE-18.13: a call's value an operation folding to a constant read is not copied before
// the next call.
#[test]
fn calls_of_any_one_slot_type_lower() {
    let source = "int k; float g; vector v; typedef float num;\n\
         float(int a, float b) fi = #1; int(float x) ri = #2; void(vector a, ...) va = #3;\n\
         num(num a) nn = #4;\n\
         void() t = { g = fi(k, k); g = fi(g, g); k = ri(k); g = ri(g); va(v, k, g); \
         fi(3, 4); g = nn(g); g = nn(k); g = nn(1 || nn(g)); };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 1, "{pragma}: {report:?}");
    }
}

// spec FTEF-32.26: a parameter in a slot past the eighth is copied from its `$parmN` global
// by the body's first statements, a struct taking a slot for each three of its words.
#[test]
fn extra_parameters_lower() {
    let source = "typedef struct { float a, b, c, d; } s4; typedef struct { float a, b, c, d, e; } s5;\n\
         typedef struct { __int8 a, b, c, d, e, f, h, i, j, k, l, m, n; } n13; typedef struct { } e0;\n\
         float g; vector v;\n\
         void(float a, float b, float c, float d, float e, float f, float h, float i, \
         float j) t9 = { g = j; };\n\
         void(s4 s, float a, float b, float c, float d, float e, float f, vector w) ts = \
         { v = w; g = s.d; };\n\
         void(float a, float b, float c, float d, float e, float f, float h, s5 s) tw = \
         { g = s.e; };\n\
         void(n13 s, float a, float b, float c, float d, float e, float f, float h) tn = \
         { g = h; };\n\
         void(e0 z, float a, float b, float c, float d, float e, float f, float h, float i) te = \
         { g = i; };\n\
         void(float a, float b, float c, float d, float e, float f, float h, float) tu = \
         { g = a; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 6, "{pragma}: {report:?}");
    }
}

// spec FTEF-32.25: a struct of more words than a vector's, or a variant passed for one, is
// copied a piece to each of its slots before the other arguments are stored, into a value of
// its own where the slots are the call's operands.
#[test]
fn wide_arguments_lower() {
    let source = "typedef struct { float a, b, c, d, e; } s5;\n\
         typedef struct { int i; float f[7]; } s8; typedef struct { float a, b, c, d; } s4;\n\
         s5 x; s8 y; s4 z; __variant v;\n\
         void(s5 a) f1 = {}; void(float g, s5 a, float h) f2 = {};\n\
         void(s5 a, s8 b) f4 = {}; void(float a, s8 b) f6 = {}; void(s4 a, float b) f7 = {};\n\
         void() t1 = { f1(x); }; void() t2 = { f2(1, x, 2); }; void() t4 = { f4(x, y); };\n\
         void() t6 = { f6(1, y); }; void() t7 = { f7(z, 3); }; void() tv = { f1(v); };\n";
    // FTE before its 64-bit opcodes calls with operands but copies two words a word at a time.
    for pragma in [
        "#pragma target standard",
        "#pragma target fte",
        "#pragma target fte_5529",
    ] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 11, "{pragma}: {report:?}");
        assert!(report.gaps.is_empty(), "{pragma}: {report:?}");
    }
}

// spec FTEF-32.34: a `__variant` called in a body is lowered as a call of its arguments as they
// are, whose value is a variant's three words; FTEF-29.7: a variant stored is not converted.
#[test]
fn variant_calls_lower() {
    let source = "__variant v; float g; vector w; .__variant fv; entity e;\n\
         void(vector a, vector b) h = {}; void(__variant a) hv = {};\n\
         void() t = { v(1, 2); g = v(3); w = v(g); e.fv(1); g = e.fv(w); v = e.fv; \
         w = e.fv(); h(v(1), v(2)); hv(g); };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 3, "{pragma}: {report:?}");
    }
}

// spec FTEF-32.29: an array's element at an index no constant, read as an argument, is loaded
// once every argument is read, as a field is: into its parameter's slot by its size, or by its
// own load where the call reads it as an operand.
#[test]
fn element_arguments_load_late() {
    let source = "string sa[4]; float fa[4]; vector va[4]; int i; float k;\n\
         string(string f, ...) sprintf = #1; void(string s) print = #2;\n\
         void(float a, float b, float c, vector d) f4 = #3;\n\
         void() t = { print(sprintf(\"%i %s\", i, sa[i])); f4(fa[k], fa[k + 1], fa[i], va[i]); };\n";
    for pragma in ["#pragma target fte", "#pragma target fte_5529"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 1, "{pragma}: {report:?}");
    }
    // A load an earlier statement made, or an arm of a ternary made, is no argument's own, and
    // an element converted is not covered yet.
    let source = "#pragma target fte\nfloat fa[4]; int ia[4]; float x, k; int i;\n\
         void(float a, float b, float c) f3 = #1;\n\
         void() t = { x = fa[k]; f3(x, x, x); };\nvoid() u = { f3(1, 2, ia[i]); };\n\
         void() v = { f3(1, 2, x ? fa[k] : fa[i]); };\n\
         void() w = { fa[1] = fa[k]; f3(1, 2, fa[1]); };\n";
    let report = fteqcc_report(source.as_bytes());
    assert_eq!(report.lowered, 3, "{report:?}");
}

// spec FTEF-32.35: a function with `...NAME` takes its named parameters' number from
// `__va_count` into NAME first, and each call of it stores its arguments' count, the trailing
// defaults it passes included, to `__va_count` after every argument and before the call.
#[test]
fn a_counted_variadic_call_passes_its_count() {
    let p = fte_progs(
        "float() g = { return 4; };\n\
         float f(float a, float b = 5, ...count) = { return count; };\n\
         void() main = { f(1); f(1, 2, 3); f(1, g()); };\n",
    );
    let count = global(&p, "__va_count");
    let (one, two, three, five) = (
        immediate(&p, 1.0),
        immediate(&p, 2.0),
        immediate(&p, 3.0),
        immediate(&p, 5.0),
    );
    let f = body(&p, "f");
    let local = f[0].c;
    assert_eq!(f[0], st(SubF, count, two, local));
    assert_eq!(f[1].op, u32::from(StoreV.number()));
    assert_eq!(f[25], st(Opcode::Return, local, 0, 0));
    let main = body(&p, "main");
    let g = global(&p, "g");
    let f = global(&p, "f");
    let expected = [
        st(StoreF, one, 4, 0),
        st(StoreF, five, 7, 0),
        st(StoreF, two, count, 0),
        st(Call2, f, 0, 0),
        st(StoreF, one, 4, 0),
        st(StoreF, two, 7, 0),
        st(StoreF, three, 10, 0),
        st(StoreF, three, count, 0),
        st(Opcode::Call3, f, 0, 0),
        st(Opcode::Call0, g, 0, 0),
        st(StoreF, one, 4, 0),
        st(StoreF, 1, 7, 0),
        st(StoreF, two, count, 0),
        st(Call2, f, 0, 0),
        st(Done, 0, 0, 0),
    ];
    assert_eq!(main, expected);
}

// spec FTEF-32.35: a function with `...` and no name is passed no count.
#[test]
fn an_uncounted_variadic_call_passes_no_count() {
    let p = fte_progs("float f(float a, ...) = { return a; };\nvoid() main = { f(1, 2); };\n");
    assert!(
        !p.global_defs
            .iter()
            .any(|d| string(&p, d.s_name) == "__va_count")
    );
    assert_eq!(body(&p, "main")[2].op, u32::from(Call2.number()));
}

/// The statements a variadic function `g` of one named parameter, compiled with `pragma`
/// before `source`, has after copying its 24 slots to its `__va_list` (FTE-18.6).
fn after_copies(pragma: &str, source: &str) -> (ProgsFile, Vec<Statement>) {
    let p = fte_progs(&format!("{pragma}\n{source}"));
    let g = body(&p, "g").split_off(24);
    (p, g)
}

// spec FTEF-32.36: on id's target `...(i, T)` calls `ArrayGet*__va_list` at `i * 3`
// divided by 3, stored to the getter's parameter, and its value is `RETURN`; a constant
// index folds to the element's number
#[test]
fn a_variadic_argument_on_ids_target_is_the_getters() {
    let (p, g) = after_copies(
        "",
        "float i;\nfloat(float a, ...) g = { return ...(i, float); };",
    );
    let three = immediate(&p, 3.0);
    assert_eq!(
        statement_names(&g),
        ["MUL_F", "DIV_F", "CALL1", "RETURN", "DONE"]
    );
    assert_eq!((g[0].a, g[0].b), (global(&p, "i"), three));
    assert_eq!(g[1], st(DivF, g[0].c, three, 4));
    assert_eq!(g[2].a, global(&p, "ArrayGet*__va_list"));
    assert_eq!(g[3].a, 1);
    let (p, g) = after_copies("", "float(float a, ...) g = { return ...(1, float); };");
    assert_eq!(g[0], st(StoreF, immediate(&p, 1.0), 4, 0));
    assert_eq!(statement_names(&g[1..]), ["CALL1", "RETURN", "DONE"]);
}

// spec FTEF-32.36: on FTE's target `...(i, T)` is `OP_LOADA_*` of `__va_list` at `i * 3` made
// an integer, a constant index folded to an integer immediate, and an integer index scaled by
// `OP_MUL_I`
#[test]
fn a_variadic_argument_on_ftes_target_is_loada() {
    let pragma = "#pragma target fte";
    let (p, g) = after_copies(
        pragma,
        "float i; string s;\nvoid(float a, ...) g = { s = ...(i, string); };",
    );
    assert_eq!(statement_names(&g), ["MUL_F", "CONV_FI", "LOADA_S", "DONE"]);
    assert_eq!(g[1].a, g[0].c);
    assert_eq!(
        (g[2].a, g[2].b, g[2].c),
        (global(&p, "__va_list"), g[1].c, global(&p, "s"))
    );
    let (p, g) = after_copies(pragma, "float(float a, ...) g = { return ...(1, float); };");
    assert_eq!(statement_names(&g), ["LOADA_F", "RETURN", "DONE"]);
    assert_eq!(g[0].b, immediate_int(&p, 3));
    let (p, g) = after_copies(
        pragma,
        "int i;\nfloat(float a, ...) g = { return ...(i, float); };",
    );
    assert_eq!(statement_names(&g), ["MUL_I", "LOADA_F", "RETURN", "DONE"]);
    assert_eq!(g[0].b, immediate_int(&p, 3));
}

// spec FTEF-32.36: on DarkPlaces' target `...(i, T)` is `OP_GLOAD_*` of `__va_list`'s first
// global's number plus `i * 3` made an integer, a vector by the getter; a constant index is
// added as the integer it is, where FTEQCC adds the float's bits
#[test]
fn a_variadic_argument_on_darkplaces_target_is_gload() {
    let pragma = "#pragma target dp";
    let (_, g) = after_copies(
        pragma,
        "float i;\nfloat(float a, ...) g = { return ...(i, float); };",
    );
    assert_eq!(
        statement_names(&g),
        ["MUL_F", "CONV_FI", "ADD_I", "GLOAD_F", "RETURN", "DONE"]
    );
    assert_eq!((g[2].b, g[3].a), (g[1].c, g[2].c));
    let (p, g) = after_copies(pragma, "float(float a, ...) g = { return ...(1, float); };");
    assert_eq!(statement_names(&g), ["ADD_I", "GLOAD_F", "RETURN", "DONE"]);
    assert_eq!(g[0].b, immediate_int(&p, 3));
    let (p, g) = after_copies(
        pragma,
        "float i; vector v;\nvoid(float a, ...) g = { v = ...(i, vector); };",
    );
    assert_eq!(
        statement_names(&g),
        ["MUL_F", "DIV_F", "CALL1", "STORE_V", "DONE"]
    );
    assert_eq!(g[2].a, global(&p, "ArrayGet*__va_list"));
}

// spec FTEF-32.36: on Hexen II's target `...(i, T)` is `OP_FETCH_GBL_*` of `__va_list` at the
// float `i * 3`, a vector's divided by 3 first
#[test]
fn a_variadic_argument_on_hexen2s_target_is_fetched() {
    let pragma = "#pragma target hexen2";
    let (p, g) = after_copies(
        pragma,
        "float i; vector v;\nvoid(float a, ...) g = { v = ...(i, vector); };",
    );
    assert_eq!(
        statement_names(&g),
        ["MUL_F", "DIV_F", "FETCH_GBL_V", "DONE"]
    );
    assert_eq!(
        (g[2].a, g[2].b, g[2].c),
        (global(&p, "__va_list"), g[1].c, global(&p, "v"))
    );
    let (p, g) = after_copies(pragma, "float(float a, ...) g = { return ...(1, float); };");
    assert_eq!(statement_names(&g), ["FETCH_GBL_F", "RETURN", "DONE"]);
    assert_eq!(g[0].b, immediate(&p, 3.0));
}

// spec FTEF-32.37: a callee in parentheses is the function they hold, and a comma's last
// operand the function, its operands before it run first; the function is loaded before the
// arguments
#[test]
fn a_callee_in_parentheses_or_after_a_comma_is_called() {
    let p = fte_progs(
        "entity e; .void(entity) th; entity(entity x) h = #2; float k;\n\
         void() f = { (k = 1, e.th)(h(e)); };\nvoid() g = { (e.th)(e); };\n",
    );
    let (e, th, h) = (global(&p, "e"), global(&p, "th"), global(&p, "h"));
    let f = body(&p, "f");
    assert_eq!(f[0], st(StoreF, immediate(&p, 1.0), global(&p, "k"), 0));
    assert_eq!(f[1].op, u32::from(Opcode::LoadFnc.number()));
    assert_eq!((f[1].a, f[1].b), (e, th));
    assert_eq!(
        f[2..],
        [
            st(StoreF, e, 4, 0),
            st(Call1, h, 0, 0),
            st(StoreF, 1, 4, 0),
            st(Call1, f[1].c, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
    let g = body(&p, "g");
    assert_eq!(
        g[1..],
        [
            st(StoreF, e, 4, 0),
            st(Call1, g[0].c, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-32.38: a body's parameters are its first locals by position, so a prototype that
// left them unnamed still copies the slots past the engine's eight into the body's own names
#[test]
fn a_body_after_an_unnamed_prototype_takes_its_parameters_by_position() {
    let compiled = |prototype: &str| {
        let source = format!(
            "typedef vector WepSet; float g;\n{prototype}\n\
             void Wd(entity p, WepSet w, vector a, vector b, float c, float d, float e, \
             float f, float co, float vo) {{ g = co + vo; }}\n"
        );
        body(&fte_progs(&source), "Wd")
    };
    let prototyped = compiled(
        "void Wd(entity, WepSet, vector, vector, float, float, float, float, float, float);",
    );
    assert_eq!(prototyped.len(), 4, "{prototyped:?}");
    assert_eq!(prototyped, compiled(""));
}

// spec FTEF-32.39: a callee that names no function is the value its expression makes, made
// before the arguments, and the call calls it; the conditional's arms store as FTEQCC's do
#[test]
fn a_conditional_callee_is_called_as_its_value() {
    let p = fte_progs(
        "void(float x) sa = {}; void(float x) sb = {}; float q;\n\
         void() t = { (q ? sa : sb)(1); };\n",
    );
    let t = body(&p, "t");
    let made = t[1].b;
    assert_eq!(t[1], st(StoreF, global(&p, "sa"), made, 0), "{t:?}");
    assert_eq!(
        t[3],
        st(Opcode::StoreFnc, global(&p, "sb"), made, 0),
        "{t:?}"
    );
    assert_eq!(t[5], st(Call1, made, 0, 0), "{t:?}");
}
