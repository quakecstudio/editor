// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-2 Integer and the other C scalar types: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-2.

use crate::tests::fixtures::fteqcc::{addressed, numbers, opcodes};
use crate::tests::{body, compile_fteqcc, global, words};

// spec FTEF-2.12: an element at a constant index of an array of 8- or 16-bit integers is the
// word of the array it is packed in, at its bit: read from that word, and stored by packing
// the value into it
// spec FTEF-6.48: a step of a packed element is packed into its word
#[test]
fn a_narrow_element_at_a_constant_index_is_in_its_own_word() {
    use qc_progs::Op;
    for (statement, array, word) in [
        ("ri = harr[2];", "harr", 1),
        ("ri = harr[1];", "harr", 0),
        ("ri = barr[5];", "barr", 1),
        ("ri = barr[3];", "barr", 0),
    ] {
        let (progs, statements) = addressed(statement);
        assert_eq!(
            opcodes(&statements)[..2],
            numbers([Op::LshiftI, Op::RshiftI]),
            "{statement}"
        );
        assert_eq!(statements[0].a, global(&progs, array) + word, "{statement}");
        assert_eq!(statements[1].c, global(&progs, "ri"), "{statement}");
    }
    for (statement, array, word, mask, shift) in [
        ("harr[2] = ri;", "harr", 1, 0xffff_u32, 0_u32),
        ("barr[5] = ri;", "barr", 1, 0xff, 8),
    ] {
        let (progs, statements) = addressed(statement);
        assert_eq!(
            opcodes(&statements)[..5],
            numbers([Op::BitandI, Op::BitandI, Op::LshiftI, Op::BitorI, Op::Done]),
            "{statement}"
        );
        let packed = global(&progs, array) + word;
        assert_eq!(statements[0].a, packed, "{statement}");
        assert_eq!(
            words(&progs, statements[0].b, 1),
            [!(mask << shift)],
            "{statement}"
        );
        assert_eq!(statements[1].a, global(&progs, "ri"), "{statement}");
        assert_eq!(words(&progs, statements[1].b, 1), [mask], "{statement}");
        assert_eq!(words(&progs, statements[2].b, 1), [shift], "{statement}");
        assert_eq!(statements[3].c, packed, "{statement}");
    }
    // FTEF-6.48: a step of one is read, stepped and packed into the same word.
    let (progs, statements) = addressed("barr[2]++;");
    assert_eq!(
        opcodes(&statements),
        numbers([
            Op::LshiftI,
            Op::RshiftI,
            Op::AddI,
            Op::BitandI,
            Op::BitandI,
            Op::LshiftI,
            Op::BitorI,
            Op::Done
        ])
    );
    assert_eq!(statements[0].a, global(&progs, "barr"));
    assert_eq!(statements[6].c, global(&progs, "barr"));
}

// spec FTEF-2.13: a store to an 8- or 16-bit integer definition that folds into no statement is
// `OP_STORE_F`, through a typedef too, a 32-bit one's `OP_STORE_I`, a 64-bit one's
// `OP_STORE_I64`, and a double's a copy by its size: `OP_STORE_I64` where the target has it,
// from the 64-bit zero for a constant 0, and two `OP_STORE_F` where it has not
#[test]
fn each_width_is_stored_by_its_size() {
    use qc_progs::Op::{Call0, StoreF, StoreI, StoreI64};
    let progs = compile_fteqcc(
        "#pragma target fte\nint a;\n__int8 c;\n__uint16 h;\n__uint u;\n__int64 l;\n\
         __int64 m;\n__double d;\n__double k;\ntypedef __int8 small;\nsmall t;\n\
         void() f = { c = a; h = a; u = a; l = m; d = k; t = a; };\n",
    )
    .unwrap()
    .progs;
    let stores: Vec<u32> = body(&progs, "f").iter().map(|s| s.op).collect();
    let expected = numbers([StoreF, StoreF, StoreI, StoreI64, StoreI64, StoreF]);
    assert_eq!(stores.get(..6), Some(&expected[..]));
    // The standard target has no `OP_STORE_I64`: a double is two words, from a definition,
    // an immediate and a call's value alike.
    let standard = compile_fteqcc(
        "__double d;\n__double k;\n__double() g = { return k; };\n\
         void() f = { d = k; d = 2.5d; d = g(); };\n",
    )
    .unwrap()
    .progs;
    let copy = body(&standard, "f");
    let ops: Vec<u32> = copy.iter().map(|s| s.op).collect();
    let expected = numbers([StoreF, StoreF, StoreF, StoreF, Call0, StoreF, StoreF]);
    assert_eq!(ops.get(..7), Some(&expected[..]));
    let (d, k) = (global(&standard, "d"), global(&standard, "k"));
    assert_eq!((copy[0].a, copy[0].b), (k, d));
    assert_eq!((copy[1].a, copy[1].b), (k + 1, d + 1));
    assert_eq!(copy[3].a, copy[2].a + 1, "the immediate's second word");
    assert_eq!(
        (copy[5].a, copy[6].a),
        (1, 2),
        "the return global's two words"
    );
}
