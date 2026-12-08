// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-26 Constant arithmetic: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-26.

use qc_progs::Op;
use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{And, BitAnd, Call1, Done, IfNot, StoreF, StoreS, StoreV};

use crate::ir::Name;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{opcodes, ops};
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{body, fte_progs, global, immediate, st, string, words};

// FTEF-26.12: an operand the model knows only as opaque decides no folding, and its statement
// is generated: a store of a global array's element at a constant index
#[test]
fn a_generated_store_of_an_opaque_value_is_a_statement() {
    let source = "string face; string fb[2] = {\"a\", \"b\"}; void() t = { face = fb[1]; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let generated = index.code(def("t")).statements();
    assert_eq!(generated[0].op, Op::StoreS);
    assert_eq!(generated[0].a, Some(Name::Def(def("fb"), 1)));
}

// spec FTEF-26.13, FTEF-26.14: a component of a vector literal is a constant, so an index
// `('7 16384 3'.y) & 1` folds and the store is to the element's global with no setter
#[test]
fn a_vector_literals_component_is_a_constant_index() {
    let p = fte_progs(
        "void(string e) error = #10;\nstring sarr[3]; string s;\nvoid() t = { \
         sarr[(('7 16384 3').y) & 1] = s; };\n",
    );
    let (s, sarr) = (global(&p, "s"), global(&p, "sarr"));
    assert_eq!(
        body(&p, "t"),
        [st(Opcode::StoreS, s, sarr, 0), st(Done, 0, 0, 0)]
    );
    assert!(
        p.functions
            .iter()
            .all(|f| !string(&p, f.s_name).starts_with("ArraySet"))
    );
}

// spec FTEF-26.2: with both operands constant the arithmetic opcodes fold, as FTEQCC's
// default `opt_constantarithmatic` does, reading a named constant
// with QCC_SRef_EvalConst
// spec FTEF-31.10: the folded constant index is the element's global, so no ArrayGet* is made
#[test]
fn a_constant_arithmetic_index_folds_and_needs_no_accessor() {
    // `base` has a float index 0 (a file-level initialised non-var is a constant, FTEF-19.3),
    // so `s[base + 2]` folds to `s[2]` and reads the element directly, as FTEQCC does with
    // `opt_constantarithmatic` on, its default.
    let p = fte_progs(
        "float base = 0;\nstring s[] = { \"a\", \"b\", \"c\", \"d\" };\nstring r;\n\
         void() t = { r = s[base + 2]; };\n",
    );
    let (s, r) = (global(&p, "s"), global(&p, "r"));
    assert_eq!(
        body(&p, "t"),
        [st(StoreS, s + 2, r, 0), st(Done, 0, 0, 0)],
        "the index folds to 2 and the element is read directly"
    );
    // No getter is generated, since no subscript needs a runtime index.
    assert!(
        p.global_defs
            .iter()
            .all(|d| string(&p, d.s_name) != "ArrayGet*s"),
        "a constant-folding index makes no ArrayGet* accessor"
    );
}

// spec FTEF-26.2: an arithmetic operator of two constants folds to the constant of its value,
// computed in f32 as the opcode computes it: each product and sum rounded in turn, the dot
// product `(a0*b0 + a1*b1) + a2*b2`; the store of it is the function's one statement
#[test]
fn constant_arithmetic_folds_to_its_value() {
    for (expr, value) in [
        ("0.1 + 0.2", 0.1_f32 + 0.2_f32),
        ("3 - 5", -2.0),
        ("0.1 * 3", 0.1_f32 * 3.0),
        ("1 / 3", 1.0_f32 / 3.0),
        ("'0.1 2 3' * '0.7 5 6'", (0.1_f32 * 0.7 + 10.0) + 18.0),
        // `(1e8 + -1e8) + 1` is 1; summed from the right, `-1e8 + 1` rounds to `-1e8`.
        ("'10000 10000 1' * '10000 -10000 1'", 1.0),
    ] {
        let p = fte_progs(&format!("float r;\nvoid() f = {{ r = {expr}; }};\n"));
        let f = body(&p, "f");
        assert_eq!(opcodes(&f), ops(&[StoreF, Done]), "{expr}");
        assert_eq!(words(&p, f[0].a, 1), [value.to_bits()], "{expr}");
    }
    for (expr, value) in [
        ("'1 2 3' + '0.5 0.5 0.5'", [1.5_f32, 2.5, 3.5]),
        ("'1 2 3' - '0.1 1 1'", [1.0 - 0.1, 1.0, 2.0]),
        ("0.1 * '1 2 3'", [0.1, 0.2, 0.1 * 3.0]),
        ("'1 2 3' * 0.1", [0.1, 0.2, 3.0 * 0.1]),
    ] {
        let p = fte_progs(&format!("vector v;\nvoid() f = {{ v = {expr}; }};\n"));
        let f = body(&p, "f");
        assert_eq!(opcodes(&f), ops(&[StoreV, Done]), "{expr}");
        assert_eq!(words(&p, f[0].a, 3), value.map(f32::to_bits), "{expr}");
    }
}

