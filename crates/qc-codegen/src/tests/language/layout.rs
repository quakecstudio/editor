// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-21 Global and field layout: the tests that pin `docs/spec/language.md`, section QC-21.

use qc_progs::PROGS_DEF_SAVEGLOBAL;
use qc_progs::opcode::Opcode::AddF;

use crate::tests::fixtures::declarations::defs_named;
use crate::tests::{body, function, global, immediate, progs, st, words};

// spec QC-21.1, QC-21.2, QC-21.3, QC-21.6: definitions from global 28 in the order met, a
// vector taking its components' words; a field's global holds its entity offset; a global is
// saved when it is not initialised, not a function or field, and not local.
#[test]
fn the_layout_of_the_language_vector() {
    let p = progs(
        "float a = 1;\nvector v;\nstring s = \"hi\";\n.float fl;\n.vector fv;\nentity e;\n\
         float end_sys_globals;\n.float end_sys_fields;\n\
         void(float p, vector q) f = { local float l; local vector lv; a = p; };\n",
    );
    assert_eq!(global(&p, "a"), 28);
    assert_eq!(
        [
            global(&p, "v"),
            global(&p, "v_x"),
            global(&p, "v_y"),
            global(&p, "v_z")
        ],
        [29, 29, 30, 31]
    );
    assert_eq!([global(&p, "fl"), global(&p, "fv")], [33, 34]);
    assert_eq!(words(&p, 33, 1), [0], "fl is field 0");
    assert_eq!(words(&p, 34, 4), [1, 1, 2, 3], "fv and its components");
    assert_eq!(global(&p, "end_sys_fields"), 40);
    assert_eq!(words(&p, 40, 1), [4]);
    assert_eq!(p.entityfields, 5);
    let f = function(&p, "f");
    assert_eq!((f.parm_start, f.locals), (42, 8));
    assert_eq!(
        [
            global(&p, "p"),
            global(&p, "q"),
            global(&p, "l"),
            global(&p, "lv")
        ],
        [42, 43, 46, 47]
    );
    let saved = |name: &str| defs_named(&p, name)[0].0 & PROGS_DEF_SAVEGLOBAL != 0;
    assert!(!saved("a"), "initialised");
    assert!(saved("v") && saved("v_x"), "uninitialised globals");
    assert!(!saved("fl") && !saved("f"), "a field and a function");
    assert!(!saved("p") && !saved("l"), "a parameter and a local");
}

// spec QC-21.4: `locals` counts from the first parameter to the end of the last `local`,
// temporaries before it included; with no `local` it is 0.
#[test]
fn locals_end_at_the_last_local_declaration() {
    let p = progs("float a;\nvoid(float p, vector q) f = { a = p + 1; };\n");
    assert_eq!(function(&p, "f").locals, 0);
    let p = progs("float a;\nvoid(float p) f = { a = p + 1; local float l; l = 2; };\n");
    // a 28, f 29, p 30, the literal 1 at 31, the sum at 32, then l.
    assert_eq!(global(&p, "l"), 33, "after the sum's temporary at 32");
    assert_eq!(body(&p, "f")[0], st(AddF, 30, 31, 32));
    let f = function(&p, "f");
    assert_eq!((f.parm_start, f.locals), (30, 4));
}

// spec QC-21.5: a temporary is never reused, not even across statements.
#[test]
fn temporaries_are_never_reused() {
    let p = progs("float a;\nvoid() f = { a = a + a; a = a + a; };\n");
    let s = body(&p, "f");
    assert_eq!(s[0].c, 30);
    assert_eq!(s[2].c, 31);
}

// spec QC-21.2, QC-11.7: a local vector's components are its words, and a component declared
// again is the same definition.
#[test]
fn a_local_vectors_components() {
    let p = progs("void() f = { local vector lv = '1 2 3'; local float lv_x; lv_x = 4; };\n");
    let lv = global(&p, "lv");
    assert_eq!(global(&p, "lv_x"), lv);
    assert_eq!(body(&p, "f")[0].b, lv);
    assert_eq!(defs_named(&p, "lv_x").len(), 1);
    assert_eq!(immediate(&p, 4.0), lv + 3);
}
