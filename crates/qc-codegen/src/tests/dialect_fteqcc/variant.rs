// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-11 The __variant type: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-11.

use crate::tests::fixtures::fteqcc::numbers;
use crate::tests::{body, compile_fteqcc, function, immediate_vector};

// spec FTEF-11.5: a store to a `__variant` is `OP_STORE_V` whatever the value, and a value
// read from one is stored by the target's type; a parameter and a local of it are three words
#[test]
fn a_variant_is_stored_whole_and_read_by_the_targets_type() {
    use qc_progs::Op::{StoreEnt, StoreF, StoreV};
    let progs = compile_fteqcc(
        "#pragma target fte\nfloat x;\nvector w;\nstring s;\nentity e;\nint i;\n\
         __variant v;\n__variant u;\n\
         void() f = { v = x; v = w; v = s; v = i; u = v; x = v; w = v; e = v; v = 0; };\n\
         void(__variant p, float q) g = { local __variant l; l = p; x = q; };\n",
    )
    .unwrap()
    .progs;
    let stores: Vec<u32> = body(&progs, "f").iter().map(|s| s.op).collect();
    let expected = numbers([
        StoreV, StoreV, StoreV, StoreV, StoreV, StoreF, StoreV, StoreEnt,
    ]);
    assert_eq!(stores.get(..8), Some(&expected[..]));
    // A constant 0 is stored from the zero vector's three words.
    let zero = body(&progs, "f")[8];
    assert_eq!(zero.op, numbers([StoreV])[0]);
    assert_eq!(zero.a, immediate_vector(&progs, [0.0; 3]));
    let g = function(&progs, "g");
    assert_eq!(g.parm_size[..2], [3, 1]);
    assert_eq!(g.locals, 7, "p, q and l");
}
