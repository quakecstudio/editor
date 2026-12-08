// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-19 Further operators: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-19.

use qc_progs::Op;
use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{
    AddF, And, BitAnd, BitOr, Call2, DivF, Done, MulF, MulV, MulVf, StoreF, StoreV, SubF, SubV,
};

use crate::ir::{Immediate, ImmediateKind, Name};
use crate::tests;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{opcodes, ops};
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{body, fte_progs, global, immediate, immediate_vector, st};

// FTE-19.8, FTEF-27.27: an int converted to a float by the program's itof is the helper's
// call of the value, which the assignment then stores from the return global
#[test]
fn a_generated_conversion_calls_its_helper() {
    let source = "float(__int i) itof = #0; float b; void(__int x) t = { b = x; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let statements: Vec<_> = index
        .code(def("t"))
        .statements()
        .iter()
        .map(|s| (s.op, s.a, s.b))
        .collect();
    assert_eq!(
        statements[..3],
        [
            (
                Op::StoreF,
                Some(Name::Def(def("x"), 0)),
                Some(Name::Parameter(0))
            ),
            (Op::Call1, Some(Name::Def(def("itof"), 0)), None),
            (Op::StoreF, Some(Name::Return), Some(Name::Def(def("b"), 0))),
        ]
    );
}

// FTE-19.4, FTEF-29.13: `++x` folds its store into the step. FTEF-3.6: an integer literal
// such as `0i` is named by its own constant, which the one table of constants shares with a
// float of its bits
#[test]
fn a_generated_prefix_folds_and_an_integer_literal_names_its_constant() {
    let source = "float a; var void() g; void() t = { ++a; g = 0i; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let generated = index.code(def("t")).statements();
    assert_eq!(
        (generated[0].op, generated[0].c),
        (Op::AddF, Some(Name::Def(def("a"), 0)))
    );
    let zero = Name::Immediate(Immediate {
        kind: ImmediateKind::Integer,
        words: [0, 0, 0],
    });
    assert_eq!(generated[1].a, Some(zero));
}

// spec FTE-19.7: `a ^ b` is `(a & ~b) | (b & ~a)`, each `~x` as `-1 - x`; `^=` stores it
#[test]
fn xor_is_emulated() {
    let p = fte_progs("float a, b, c;\nvoid() t = { c = a ^ b; a ^= b; };\n");
    let (a, b, c) = (global(&p, "a"), global(&p, "b"), global(&p, "c"));
    let minus_one = immediate(&p, -1.0);
    let t = body(&p, "t");
    assert_eq!(t[0], st(SubF, minus_one, b, t[0].c));
    assert_eq!(t[1], st(BitAnd, a, t[0].c, t[1].c));
    assert_eq!(t[2], st(SubF, minus_one, a, t[2].c));
    assert_eq!(t[3], st(BitAnd, b, t[2].c, t[3].c));
    // FTEF-29.13: the last operator writes `c`, as the pinned FTEQCC writes it.
    assert_eq!(t[4], st(BitOr, t[1].c, t[3].c, c));
    assert_eq!(
        opcodes(&t[5..]),
        ops(&[SubF, BitAnd, SubF, BitAnd, BitOr, Done])
    );
    assert_eq!(t[9].c, a);
}

// spec FTE-19.8: `a % b` is `a - b * (a/b | a/b)` without a `mod` function
#[test]
fn modulo_is_emulated() {
    let p = fte_progs("float a, b, c;\nvoid() t = { c = a % b; };\n");
    let (a, b) = (global(&p, "a"), global(&p, "b"));
    let t = body(&p, "t");
    assert_eq!(t[0], st(DivF, a, b, t[0].c));
    assert_eq!(t[1], st(BitOr, t[0].c, t[0].c, t[1].c));
    assert_eq!(t[2], st(MulF, b, t[1].c, t[2].c));
    // FTEF-29.13: the subtraction writes `c`, as the pinned FTEQCC writes it.
    assert_eq!(t[3], st(SubF, a, t[2].c, global(&p, "c")));
}

