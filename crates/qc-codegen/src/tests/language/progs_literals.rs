// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-20 Literals and constants in the progs: the tests that pin `docs/spec/language.md`, section QC-20.

use qc_progs::opcode::Opcode::{StoreS, StoreV};

use crate::tests::fixtures::declarations::defs_named;
use crate::tests::{body, global, immediate_string, progs, st, string, words};

// spec QC-20.1, QC-20.3, QC-20.4: a literal is a global named `IMMEDIATE`; `0` and `-0` share
// one, holding the first met.
#[test]
fn zero_and_negative_zero_share_a_global() {
    let p = progs("float a;\nvoid() f = { a = -0; a = 0; };\n");
    let s = body(&p, "f");
    assert_eq!(s[0].a, s[1].a);
    assert_eq!(words(&p, s[0].a, 1), [(-0.0_f32).to_bits()]);
    assert_eq!(defs_named(&p, "IMMEDIATE"), [(2, 30)]);
}

// spec QC-20.2: a vector literal reuses a constant of equal components.
#[test]
fn a_vector_literal_reuses_an_equal_constant() {
    let p = progs("vector V = '1 2 3';\nvector w;\nvoid() f = { w = '1 2 3'; };\n");
    assert_eq!(
        body(&p, "f")[0],
        st(StoreV, global(&p, "V"), global(&p, "w"), 0)
    );
}

// spec QC-20.2: a vector literal reuses a constant only when all three components are equal.
#[test]
fn a_vector_literal_needs_every_component_equal() {
    let p = progs(
        "vector V = '1 2 3';\nvector w;\nvoid() f = { w = '1 2 4'; w = '1 5 3'; w = '7 2 3'; };\n",
    );
    let v = global(&p, "V");
    for s in &body(&p, "f")[..3] {
        assert_ne!(s.a, v);
    }
}

// spec QC-20.2: a literal reuses only a constant initialised before it.
#[test]
fn a_later_constant_is_not_reused() {
    let p = progs("float a;\nvoid() f = { a = 4; };\nfloat k = 4;\n");
    assert_ne!(body(&p, "f")[0].a, global(&p, "k"));
}

// spec QC-20.1, QC-20.5: a string literal's text is copied once, when its global is made.
#[test]
fn a_string_literal_is_copied_once() {
    let p = progs("string s;\nvoid() f = { s = \"y\"; s = \"y\"; s = \"a\\nb\\\"c\"; };\n");
    let s = body(&p, "f");
    assert_eq!(s[0], s[1]);
    assert_eq!(s[0].op, u32::from(StoreS.number()));
    let y = immediate_string(&p, "y");
    assert_eq!(s[0].a, y);
    let copies = p.strings.windows(2).filter(|w| w == b"y\0").count();
    assert_eq!(copies, 1);
    assert_eq!(immediate_string(&p, "a\nb\"c"), s[2].a);
}

// spec QC-20.6, QC-27.12, QC-27.18: a string initialiser holds the offset of its own text,
// where id's qcc stores the lexer's stale word; a later literal of the text is the constant.
#[test]
fn a_string_constant_holds_its_own_text() {
    let p = progs("string s1 = \"x\";\nstring s2;\nvoid() f = { s2 = \"x\"; };\n");
    let s1 = global(&p, "s1");
    let ofs = i32::try_from(words(&p, s1, 1)[0]).unwrap();
    assert_eq!(string(&p, ofs), "x");
    assert_eq!(body(&p, "f")[0].a, s1);
}
