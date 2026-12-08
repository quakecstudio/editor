// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-17 Assignment: the tests that pin `docs/spec/language.md`, section QC-17.

use qc_diag::Code;
use qc_progs::opcode::Opcode::{Address, Done, LoadEnt, LoadF, StoreF, StoreFld, StorepF, StorepV};

use crate::tests::fixtures::expressions::first_code;
use crate::tests::{body, errors, global, immediate, progs, st};

// spec QC-17.6, QC-16.8: `x = e` stores by the two basic types, so a field of another type may
// be stored; the value is `e`, so `a = b = c` stores `c` twice.
#[test]
fn assignment_stores_by_basic_type() {
    let p = progs(".float fa;\n.vector fb;\nvoid() f = { fa = fb; };\n");
    let (fa, fb) = (global(&p, "fa"), global(&p, "fb"));
    assert_eq!(body(&p, "f")[0], st(StoreFld, fb, fa, 0));
    let p = progs("float a, b, c;\nvoid() f = { a = b = c; };\n");
    let (a, b, c) = (global(&p, "a"), global(&p, "b"), global(&p, "c"));
    assert_eq!(
        body(&p, "f"),
        [st(StoreF, c, b, 0), st(StoreF, c, a, 0), st(Done, 0, 0, 0)]
    );
    assert_eq!(
        errors("float a;\nvoid() f = { a = \"x\"; };\n"),
        ["type mismatch for ="]
    );
}

// spec QC-17.3, QC-21.5: a field access on the left of `=` becomes `ADDRESS`, keeping the
// temporary its load had, and the store is `STOREP_*`; in a chain only the last access is an
// address.
#[test]
fn a_field_on_the_left_is_stored_through_its_address() {
    let p = progs(
        ".vector o;\n.entity en;\n.float hp;\nentity e;\nvector v;\n\
         void() f = { e.o_x = 1; e.o = v; e.en.hp = 3; (e.hp) = 4; };\n",
    );
    let (o, o_x, e, v) = (
        global(&p, "o"),
        global(&p, "o_x"),
        global(&p, "e"),
        global(&p, "v"),
    );
    let (en, hp) = (global(&p, "en"), global(&p, "hp"));
    // The address's temporary comes before the value's literal.
    let t = global(&p, "f") + 1;
    let one = immediate(&p, 1.0);
    assert_eq!(one, t + 1);
    let s = body(&p, "f");
    assert_eq!(s[0], st(Address, e, o_x, t));
    assert_eq!(s[1], st(StorepF, one, t, 0));
    assert_eq!(s[2], st(Address, e, o, t + 2));
    assert_eq!(s[3], st(StorepV, v, t + 2, 0));
    // The vector load's temporary takes three words.
    assert_eq!(s[4], st(LoadEnt, e, en, t + 5));
    assert_eq!(s[5], st(Address, t + 5, hp, t + 6));
    assert_eq!(s[7].op, u32::from(Address.number()));
}

// spec QC-17.7: through a field the value must have the field's basic type.
#[test]
fn a_store_through_a_field_checks_the_fields_type() {
    assert_eq!(
        errors(".vector fv;\nentity e;\nvoid() f = { e.fv = 1; };\n"),
        ["type mismatch for ="]
    );
}

// spec QC-17.2, QC-27.10: the left side of `=` must be a name or a field access, where id's
// qcc stores into a literal's global.
#[test]
fn a_literal_is_not_assigned() {
    assert_eq!(
        first_code("float a;\nvoid() f = { 5 = a; };\n"),
        Code::E0508
    );
}

// spec QC-17.4, QC-27.11: an earlier statement's field load is never made an address.
#[test]
fn an_earlier_load_is_not_rewritten() {
    let p = progs(".float fl;\nentity e;\nfloat a;\nvoid() f = { e.fl; a = 2; };\n");
    let (fl, e, a) = (global(&p, "fl"), global(&p, "e"), global(&p, "a"));
    let two = immediate(&p, 2.0);
    let s = body(&p, "f");
    assert_eq!(s[0], st(LoadF, e, fl, global(&p, "f") + 1));
    assert_eq!(s[1], st(StoreF, two, a, 0));
}