// spec FTE-19.8: `a % b` calls the program's `mod(a, b)` when it defines one
#[test]
fn modulo_calls_mod() {
    let p = fte_progs(
        "float(float v, float m) mod = { return v; };\nfloat a, b, c;\nvoid() t = { c = a % b; };\n",
    );
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, global(&p, "a"), 4, 0),
            st(StoreF, global(&p, "b"), 7, 0),
            st(Call2, global(&p, "mod"), 0, 0),
            st(StoreF, 1, global(&p, "c"), 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-19.9: `v / f` is `v * (1 / f)`
#[test]
fn vector_division_is_emulated() {
    let p = fte_progs("vector v, r;\nfloat f;\nvoid() t = { r = v / f; };\n");
    let t = body(&p, "t");
    assert_eq!(t[0], st(DivF, immediate(&p, 1.0), global(&p, "f"), t[0].c));
    // FTEF-29.13: the product writes `r`, as the pinned FTEQCC writes it.
    assert_eq!(t[1], st(MulVf, global(&p, "v"), t[0].c, global(&p, "r")));
}

// spec FTE-19.4: `-x` is `0 - x`, of a vector `'0 0 0' - v`; `~x` is `-1 - x`; `++x` stores
// `x + 1` and is it
#[test]
fn prefix_operators_are_subtractions_and_stores() {
    let p =
        fte_progs("float a, b;\nvector v, w;\nvoid() t = { b = -a; w = -v; b = ~a; b = ++a; };\n");
    let (a, b, v) = (global(&p, "a"), global(&p, "b"), global(&p, "v"));
    let t = body(&p, "t");
    // FTEF-29.13: each operator writes its target, as the pinned FTEQCC writes them.
    assert_eq!(t[0], st(SubF, immediate(&p, 0.0), a, b));
    assert_eq!((t[1].op, t[1].b), (u32::from(SubV.number()), v));
    assert_eq!(t[2], st(SubF, immediate(&p, -1.0), a, b));
    assert_eq!(t[3], st(AddF, a, immediate(&p, 1.0), a));
    assert_eq!(t[4], st(StoreF, a, b, 0));
}

// spec FTE-19.10: `v && a` is the vector's MUL_V with itself, then AND
#[test]
fn logic_of_a_vector_is_its_dot_product() {
    let p = fte_progs("vector v;\nfloat a, b;\nvoid() t = { if (v && a) b = 1; };\n");
    let (v, a) = (global(&p, "v"), global(&p, "a"));
    let t = body(&p, "t");
    assert_eq!(t[0], st(MulV, v, v, t[0].c));
    assert_eq!(t[1], st(And, t[0].c, a, t[1].c));
}

// spec FTE-19.1: `a op= b` stores `a op b` to `a`; `&~=` stores `a - (a & b)`, each operator
// writing `a` (FTEF-29.13)
#[test]
fn compound_assignments_store_back() {
    let p = fte_progs("float a, b;\nvoid() t = { a += b; a &~= b; };\n");
    let (a, b) = (global(&p, "a"), global(&p, "b"));
    let t = body(&p, "t");
    // FTEF-29.13: each store folds into its operator, as the pinned FTEQCC writes them.
    assert_eq!(t[0], st(AddF, a, b, a));
    assert_eq!(t[1], st(BitAnd, a, b, t[1].c));
    assert_eq!(t[2], st(SubF, a, t[1].c, a));
}

// spec FTE-19.4: `--x` stores `x - 1`; `~v` is `'-1 -1 -1' - v`
#[test]
fn prefix_decrement_and_vector_not() {
    let p = fte_progs("float a;\nvector v, w;\nvoid() t = { --a; w = ~v; };\n");
    let t = body(&p, "t");
    // FTEF-29.13: each operator writes its target, as the pinned FTEQCC writes them.
    let a = global(&p, "a");
    assert_eq!(t[0], st(AddF, a, immediate(&p, -1.0), a));
    let minus = tests::immediate_vector(&p, [-1.0; 3]);
    assert_eq!(t[1], st(SubV, minus, global(&p, "v"), global(&p, "w")));
}

// spec FTE-19.1: each `op=` stores its operator's result back
#[test]
fn each_compound_assignment_uses_its_operator() {
    let p = fte_progs("float a, b;\nvoid() t = { a -= b; a *= b; a /= b; a &= b; a |= b; };\n");
    assert_eq!(
        opcodes(&body(&p, "t")),
        ops(&[SubF, MulF, DivF, BitAnd, BitOr, Done])
    );
}

// spec FTE-19.11: a shift of two constants folds, each truncated to an int
#[test]
fn a_shift_of_constants_folds() {
    let p = fte_progs("float x;\nvoid() t = { x = 1 << 23; x = 255.9 >> 4; };\n");
    let t = body(&p, "t");
    assert_eq!(
        t[0],
        st(StoreF, immediate(&p, 8_388_608.0), global(&p, "x"), 0)
    );
    assert_eq!(t[1], st(StoreF, immediate(&p, 15.0), global(&p, "x"), 0));
}

// spec FTE-19.11: a shift by a value is floor(a * pow(2, b)) with the program's pow and floor,
// and `>>` divides
#[test]
fn a_shift_by_a_value_is_floor_of_a_power() {
    let p = fte_progs(
        "float(float a, float b) pow = #1;\nfloat(float a) floor = #2;\nfloat x, n;\n\
         void() t = { x = 3 << n; x = 3 >> n; };\n",
    );
    let (pow, floor) = (global(&p, "pow"), global(&p, "floor"));
    let (three, n) = (immediate(&p, 3.0), global(&p, "n"));
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, immediate(&p, 2.0), 4, 0));
    assert_eq!(t[1], st(StoreF, n, 7, 0));
    assert_eq!(t[2], st(Call2, pow, 0, 0));
    // FTE-18.12: the product is written straight to the slot, no STORE_F.
    assert_eq!(t[3], st(MulF, three, 1, 4));
    assert_eq!(t[4], st(Opcode::Call1, floor, 0, 0));
    assert_eq!(t[5], st(StoreF, 1, global(&p, "x"), 0));
    assert_eq!(t[9], st(DivF, three, 1, 4));
}

