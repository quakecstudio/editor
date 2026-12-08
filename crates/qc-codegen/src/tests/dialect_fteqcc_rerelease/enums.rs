// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-15 enum: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-15.

use qc_progs::opcode::Opcode::{AddF, Done, Return, StoreF};

use crate::ir::{Immediate, ImmediateKind, Name};
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{global_words, opcodes, ops};
use crate::tests::{body, compile_fteqcc, fte_progs, global, immediate, st, string, words};

// spec FTE-15.8: an integer constant initialised by a number holds the integer, so read as a
// float it folds to the number, not to its float's bits read as an integer
#[test]
fn an_integer_constant_folds_to_its_number() {
    let source = "const __uint32 U = 3; const int I = -2; float g; void() t = { g = U; g = I; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let float = |value: f32| {
        Some(Name::Immediate(Immediate {
            kind: ImmediateKind::Float,
            words: [value.to_bits(), 0, 0],
        }))
    };
    let stored: Vec<_> = index.code(t).statements()[..2]
        .iter()
        .map(|s| s.a)
        .collect();
    assert_eq!(stored, [float(3.0), float(-2.0)]);
}

// spec FTE-15.9: a constant initialised with a literal is followed by the literal's IMMEDIATE
// record at its slot, and an enum item's IMMEDIATE record comes before the item's
#[test]
fn constants_and_enum_items_share_their_slot_with_an_immediate_record() {
    let p = fte_progs(
        "const float K0 = 1;\nenum { EN_A, EN_B = 3 };\nfloat x;\nvoid() t = { x = 1; x = 0; };\n",
    );
    let records: Vec<(String, i32)> = p
        .global_defs
        .iter()
        .map(|d| (string(&p, d.s_name), i32::try_from(d.ofs).unwrap()))
        .skip_while(|(name, _)| name != "K0")
        .take(7)
        .collect();
    let k0 = global(&p, "K0");
    assert_eq!(
        records,
        [
            ("K0".to_owned(), k0),
            ("IMMEDIATE".to_owned(), k0),
            ("IMMEDIATE".to_owned(), k0 + 1),
            ("EN_A".to_owned(), k0 + 1),
            ("IMMEDIATE".to_owned(), k0 + 2),
            ("EN_B".to_owned(), k0 + 2),
            ("x".to_owned(), k0 + 3),
        ]
    );
    let x = global(&p, "x");
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, k0, x, 0),
            st(StoreF, k0 + 1, x, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-15.5: each enum item is a constant global made in order with its value
#[test]
fn enum_items_are_initialised_globals_in_order() {
    let p = fte_progs("enum { A, B = 5, C };\n");
    let (a, b, c) = (global(&p, "A"), global(&p, "B"), global(&p, "C"));
    assert_eq!((b, c), (a + 1, a + 2));
    assert_eq!(
        words(&p, a, 3),
        [0.0_f32.to_bits(), 5.0_f32.to_bits(), 6.0_f32.to_bits()]
    );
}

// spec FTE-15.6: a named enum's type is its base type
#[test]
fn a_named_enum_is_its_base_type() {
    let p = fte_progs("enum E { A, B };\nfloat(E e) f = { return e + B; };\n");
    let f = body(&p, "f");
    assert_eq!(opcodes(&f), ops(&[AddF, Return, Done]));
    assert_eq!((f[0].a, f[0].b), (global(&p, "e"), global(&p, "B")));
}

// spec FTE-15.7: an `enum : int` item read as a float is its value converted
#[test]
fn an_int_enum_item_is_its_float_value() {
    let p = fte_progs("enum : int { A, B };\nfloat g;\nvoid() t = { g = B; };\n");
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, immediate(&p, 1.0), global(&p, "g"), 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-15.8: an integer global initialised by a number holds the integer
// spec FTE-15.7: an integer constant read as a float is its value converted
#[test]
fn an_integer_constant_holds_its_integer() {
    let p = fte_progs(
        "const __uint32 U = 3;\nconst int I = -2;\nfloat g;\nvoid() t = { g = U; g = I; };\n",
    );
    assert_eq!(global_words(&p, "U", 1), [3]);
    assert_eq!(
        global_words(&p, "I", 1),
        [u32::from_ne_bytes((-2_i32).to_ne_bytes())]
    );
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, immediate(&p, 3.0), global(&p, "g"), 0));
    assert_eq!(t[1], st(StoreF, immediate(&p, -2.0), global(&p, "g"), 0));
}

// spec FTE-15.5: a `typedef enum`'s items are constant globals with their values, as an `enum`'s
// are
// spec FTEF-19.10: an item's value that is an expression is folded, `(1<<4)` 16, so `~` of it
// folds too: `b &= ~EF_NODRAW` is `BITAND b, -17f, b`, as the pinned FTEQCC's `-Fwasm` writes it
#[test]
fn a_typedef_enum_item_is_its_folded_value() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nconst float EF_NODRAW = 16;\n\
         typedef enum { EF_NODRAW = (1<<4) } effects_t;\ntypedef enum { C = 5 } e_t;\nfloat b;\n\
         void t(void) { b &= ~EF_NODRAW; };\nvoid u(void) { b = C; };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let and = body(p, "t")[0];
    assert_eq!(and.op, u32::try_from(Op::BitandF.number()).unwrap());
    assert_eq!(
        (and.a, and.b, and.c),
        (global(p, "b"), immediate(p, -17.0), global(p, "b"))
    );
    let store = body(p, "u")[0];
    let word = p.globals[usize::try_from(store.a).unwrap()].bits();
    assert_eq!(word, 5.0_f32.to_bits());
}
