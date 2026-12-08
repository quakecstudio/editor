// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-16 Operator types: the tests that pin `docs/spec/language.md`, section QC-16.

use qc_diag::Code;
use qc_progs::opcode::Opcode::{
    AddV, BitAnd, BitOr, DivF, Done, EqE, EqF, EqFnc, EqS, EqV, Ge, Gt, Le, LoadEnt, LoadF, Lt,
    MulFv, MulV, MulVf, NeE, NeF, NeFnc, NeS, NeV, NotEnt, NotF, NotFnc, NotS, NotV, StoreF,
    StoreV, SubF, SubV,
};

use crate::CompileError;
use crate::tests::fixtures::expressions::{first_code, opcodes};
use crate::tests::{body, compile_source, errors, global, progs, st};

// spec QC-16.1: each operator's opcode by its operands' types.
#[test]
fn the_operator_table_picks_by_operand_types() {
    assert_eq!(
        opcodes("float a;\nvector v;\nvoid() f = { a = v * v; v = v * a; v = a * v; };\n"),
        [MulV, StoreF, MulVf, StoreV, MulFv, StoreV]
    );
    assert_eq!(
        opcodes(
            "vector v;\nfloat a;\nvoid() f = { v = v + v; v = v - v; a = a - a; a = a / a; };\n"
        ),
        [AddV, StoreV, SubV, StoreV, SubF, StoreF, DivF, StoreF]
    );
    assert_eq!(
        opcodes(
            "float a;\nstring s;\nentity e, w;\nvector v;\nvoid() g;\nvoid() f = { a = s == s; \
             a = e == w; a = v == v; a = g == g; a = a == a; a = s != s; a = e != w; a = v != v; \
             a = g != g; a = a != a; };\nvoid() g = {};\n"
        ),
        [
            EqS, StoreF, EqE, StoreF, EqV, StoreF, EqFnc, StoreF, EqF, StoreF, NeS, StoreF, NeE,
            StoreF, NeV, StoreF, NeFnc, StoreF, NeF, StoreF,
        ]
    );
    assert_eq!(
        opcodes(
            "float a, b;\nvoid() f = { a = a <= b; a = a >= b; a = a < b; a = a > b; a = a & b; \
             a = a | b; };\n"
        ),
        [
            Le, StoreF, Ge, StoreF, Lt, StoreF, Gt, StoreF, BitAnd, StoreF, BitOr, StoreF
        ]
    );
}

// spec QC-16.1, QC-16.6, QC-15.8: `e.f` loads the field by its type, `LOAD_*` into a temporary
// of the field's type; a chain loads each in turn.
#[test]
fn a_field_access_loads_by_the_fields_type() {
    let p = progs(".entity en;\n.float hp;\nentity e;\nfloat a;\nvoid() f = { a = e.en.hp; };\n");
    let (en, hp, e, a) = (
        global(&p, "en"),
        global(&p, "hp"),
        global(&p, "e"),
        global(&p, "a"),
    );
    let t = global(&p, "f") + 1;
    assert_eq!(
        body(&p, "f"),
        [
            st(LoadEnt, e, en, t),
            st(LoadF, t, hp, t + 1),
            st(StoreF, t + 1, a, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec QC-16.2, QCD-4.2: no `vector / float`, no ordering of vectors, no equality of fields, no
// `&&` of an entity: "type mismatch for OP", E0302.
#[test]
fn operands_of_no_row_are_a_type_mismatch() {
    assert_eq!(
        errors("vector v;\nvoid() f = { v = v / 2; };\n"),
        ["type mismatch for /"]
    );
    assert_eq!(
        errors("float a;\nvector v;\nvoid() f = { a = v < v; };\n"),
        ["type mismatch for <"]
    );
    assert_eq!(
        errors(".float fl;\nfloat a;\nvoid() f = { a = fl == fl; };\n"),
        ["type mismatch for =="]
    );
    assert_eq!(
        errors("entity e;\nfloat a;\nvoid() f = { if (e && a) a = 1; };\n"),
        ["type mismatch for &&"]
    );
    assert_eq!(
        first_code("vector v;\nvoid() f = { v = v / 2; };\n"),
        Code::E0302
    );
}

// spec QC-16.1, QCD-4.2: a field access needs an entity and a field.
#[test]
fn a_field_access_needs_an_entity_and_a_field() {
    assert_eq!(
        errors("float a;\nentity e;\nvoid() f = { a = e.a; };\n"),
        ["type mismatch for ."]
    );
    assert_eq!(
        errors(".float fl;\nfloat a;\nvoid() f = { a = a.fl; };\n"),
        ["type mismatch for ."]
    );
}

// spec QC-16.4, QC-16.5: `!` emits `NOT_*` by its operand's type, a float result; a field is a
// type mismatch.
#[test]
fn not_by_the_operands_type() {
    assert_eq!(
        opcodes(
            "float a;\nstring s;\nentity e;\nvector v;\nvoid() g;\nvoid() f = { a = !a; a = !s; \
             a = !e; a = !v; a = !g; };\nvoid() g = {};\n"
        ),
        [
            NotF, StoreF, NotS, StoreF, NotEnt, StoreF, NotV, StoreF, NotFnc, StoreF
        ]
    );
    assert_eq!(
        errors(".float fl;\nfloat a;\nvoid() f = { a = !fl; };\n"),
        ["type mismatch for !"]
    );
}

// spec QC-16.8: an operator compares only its operands' basic types, so two functions of
// different types are compared with `EQ_FNC`.
#[test]
fn functions_of_two_types_compare() {
    let p = progs(
        "void() g;\nfloat(float x) h;\nfloat r;\nvoid() f = { r = g == h; };\nvoid() g = {};\n\
         float(float x) h = { return x; };\n",
    );
    let (g, h) = (global(&p, "g"), global(&p, "h"));
    assert_eq!(body(&p, "f")[0], st(EqFnc, g, h, global(&p, "f") + 1));
}

// spec QC-16.8: a field of `void` is loaded with `LOAD_F` and its value is a float.
#[test]
fn a_void_field_loads_as_a_float() {
    let p = progs(".void vf;\nentity e;\nfloat r;\nvoid() f = { r = e.vf; };\n");
    let (vf, e, r) = (global(&p, "vf"), global(&p, "e"), global(&p, "r"));
    let t = global(&p, "f") + 1;
    assert_eq!(
        body(&p, "f"),
        [st(LoadF, e, vf, t), st(StoreF, t, r, 0), st(Done, 0, 0, 0)]
    );
}

// spec QC-16.8, QCD-4.2: a field access's error is at its `.`.
#[test]
fn a_field_access_error_is_at_the_dot() {
    let source = "float a;\nentity e;\nvoid() f = { a = e.a; };\n";
    let Err(CompileError::Diagnostics(d)) = compile_source(source) else {
        panic!("compiled");
    };
    let span = d[0].diagnostic.span;
    assert_eq!(&source[span.start..span.end], ".");
}
