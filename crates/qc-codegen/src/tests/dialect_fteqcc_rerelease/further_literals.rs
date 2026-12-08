// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-20 Further literals: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-20.

use crate::tests::{body, compile_fteqcc, fte_progs, global, immediate, words};

// spec FTE-20.5: a number's immediate is shared by its bits, so `'-0 0 0'` and `'0 0 0'` are
// two immediates
#[test]
fn immediates_are_shared_by_their_bits() {
    let p = fte_progs("vector v;\nvoid() t = { v = '-0 0 0'; v = '0 0 0'; };\n");
    let t = body(&p, "t");
    assert_ne!(t[0].a, t[1].a);
    assert_eq!(words(&p, t[0].a, 3), [(-0.0_f32).to_bits(), 0, 0]);
    assert_eq!(words(&p, t[1].a, 3), [0, 0, 0]);
}

// spec FTE-20.5: a literal never shares a variable's word, so an element of an array is still
// named by a constant index whose value a variable holds
#[test]
fn a_literal_never_shares_a_variables_word() {
    let p = fte_progs(
        "var float two = 2;\nstring a[10];\nfloat x;\nvoid() t = { a[2] = \"\"; x = 2; };\n",
    );
    let two = global(&p, "two");
    let t = body(&p, "t");
    assert_ne!(t[1].a, two);
    assert_eq!(words(&p, t[1].a, 1), [2.0_f32.to_bits()]);
}

// spec FTE-20.5: an integer literal's immediate holds its own words, `1i` the integer 1, which
// shares no word with the float `1.0`; `0i` and `0.0` share theirs
#[test]
fn an_integer_literal_is_its_own_words() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nint g;\nfloat r;\nvoid t(void) { if (g >= 1i) { r = 1; } };\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let compare = body(p, "t")[0];
    assert_eq!(compare.op, u32::try_from(Op::GeI.number()).unwrap());
    assert_eq!(words(p, compare.b, 1), [1]);
    assert_ne!(compare.b, immediate(p, 1.0));
}
