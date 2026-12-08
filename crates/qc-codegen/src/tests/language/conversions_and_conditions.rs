// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-19 Conversions and conditions: the tests that pin `docs/spec/language.md`, section QC-19.

use qc_progs::opcode::Opcode::{If, IfNot, NotS, Return};

use crate::tests::{body, errors, global, immediate, immediate_string, progs, st, words};

// spec QC-19.1: no implicit conversions: a string is no float.
#[test]
fn there_are_no_conversions() {
    assert_eq!(
        errors("float a;\nvoid() f = { a = \"1\"; };\n"),
        ["type mismatch for ="]
    );
    assert_eq!(
        errors("void(float a) g = #1;\nvoid() f = { g('1 0 0'); };\n"),
        ["type mismatch on parm 0"]
    );
}

// spec QC-19.2, QC-19.3: a condition of any type tests its first word; a vector's is its x.
#[test]
fn a_condition_of_any_type_tests_its_first_word() {
    let p = progs(
        "string s;\nentity e;\nvoid() g;\nvector v;\nfloat a;\n\
         void() f = { if (s) a = 1; while (e) a = 2; do a = 3; while (g); if (v) a = 4; };\n\
         void() g = {};\n",
    );
    let s = body(&p, "f");
    assert_eq!(s[0], st(IfNot, global(&p, "s"), 2, 0));
    assert_eq!(s[2], st(IfNot, global(&p, "e"), 3, 0));
    assert_eq!(s[6], st(If, global(&p, "g"), -1, 0));
    assert_eq!(s[7], st(IfNot, global(&p, "v"), 2, 0));
    assert_eq!(global(&p, "v"), global(&p, "v_x"));
}

// spec QC-19.4, QC-16.5: an empty string literal is a global holding the offset of an empty
// string, not the null string 0.
#[test]
fn an_empty_string_literal_is_not_null() {
    let p = progs("float a;\nvoid() f = { if (\"\") a = 1; a = !\"\"; };\n");
    let empty = immediate_string(&p, "");
    assert_ne!(words(&p, empty, 1), [0]);
    assert_eq!(body(&p, "f")[0], st(IfNot, empty, 2, 0));
    assert_eq!(body(&p, "f")[2], st(NotS, empty, 0, immediate(&p, 1.0) + 1));
}

// spec QC-19.5, QC-13.8: a return value is not checked against the return type.
#[test]
fn a_return_value_is_not_checked() {
    let p = progs("float() f = { return \"x\"; };\nfloat() g = { return; };\n");
    assert_eq!(
        body(&p, "f")[0],
        st(Return, immediate_string(&p, "x"), 0, 0)
    );
    assert_eq!(body(&p, "g")[0], st(Return, 0, 0, 0));
}
