// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-6 Compound assignment operators: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-6.

use qc_progs::Op;
use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{AddF, Done};

use crate::ir::{Immediate, ImmediateKind, Name};
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{opcodes, ops};
use crate::tests::{body, fte_progs};

// spec FTE-6.4, FTE-18.13: a store to a field of a call's entity takes the field's `ADDRESS` of
// the return global after the value; when the value is another call, the entity is copied out
// of the return global first and the `ADDRESS` reads the copy
#[test]
fn a_generated_body_stores_through_a_calls_entity() {
    let source = "entity() f; float() g; .float fl; void() t = { f().fl = 2; f().fl = g(); };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let body = &index.code(def("t"));
    let fl = Some(Name::Def(def("fl"), 0));
    assert_eq!(
        body.statements()
            .iter()
            .map(|s| (s.op, s.a, s.b))
            .collect::<Vec<_>>(),
        [
            (Op::Call0, Some(Name::Def(def("f"), 0)), None),
            (Op::Address, Some(Name::Return), fl),
            (
                Op::StorepF,
                Some(Name::Immediate(Immediate {
                    kind: ImmediateKind::Float,
                    words: [2.0_f32.to_bits(), 0, 0],
                })),
                Some(Name::Made(1))
            ),
            (Op::Call0, Some(Name::Def(def("f"), 0)), None),
            (Op::StoreF, Some(Name::Return), Some(Name::Made(4))),
            (Op::Call0, Some(Name::Def(def("g"), 0)), None),
            (Op::Address, Some(Name::Made(4)), fl),
            (Op::StorepF, Some(Name::Return), Some(Name::Made(6))),
            (Op::Done, None, None),
        ]
    );
}

// FTE-6.4, FTEF-29.5: a postfix on a field stores the stepped value through the field's
// `ADDRESS` by `STOREP_F`, as an assignment does
#[test]
fn a_generated_postfix_on_a_field_stores_through_its_address() {
    let source = "entity self; .float f; void() t = { self.f--; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let statements: Vec<_> = index
        .code(t)
        .statements()
        .iter()
        .map(|s| (s.op, s.a, s.b))
        .collect();
    let made = |at| Some(Name::Made(at));
    assert_eq!(statements[2].0, Op::Address);
    assert_eq!(statements[3], (Op::StorepF, made(1), made(2)));
}

// spec FTE-6.4: `e.f += x` reads the entity once, the field after the right side, and makes its
// ADDRESS after the value, as the pinned FTEQCC writes `find().health += 1`
#[test]
fn a_compound_store_to_a_field_reads_the_entity_once() {
    let p = fte_progs(".float health;\nentity() find = #1;\nvoid() t = { find().health += 1; };\n");
    assert_eq!(
        opcodes(&body(&p, "t")),
        ops(&[
            Opcode::Call0,
            Opcode::LoadF,
            AddF,
            Opcode::Address,
            Opcode::StorepF,
            Done
        ])
    );
}

// spec FTE-6.4: a store to a field makes its ADDRESS after the stored value, so the right side's
// call comes first, and a compound store or `++` reads the field after the right side, as the
// pinned FTEQCC writes each of these
#[test]
fn a_field_store_makes_its_address_after_the_value() {
    let p = fte_progs(
        "entity self;\n.float health;\n.vector origin;\nfloat() g = #2;\n\
         void() u = { self.health = g(); };\nvoid() w = { self.health += g(); };\n\
         void() x = { self.origin_x = g(); };\nvoid() y = { self.health++; };\n",
    );
    let store = ops(&[Opcode::Call0, Opcode::Address, Opcode::StorepF, Done]);
    assert_eq!(opcodes(&body(&p, "u")), store);
    assert_eq!(opcodes(&body(&p, "x")), store);
    assert_eq!(
        opcodes(&body(&p, "w")),
        ops(&[
            Opcode::Call0,
            Opcode::LoadF,
            AddF,
            Opcode::Address,
            Opcode::StorepF,
            Done
        ])
    );
    let y = opcodes(&body(&p, "y"));
    assert_eq!(y.first(), Some(&u32::from(Opcode::LoadF.number())));
    assert_eq!(
        y.get(y.len() - 3..),
        Some(ops(&[Opcode::Address, Opcode::StorepF, Done]).as_slice())
    );
}

// spec FTE-6.4: on id's opcodes, which have no `OP_STOREF_*`, a field is stored through its
// address
#[test]
fn a_field_store_is_through_its_address_on_id_s_opcodes() {
    let p = fte_progs(
        "entity self;\n.float health;\nvoid end_sys_fields;\n\
         void t(entity e) {\n\te.health = 5;\n}\n",
    );
    let statements = body(&p, "t");
    assert_eq!(
        statements[0].op,
        u32::from(Opcode::Address.number()),
        "{statements:?}"
    );
    assert_eq!(statements[1].op, u32::from(Opcode::StorepF.number()));
}

// spec FTE-6.4: on id's opcodes an `int` field is stored through its address by
// `OP_STOREP_FLD`, `QCC_StoreToPointer`'s opcode with no `OP_STOREP_I` (FTEF-6.18)
#[test]
fn an_int_field_is_stored_by_storep_fld_on_id_s_opcodes() {
    let p = fte_progs(
        "entity self;\n.int count;\nvoid end_sys_fields;\n\
         void t(entity e) {\n\te.count = 5i;\n}\n",
    );
    let statements = body(&p, "t");
    assert_eq!(statements[0].op, u32::from(Opcode::Address.number()));
    assert_eq!(
        statements[1].op,
        u32::from(Opcode::StorepFld.number()),
        "{statements:?}"
    );
}
