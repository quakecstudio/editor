// SPDX-License-Identifier: GPL-3.0-or-later

//! DIFF-14 The generated-program differential: the tests that pin `docs/spec/differential.md`, section DIFF-14.

use qc_progs::opcode::Opcode::{Done, EqF, LoadV, MulF, MulVf, StoreF};

use crate::tests::fixtures::fteqcc::{opcodes, ops};
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{body, fte_progs, global};

// spec DIFF-14.11: the store of a vector result's first word is not folded into the statement
// that made the vector, which would write all three words from the target; a store of a whole
// result of the target's width still is (FTE-18.12)
#[test]
fn a_part_of_a_wider_result_is_stored_not_folded() {
    let p = fte_progs("float a; vector v; void() t = { a = (v * a).x; a = a * 2; };\n");
    let (a, v) = (global(&p, "a"), global(&p, "v"));
    let f = body(&p, "t");
    assert_eq!(opcodes(&f), ops(&[MulVf, StoreF, MulF, Done]));
    assert_eq!((f[0].a, f[0].b), (v, a));
    assert_eq!(
        (f[1].a, f[1].b),
        (f[0].c, a),
        "the vector's first word is stored to a"
    );
    assert_eq!(f[2].c, a, "a whole float result is folded into a");
}

// spec DIFF-14.11: a field's vector loaded whole by LOAD_V (FTE-9.3) and read at its first
// word is stored, not folded, as the vector product is
#[test]
fn a_loaded_vectors_first_word_is_stored_not_folded() {
    let p = fte_progs(".vector fv; entity e; float a; void() t = { a = (e.fv).x; };\n");
    let f = body(&p, "t");
    assert_eq!(opcodes(&f), ops(&[LoadV, StoreF, Done]));
    assert_eq!((f[1].a, f[1].b), (f[0].c, global(&p, "a")));
}

// spec DIFF-14.10: a `case` whose first statement is an `if (0)` keeps its label, where the
// pinned FTEQCC forgets the label at the statement it rewinds to
#[test]
fn a_case_at_a_dropped_branchs_start_keeps_its_label() {
    let p = fte_progs(
        "float d, g;\n\
         void() t = { switch (d) { case 1: g = 1; break; case 2: if (0) { g = 3; } g = 2; \
         break; } };\n",
    );
    let t = body(&p, "t");
    let tests = t
        .iter()
        .filter(|s| s.op == u32::from(EqF.number()) && s.a == global(&p, "d"))
        .count();
    assert_eq!(tests, 2, "a test for each case: {t:?}");
}

// spec DIFF-14.11: an assignment or an update does not fold into the statement before it when
// that statement's result is wider than the value stored, a local's initialiser still does.
#[test]
fn stores_of_a_wider_result_do_not_fold() {
    let report = fteqcc_report(
        b"vector gv; float fa[4]; float f, k;\n\
          void() t = { fa[1] = (k * gv).x; f = (gv + gv).x; \
          f += (gv * k).x; local float l = (gv * k).x; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
}