// spec FTE-19.11: with no pow, a shift by a value calls bitshift, `>>` with the count negated
#[test]
fn a_shift_without_pow_calls_bitshift() {
    let p = fte_progs(
        "float(float a, float b) bitshift = #1;\nfloat x, n;\nvoid() t = { x = 3 >> n; };\n",
    );
    let t = body(&p, "t");
    assert_eq!(t[0], st(SubF, immediate(&p, 0.0), global(&p, "n"), t[0].c));
    assert_eq!(t[1], st(StoreF, immediate(&p, 3.0), 4, 0));
    assert_eq!(t[2], st(StoreF, t[0].c, 7, 0));
    assert_eq!(t[3], st(Call2, global(&p, "bitshift"), 0, 0));
}

// spec FTE-19.12: `v & w` of vectors is BITAND_F of each component into a vector temporary, and
// `v ^ w` is `(v & ~w) | (w & ~v)` with each `~` as SUB_V from '-1 -1 -1'
#[test]
fn vector_bit_operators_work_by_component() {
    let p = fte_progs("vector v, w, r;\nvoid() t = { r = v & w; r = v ^ w; };\n");
    let (v, w) = (global(&p, "v"), global(&p, "w"));
    let t = body(&p, "t");
    let c = t[0].c;
    for i in 0..3 {
        let s = t[usize::try_from(i).unwrap()];
        assert_eq!(s, st(BitAnd, v + i, w + i, c + i));
    }
    assert_eq!(t[3], st(StoreV, c, global(&p, "r"), 0));
    let minus_one = immediate_vector(&p, [-1.0; 3]);
    assert_eq!(t[4], st(SubV, minus_one, w, t[4].c));
    assert_eq!(t[5], st(BitAnd, v, t[4].c, t[5].c));
    assert_eq!(t[8], st(SubV, minus_one, v, t[8].c));
    assert_eq!(t[12].op, u32::from(BitOr.number()));
}

// spec FTE-19.13: `random(a)` is `random()` called and MUL_F of its value and `a`;
// `random(a, b)` is SUB_F of `b` and `a`, MUL_F of the value and that, and ADD_F of `a`
#[test]
fn random_with_arguments_scales_a_bare_random() {
    let p = fte_progs(
        "float() random = #7;\nfloat x, y;\n\
         void() t = { x = random(y); x = random(x, y); x = random(y) + y; };\n",
    );
    let (random, x, y) = (global(&p, "random"), global(&p, "x"), global(&p, "y"));
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Opcode::Call0, random, 0, 0),
            st(MulF, 1, y, x),
            st(Opcode::Call0, random, 0, 0),
            st(SubF, y, x, t[3].c),
            st(MulF, 1, t[3].c, t[4].c),
            st(AddF, t[4].c, x, x),
            st(Opcode::Call0, random, 0, 0),
            st(MulF, 1, y, t[7].c),
            st(AddF, t[7].c, y, x),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-19.8: with a `mod` function, `a % b` is a call of it, each operand stored to its
