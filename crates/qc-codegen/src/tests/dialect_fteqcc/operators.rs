// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-23 Operators as FTEQCC types them: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-23.

use std::path::PathBuf;

use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{Done, If, NotV, StoreF};
use qc_sema::{Db, FileId, ModuleIndex, ModuleInput};

use crate::ir::Name;
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{body, compile_fteqcc, fte_progs, global, st, words};

// spec FTEF-23.10: under `ifvector` a vector condition is NOT_V and IF, so every component
// counts
#[test]
fn a_vector_condition_is_tested_by_not_v() {
    let p = fte_progs("vector v;\nfloat a;\nvoid() t = { if (v) a = 1; };\n");
    let t = body(&p, "t");
    assert_eq!(t[0], st(NotV, global(&p, "v"), 0, t[0].c));
    assert_eq!(t[1], st(If, t[0].c, 2, 0));
}

// spec FTEF-23.4: with no row for a function and a float, a null operand converts to the
// function's type, so `g != __NULL__` is NE_FNC
#[test]
fn a_null_compared_with_a_function_takes_its_type() {
    let p = fte_progs("var void() g;\nfloat x;\nvoid() t = { x = g != __NULL__; x = 0 == g; };\n");
    let t = body(&p, "t");
    // FTEF-3.6: `__NULL__` is `0i`, whose immediate the float `0` shares.
    let null = t[0].b;
    assert_eq!(words(&p, null, 1), [0]);
    assert_eq!(
        t[0],
        st(Opcode::NeFnc, global(&p, "g"), null, global(&p, "x"))
    );
    assert_eq!(
        t[1],
        st(Opcode::EqFnc, null, global(&p, "g"), global(&p, "x"))
    );
}

// spec FTEF-23.10: under `ifvector` a vector condition is `NOT_V` and `IF`, and the jump
// copies no alias a statement has read (FTE-18.13)
#[test]
fn an_ifvector_test_is_not_v_then_if() {
    let p = fte_progs(
        "#pragma flag enable ifvector\nvector() vecfn = #5; float() f = #6; void() g = #8;\n\
         float x;\nvoid() t = { if (vecfn()) g(); x = f(); if (vecfn()) g(); };\n",
    );
    let (vecfn, f, g, x) = (
        global(&p, "vecfn"),
        global(&p, "f"),
        global(&p, "g"),
        global(&p, "x"),
    );
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Opcode::Call0, vecfn, 0, 0),
            st(NotV, 1, 0, t[1].c),
            st(If, t[1].c, 2, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Opcode::Call0, f, 0, 0),
            st(StoreF, 1, x, 0),
            st(Opcode::Call0, vecfn, 0, 0),
            st(NotV, 1, 0, t[7].c),
            st(If, t[7].c, 2, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-23.9: an operand cast to the row's type by no conversion opcode, an `int` multiplied
// by an unsigned, is its own word: `k = 4u * g` is `MUL_I 0x4i, g, k`
#[test]
fn an_int_cast_to_unsigned_keeps_its_word() {
    use qc_progs::Op;
    let compiled =
        compile_fteqcc("#pragma target fte_5768\nint g;\nint k;\nvoid t(void) { k = 4u * g; };\n")
            .unwrap();
    let p = &compiled.progs;
    let mul = body(p, "t")[0];
    assert_eq!(mul.op, u32::try_from(Op::MulI.number()).unwrap());
    assert_eq!(
        (words(p, mul.a, 1), mul.b, mul.c),
        (vec![4], global(p, "g"), global(p, "k"))
    );
}

// spec FTEF-23.5: a cast converts its value by the conversion opcodes from its type, an entity
// and a float by `OP_CONV_ITOF` and `OP_CONV_FTOI`; of types with none the words are kept.
#[test]
fn casts_lower() {
    let source = "float f; int i; __uint u; entity e; float g; int k; entity n;\n\
         void() t = { k = (int)f; g = (float)i; n = (entity)f; g = (float)e; n = (entity)i; \
         k = (int)3.5; k = (int)u; g = (float)(int)f; };\n\
         double d; __int64 l;\n\
         void() tc = { d = (double)1.5; l = (__int64)2.5; k = (int)(double)2.5; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 1, "{pragma}: {report:?}");
    }
}