// spec FTEF-26.15: a fold with one constant frees the operand it drops, a call's value
// among them, so no later clobber copies it
#[test]
fn a_fold_frees_the_calls_value_it_drops() {
    let p = fte_progs(
        "float() bar = #5; void() g = #8; float x;\n\
         void() t = { (x = bar()) && 0; g(); x = (0 && bar()); g(); x = (bar() && 0); g();\n\
         x = (0 & bar()); g(); x = (1 || bar()); g(); };\n",
    );
    let (bar, g, x) = (global(&p, "bar"), global(&p, "g"), global(&p, "x"));
    let (zero, one) = (immediate(&p, 0.0), immediate(&p, 1.0));
    assert_eq!(
        body(&p, "t"),
        [
            st(Opcode::Call0, bar, 0, 0),
            st(StoreF, 1, x, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Opcode::Call0, bar, 0, 0),
            st(StoreF, zero, x, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Opcode::Call0, bar, 0, 0),
            st(StoreF, zero, x, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Opcode::Call0, bar, 0, 0),
            st(StoreF, zero, x, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Opcode::Call0, bar, 0, 0),
            st(StoreF, one, x, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-26.3: a float field passed to an `int` parameter is `ftoi`'s field argument,
// loaded straight into the first slot, the conversion's value then stored to the slot
#[test]
fn a_float_field_of_an_int_parameter_is_converted_through_ftoi() {
    let p = fte_progs(
        "int(float f) ftoi = #9; void(int n) f = #10; .float cnt; entity e; float x;\n\
         void() t = { f(e.cnt); f(x); };\n",
    );
    let (ftoi, f, e, x) = (
        global(&p, "ftoi"),
        global(&p, "f"),
        global(&p, "e"),
        global(&p, "x"),
    );
    assert_eq!(
        body(&p, "t"),
        [
            st(Opcode::LoadF, e, global(&p, "cnt"), 4),
            st(Call1, ftoi, 0, 0),
            st(StoreF, 1, 4, 0),
            st(Call1, f, 0, 0),
            st(StoreF, x, 4, 0),
            st(Call1, ftoi, 0, 0),
            st(StoreF, 1, 4, 0),
            st(Call1, f, 0, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-26.14: BITOR_F, BITAND_F, EQ_F and NE_F of two constants fold, a named constant
// counting, as do AND_F and OR_F, and a constant vector's component is a constant
#[test]
fn bit_operators_and_comparisons_of_two_constants_fold() {
    let p = fte_progs(
        "float x; vector k = '1 2 3'; const float K1 = 5;\n\
         void() t = { x = 3 | 4; x = 7 & 5; x = 3 == 3; x = 3 == 4; x = x & (1 | 2);\n\
         x = 16 * k_y; x = (1 && 2); x = (0 || 0); x = (K1 != 65536) & 1; x = K1 != 5; };\n",
    );
    let x = global(&p, "x");
    let store = |f: f32| st(StoreF, immediate(&p, f), x, 0);
    assert_eq!(
        body(&p, "t"),
        [
            store(7.0),
            store(5.0),
            store(1.0),
            store(0.0),
            st(BitAnd, x, immediate(&p, 3.0), x),
            store(32.0),
            store(1.0),
            store(0.0),
            store(1.0),
            store(0.0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-26.15: with one float constant operand the identities fold to the other operand,
// `0 & x` and `&&` with a false constant to 0, `||` with a true constant on the left to 1 and
// with one on the right not at all
#[test]
fn identities_with_one_constant_fold_to_the_other_operand() {
    let p = fte_progs(
        "float x, y;\n\
         void() t = { x = 0 + x; x = 0 | y; x = 1 * y; x = y + 0; x = y - 0; x = y | 0;\n\
         x = y * 1; x = y / 1; x = 0 & y; };\n\
         void() u = { x = (y && 0); x = (y || 1); x = (0 && y); x = (1 || y); x = (1 && y);\n\
         x = (y && 1); x = (y || 0); };\n\
         void() w = { if (y && 0) x = 1; else x = 2; if (y || 1) x = 3; };\n",
    );
    let (x, y) = (global(&p, "x"), global(&p, "y"));
    let (zero, one) = (immediate(&p, 0.0), immediate(&p, 1.0));
    let mut expected = vec![st(StoreF, x, x, 0)];
    expected.extend(std::iter::repeat_n(st(StoreF, y, x, 0), 7));
    expected.extend([st(StoreF, zero, x, 0), st(Done, 0, 0, 0)]);
    assert_eq!(body(&p, "t"), expected);
    assert_eq!(
        body(&p, "u"),
        [
            st(StoreF, zero, x, 0),
            st(Opcode::Or, y, one, x),
            st(StoreF, zero, x, 0),
            st(StoreF, one, x, 0),
            st(And, one, y, x),
            st(And, y, one, x),
            st(Opcode::Or, y, zero, x),
            st(Done, 0, 0, 0)
        ]
    );
    let w = body(&p, "w");
    assert_eq!(
        w,
        [
            st(StoreF, immediate(&p, 2.0), x, 0),
            st(Opcode::Or, y, one, w[1].c),
            st(IfNot, w[1].c, 2, 0),
            st(StoreF, immediate(&p, 3.0), x, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-26.3: `!` of a float or vector constant folds to the float, `!` of a string
// constant does not
#[test]
fn not_of_a_constant_folds() {
    let p = fte_progs(
        "float f; string s;\nvoid() t = { f = !0.117; f = !0; f = !'1 0 0'; f = !'0 0 0'; \
         f = !\"x\"; };\n",
    );
    let f = global(&p, "f");
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, immediate(&p, 0.0), f, 0));
    assert_eq!(t[1], st(StoreF, immediate(&p, 1.0), f, 0));
    assert_eq!(t[2], st(StoreF, immediate(&p, 0.0), f, 0));
    assert_eq!(t[3], st(StoreF, immediate(&p, 1.0), f, 0));
    assert_eq!(t[4].op, u32::from(Opcode::NotS.number()));
    assert_eq!(t[4].c, f);
}

// spec FTEF-26.3: `0 & b` is 0 once `b` is emitted, so `!` of it, a builtin of it and a
// component or an element of a vector of it fold to their constants and still call `g`
#[test]
fn a_fold_keeps_the_calls_of_its_operands() {
    let p = fte_progs(
        "float f; vector v; float() g = { return 1; }; float(float v) floor = #37;\n\
         void() t = { f = !(0 & g()); f = floor(0 & g()); f = [0 & g(), 0, 0].x; \
         f = [0 & g(), 0, 0][0]; f = '0 0 0'.x; };\n",
    );
    let (f, g) = (global(&p, "f"), global(&p, "g"));
    let t = body(&p, "t");
    let calls = t
        .iter()
        .filter(|s| s.op == u32::from(Opcode::Call0.number()) && s.a == g)
        .count();
    assert_eq!(calls, 4, "{t:?}");
    let stores: Vec<_> = t
        .iter()
        .filter(|s| s.op == u32::from(StoreF.number()) && s.b == f)
        .map(|s| s.a)
        .collect();
    // A component and an element of the vector are the word `'0 0 0'.x` stores.
    assert_eq!(stores.len(), 5, "{t:?}");
    assert_eq!(stores[2], stores[4], "{t:?}");
    assert_eq!(stores[3], stores[4], "{t:?}");
    assert_eq!(
        stores[..2],
        [immediate(&p, 1.0), immediate(&p, 0.0)],
        "{t:?}"
    );
}

// spec FTEF-26.14: a `switch` on a constant compares it with each case by an `EQ_F` that folds,
// as the check emits it.
#[test]
fn switches_on_a_constant_lower() {
    let report = fteqcc_report(
        b"float g;\nvoid() t = { switch (5) { case 5: g = 1; break; case 6: g = 2; break; \
          default: g = 3; } };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
}
