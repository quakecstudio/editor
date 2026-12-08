// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-21 Declarations and statements in a body: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-21.

use qc_progs::opcode::Opcode::{AddF, Done, MulF, StoreF, StoreV};

use crate::tests;
use crate::tests::{body, fte_progs, function, global, immediate, st};

// spec FTE-21.9: a function's parameters and locals are one block after every immediate of the
// module, and the blocks follow the records' order
// spec FTE-21.8: a temporary no call separates from its reads is one of the module's shared
// temporaries, laid out after every block, and one still held takes a new one
#[test]
fn a_functions_locals_and_temporaries_are_one_block_after_the_immediates() {
    let p = fte_progs(
        "float x;\nvoid(float p) t = { local float a; a = 2; x = a * 3 + p; };\n\
         void() u = { x = x * 4; };\n",
    );
    let (x, t, u) = (global(&p, "x"), function(&p, "t"), function(&p, "u"));
    let (two, three, four) = (immediate(&p, 2.0), immediate(&p, 3.0), immediate(&p, 4.0));
    let base = t.parm_start;
    assert!(
        two < base && three < base && four < base,
        "{two} {three} {four} < {base}"
    );
    // `p` and `a`; the product's temporary and the sum's, which the fold into `x` leaves
    // unused, are shared, after `u`'s empty block, the sum's a second one, since the product
    // is still read by the statement that makes it.
    assert_eq!(t.locals, 2);
    assert_eq!((u.parm_start, u.locals), (base + 2, 0));
    let shared = u.parm_start;
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, two, base + 1, 0),
            st(MulF, base + 1, three, shared),
            st(AddF, shared, base, x),
            st(Done, 0, 0, 0),
        ]
    );
    assert_eq!(body(&p, "u"), [st(MulF, x, four, x), st(Done, 0, 0, 0)]);
    assert_eq!(p.globals.len(), usize::try_from(shared + 2).unwrap());
}

// spec FTE-21.10: under FTEQCC a function's record counts its parameters among its locals, so a
// nested call restores them; id's qcc counts none for a function with no `local` (QC-21.4)
#[test]
fn an_fteqcc_record_counts_its_parameters_among_its_locals() {
    let source = "void(float d, vector v) f = { };\nvoid(float d) g = { local float x; x = d; };\n";
    let p = fte_progs(source);
    let f = function(&p, "f");
    assert_eq!((f.parm_start, f.locals), (global(&p, "d"), 4));
    assert_eq!(function(&p, "g").locals, 2);
    let vanilla = tests::progs(source);
    assert_eq!(function(&vanilla, "f").locals, 0);
}

// spec FTE-21.9, FTEF-15.11: the moved body's block of locals goes with its record, so the
// wrapper and `prior*NAME` each have a block of their own, the moved one's after the
// wrapper's, and each body reads its parameter at its own block
#[test]
fn a_wrapped_body_keeps_its_block_of_locals_with_its_record() {
    let p = fte_progs(
        "void(float x) f = { x = 1; };\n__wrap void(float x) f = { prior(x); x = 2; };\n",
    );
    let wrapper = function(&p, "f");
    let moved = function(&p, "prior*f");
    assert_eq!((wrapper.locals, moved.locals), (1, 1));
    assert!(wrapper.parm_start > 0 && moved.parm_start > wrapper.parm_start);
    let first = usize::try_from(moved.first_statement).unwrap();
    assert_eq!(
        p.statements[first],
        st(StoreF, immediate(&p, 1.0), moved.parm_start, 0)
    );
    let start = usize::try_from(wrapper.first_statement).unwrap();
    assert_eq!(p.statements[start], st(StoreF, wrapper.parm_start, 4, 0));
    assert_eq!(
        p.statements[start + 2],
        st(StoreF, immediate(&p, 2.0), wrapper.parm_start, 0)
    );
}

// spec FTE-21.10: a variadic function's record counts its named parameters, 0 for `entity(...)`
// and 1 for `float(float a, ...)`; spec FTE-18.6: its `__va_list` is a static taking the
// globals before its parameters, outside the locals the record counts
#[test]
fn a_variadic_function_counts_its_named_parameters_and_keeps_its_va_list_static() {
    let p = fte_progs(
        "float x; entity e;\nentity(...) f = { local float n; n = 1; return e; };\n\
         float(float a, ...) g = { return a; };\nfloat y;\n",
    );
    let f = function(&p, "f");
    let g = function(&p, "g");
    assert_eq!(f.numparms, 0);
    assert_eq!(g.numparms, 1);
    let list = global(&p, "__va_list[0]");
    assert!(
        list + 72 <= f.parm_start,
        "the va_list {list} lies before f's parameters {}",
        f.parm_start
    );
    assert!(f.locals < 72, "f's locals {} count the va_list", f.locals);
    assert_eq!(body(&p, "f")[0], st(StoreV, 4, list, 0));
}
