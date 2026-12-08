// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-3 Integer, double and typed numeric literals: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-3.

use crate::tests::{body, compile_fteqcc, words};

// spec FTEF-3.6: a typed literal is an immediate of its type's size holding its value: an
// integer one word, a 64-bit integer and a double two, a float one; `6i` and `6u` are one
// immediate, and so are `6` and `6.0f`
#[test]
fn a_typed_literal_is_an_immediate_of_its_size() {
    let progs = compile_fteqcc(
        "#pragma target fte\nint a;\n__uint u;\n__int64 l;\n__double d;\nfloat x;\nfloat y;\n\
         void() f = { a = 6i; u = 6u; a = 0x10i; l = 6l; d = 2.5d; x = 6; y = 6.0f; x = 0x10; };\n",
    )
    .unwrap()
    .progs;
    let stores = body(&progs, "f");
    let value = |at: usize, n: usize| words(&progs, stores[at].a, n);
    assert_eq!(value(0, 1), [6]);
    assert_eq!(stores[0].a, stores[1].a, "6i and 6u");
    assert_eq!(value(2, 1), [16]);
    assert_eq!(value(3, 2), [6, 0]);
    let bits = 2.5_f64.to_bits();
    let (low, high) = (bits & 0xffff_ffff, bits >> 32);
    assert_eq!(
        value(4, 2),
        [u32::try_from(low).unwrap(), u32::try_from(high).unwrap()]
    );
    assert_eq!(value(5, 1), [6.0_f32.to_bits()]);
    assert_eq!(stores[5].a, stores[6].a, "6 and 6.0f");
    assert_eq!(value(7, 1), [16.0_f32.to_bits()]);
}

// spec FTEF-3.6: immediates of one size share one table by their bits whatever their types, and
// one is written with the type that first made it: `7u` then `7i` are one immediate written
// unsigned, a 64-bit literal of either sign one, and the float 0 the integer 0's
#[test]
fn immediates_are_shared_by_size_and_bits() {
    let progs = compile_fteqcc(
        "#pragma target fte\nint a;\n__uint u;\n__int64 l;\n__uint64 ul;\nfloat x;\n\
         void() f = { u = 7u; a = 7i; a = 6i; u = 6u; l = 6l; ul = 6ul; a = 0i; x = 0; };\n",
    )
    .unwrap()
    .progs;
    let stores = body(&progs, "f");
    let source = |at: usize| stores[at].a;
    assert_eq!(source(0), source(1), "7u and 7i");
    assert_eq!(source(2), source(3), "6i and 6u");
    assert_eq!(source(4), source(5), "6l and 6ul");
    assert_eq!(source(6), source(7), "0i and 0");
    let type_at = |ofs: i32| {
        let def = progs
            .global_defs
            .iter()
            .find(|d| i32::try_from(d.ofs).ok() == Some(ofs))
            .unwrap();
        def.type_bits & 0x7fff
    };
    let types = [source(0), source(2), source(4), source(6)].map(type_at);
    assert_eq!(types, [9, 8, 10, 8], "each written as its first use");
}