// spec FTEF-23.8: a cast to a boolean is its comparison with zero, of the operand's type, the
// value read as the boolean's parent type; FTEF-27.12: on a target without `OP_NE_I` an
// integer's is `OP_NE_FNC`, whose value is a float.
#[test]
fn boolean_casts_lower() {
    let source = "float f; int k; __uint u; entity e; vector v; string s; float *p; float g;\n\
         void() fn = {};\n\
         void() t = { g = (_Bool)f; g = (__bfloat)e; k = (_Bool)v; k = (__bfloat)s; \
         k = (_Bool)k; g = (__bfloat)u; k = (_Bool)p; k = (_Bool)fn; g = (__bfloat)3; \
         k = (_Bool)0; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 2, "{pragma}: {report:?}");
    }
    // A 64-bit integer's test, emulated word by word without `OP_NE_I64`, is not covered.
    let wide = "__int64 l; int k;\nvoid() t = { k = (_Bool)l; };\n";
    let report = fteqcc_report(format!("#pragma target standard\n{wide}").as_bytes());
    assert_eq!(report.lowered, 0, "{report:?}");
}

/// The module index of `source`, one file in `dialect`, and its code as its readers take it
/// ([`crate::Code::of`]).
fn code_of(source: &str, dialect: qc_syntax::Dialect) -> (ModuleIndex, crate::Code) {
    let mut db = Db::new();
    db.set_dialect(dialect);
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        source.as_bytes().to_vec(),
    );
    let input = ModuleInput {
        compiled: vec![FileId::new(0)],
        ..ModuleInput::default()
    };
    let index = db.analyze_module(&input).index.clone();
    let code = crate::Code::of(&index, dialect);
    (index, code)
}

/// The definition of `index` named `name`.
fn def_named(index: &ModuleIndex, name: &str) -> qc_sema::DefId {
    index
        .definitions()
        .find(|(_, def)| def.name == name)
        .map(|(id, _)| id)
        .unwrap()
}

// spec FTEF-23.6: the code a body with an error has for its readers leaves out each statement
// it cannot lower and keeps the rest, as the checker reads on to the next statement; under
// either dialect
#[test]
fn a_body_with_an_error_keeps_the_statements_it_can_lower() {
    let source = "float a, b;\nvoid() t = { a = 1; b = nosuch; a = 2; };\n";
    for dialect in [qc_syntax::Dialect::Vanilla, qc_syntax::Dialect::Fteqcc] {
        let (index, code) = code_of(source, dialect);
        let a = def_named(&index, "a");
        let body = code.body(def_named(&index, "t")).unwrap();
        let stores_to_a = body
            .statements()
            .iter()
            .filter(|statement| statement.b == Some(Name::Def(a, 0)))
            .count();
        assert_eq!(stores_to_a, 2, "{dialect:?}: {:?}", body.statements());
        let b = def_named(&index, "b");
        assert!(
            body.statements()
                .iter()
                .all(|statement| statement.b != Some(Name::Def(b, 0))),
            "{dialect:?}"
        );
    }
}

// spec FTEF-23.6: a statement left out after its parts were lowered takes them all with it: a
// `do` whose condition has an error drops its body, its `break` and its loop, and the next
// statement lowers as it would alone
#[test]
fn a_statement_left_out_takes_what_it_made() {
    let alone = code_of(
        "float a;\nvoid() t = { a = 2; };\n",
        qc_syntax::Dialect::Fteqcc,
    );
    let (index, code) = code_of(
        "float a;\nvoid() t = { do { a = 1; break; } while (nosuch); a = 2; };\n",
        qc_syntax::Dialect::Fteqcc,
    );
    let statements = |index: &ModuleIndex, code: &crate::Code| {
        code.body(def_named(index, "t"))
            .unwrap()
            .statements()
            .iter()
            .map(|statement| statement.op)
            .collect::<Vec<_>>()
    };
    assert_eq!(statements(&index, &code), statements(&alone.0, &alone.1));
}