// parameter and the value its return, as the semantic model lowered it
#[test]
fn a_remainder_calls_the_programs_mod() {
    let p = fte_progs(
        "float(float a, float b) mod = { return a; };\nfloat x; float y;\n\
         void() t = { x = x % y; };\n",
    );
    let (x, y, m) = (global(&p, "x"), global(&p, "y"), global(&p, "mod"));
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, x, 4, 0),
            st(StoreF, y, 7, 0),
            st(Call2, m, 0, 0),
            st(StoreF, 1, x, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-19.12: a vector `&` or `|` with no opcode of its own on the target is each word's
// float opcode into a vector temporary taken before its words are written, which the store
// then copies
// spec FTE-21.8: once the store has read it, the next vector takes the same shared slot, and
// a vector made from it takes another
#[test]
fn a_vector_bitwise_operator_writes_each_word_of_its_temporary() {
    let p = fte_progs("vector a, b, c;\nvoid() t = { c = a & b; c = (a | b) & a; };\n");
    let t = body(&p, "t");
    let (a, b, c) = (global(&p, "a"), global(&p, "b"), global(&p, "c"));
    assert_eq!(
        opcodes(&t),
        ops(&[
            BitAnd, BitAnd, BitAnd, StoreV, BitOr, BitOr, BitOr, BitAnd, BitAnd, BitAnd, StoreV,
            Done
        ])
    );
    let first = t[0].c;
    for word in 0..3 {
        let w = usize::try_from(word).unwrap();
        assert_eq!((t[w].a, t[w].b, t[w].c), (a + word, b + word, first + word));
        let or = t[4 + w].c;
        assert_eq!(or, first + word, "the next vector reuses the first's slot");
        assert_eq!((t[7 + w].a, t[7 + w].b), (or, a + word));
        assert_eq!(t[7 + w].c, first + 3 + word, "the and of it takes another");
    }
    assert_eq!((t[3].a, t[3].b), (first, c));
}

// spec FTE-19.12, FTE-18.13: a vector `&` of a call's value reads the return global word by
// word and frees it not, so the next statement's clobber copies the value out first
#[test]
fn a_call_value_read_word_by_word_is_copied_by_the_next_statement() {
    let p = fte_progs(
        "vector() f = #1;\nfloat() g = #2;\nvector v; float x;\nvoid() t = { v = v & f(); x = g(); };\n",
    );
    let (f, g, v, x) = (
        global(&p, "f"),
        global(&p, "g"),
        global(&p, "v"),
        global(&p, "x"),
    );
    let t = body(&p, "t");
    let and = t[1].c;
    assert_eq!(
        t,
        [
            st(Opcode::Call0, f, 0, 0),
            st(BitAnd, v, 1, and),
            st(BitAnd, v + 1, 2, and + 1),
            st(BitAnd, v + 2, 3, and + 2),
            st(StoreV, and, v, 0),
            st(StoreV, 1, t[5].b, 0),
            st(Opcode::Call0, g, 0, 0),
            st(StoreF, 1, x, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-19.8: a float `%` the target lacks is `a - b * (a/b | a/b)`, each step folding, or
// a call of the program's `mod` of the two when it defines one.
// spec FTE-19.7: a `~` the target lacks is `-1 - a` of its type, the -1 made where it is.
// spec FTE-19.11: an operator's helper is called with its operands stored to the parameters,
// the first folded into the statement that made it, or as the call's operands where the
// target has `OP_CALL1H`.
#[test]
fn remainder_and_complement_lower() {
    let emulated = "float g, h; vector v; float() r; const float K = 2;\n\
         void() t = { g = g % h; g = ~h; g = 7 % 3; g = ~3; g = (g + 1) % (h * 2); v = ~v; \
         g = g % 2; g = 0 % h; g = r() % h; g = ~-K; g = ~K; g = ~(1 + 2); g = (1 + 2) % 2; \
         g = -K % 2; g = 7 % -K; };\n";
    let helper = "float g, h; float() r; float(float a, float b) mod = { return a - b; };\n\
         void() t = { g = g % h; g = (g + 1) % h; g = r() % h; g = h % r(); g = 7 % 2; \
         g = r() % r(); g = g % h + r(); };\n";
    for pragma in [
        "",
        "#pragma target standard",
        "#pragma target fte",
        "#pragma target fte_5529",
        "#pragma target hexen2",
    ] {
        for (source, bodies) in [(emulated, 1), (helper, 2)] {
            let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
            assert_eq!(report.lowered, bodies, "{pragma}: {report:?}");
        }
    }
}

// spec FTE-19.10: `&&` and `||` read an operand of one word as it is, an integer, an unsigned
// integer, a pointer or an integer comparison's truth value as a float is, in a condition or as
// a value.
#[test]
fn integer_logic_lowers() {
    let source = "float g, f; int i, c; unsigned int u; int *p;\n\
         void() t1 = { if (i >= c || i < 0i) g = 1; };\n\
         void() t2 = { if (i >= 2 && i <= 28) g = 1; };\n\
         void() t3 = { g = (i >= c || i < 0i); }; void() t4 = { g = i && f; };\n\
         void() t5 = { g = f || i; }; void() t6 = { if (i && c) g = 2; };\n\
         void() t7 = { g = (u || i); }; void() t8 = { if (p && i) g = 1; };\n\
         void() t9 = { if (i || p) g = 1; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 9, "{pragma}: {report:?}");
        assert!(report.gaps.is_empty(), "{pragma}: {report:?}");
    }
}
