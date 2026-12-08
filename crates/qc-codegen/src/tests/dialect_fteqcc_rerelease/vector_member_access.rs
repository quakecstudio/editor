// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-9 Vector member access: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-9.

use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{AddF, Done, MulF, StoreF};

use crate::tests::{body, fte_progs, global, immediate, st};

// spec FTE-9.3: `v.y` is the vector's second word
#[test]
fn a_vector_component_is_its_word() {
    let p = fte_progs("vector v;\nfloat a;\nvoid() t = { a = v.y; v.z = a; a = v[0]; };\n");
    let (v, a) = (global(&p, "v"), global(&p, "a"));
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, v + 1, a, 0),
            st(StoreF, a, v + 2, 0),
            st(StoreF, v, a, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-9.4: a store to an entity's vector field's component goes through ADDRESS of the
// component's field; `+=` reads it by LOAD_F, before the ADDRESS (FTE-6.4), as the pinned
// FTEQCC writes it
#[test]
fn an_entity_vectors_component_is_stored_through_its_field() {
    let p = fte_progs(
        ".vector origin;\nentity e;\nvoid() t = { e.origin.y = 5; e.origin[2] += 1; };\n",
    );
    let (e, y, z) = (
        global(&p, "e"),
        global(&p, "origin_y"),
        global(&p, "origin_z"),
    );
    let t = body(&p, "t");
    assert_eq!(t[0], st(Opcode::Address, e, y, t[0].c));
    assert_eq!(t[1], st(Opcode::StorepF, immediate(&p, 5.0), t[0].c, 0));
    assert_eq!(t[2], st(Opcode::LoadF, e, z, t[2].c));
    assert_eq!(t[3], st(AddF, t[2].c, immediate(&p, 1.0), t[3].c));
    assert_eq!(t[4], st(Opcode::Address, e, z, t[4].c));
    assert_eq!(t[5], st(Opcode::StorepF, t[3].c, t[4].c, 0));
}

// spec FTE-9.1: `v.x` is the first word; on an entity, `.x` is a field named `x`
#[test]
fn x_is_a_component_of_a_vector_and_a_field_of_an_entity() {
    let p =
        fte_progs(".float x;\nentity e;\nvector v;\nfloat a;\nvoid() t = { a = v.x; a = e.x; };\n");
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, global(&p, "v"), global(&p, "a"), 0));
    assert_eq!(
        t[1],
        st(Opcode::LoadF, global(&p, "e"), global(&p, "x"), t[1].c)
    );
}

// spec FTE-9.4: `.x` and `.z` of an entity's vector field are stored through `v_x` and `v_z`
#[test]
fn each_component_of_an_entity_vector_is_its_own_field() {
    let p =
        fte_progs(".vector origin;\nentity e;\nvoid() t = { e.origin.x = 1; e.origin.z = 2; };\n");
    let t = body(&p, "t");
    assert_eq!((t[0].a, t[0].b), (global(&p, "e"), global(&p, "origin_x")));
    assert_eq!((t[2].a, t[2].b), (global(&p, "e"), global(&p, "origin_z")));
}

// spec FTE-9.5: `e.v.y` and `e.v[0]` are the component fields `e.v_y` and `e.v_x`, read by
// LOAD_F of the component's own definition and stored through its own ADDRESS (QC-11.12: the
// component's definition, which under id's layout follows the vector field's)
#[test]
fn a_vector_fields_component_is_its_own_field() {
    let p = fte_progs(
        ".vector v; entity e; float x;\nvoid() t = { x = e.v.y; e.v[0] = x; x = e.v_z; };\n",
    );
    let (e, x) = (global(&p, "e"), global(&p, "x"));
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Opcode::LoadF, e, global(&p, "v_y"), x),
            st(Opcode::Address, e, global(&p, "v_x"), t[1].c),
            st(Opcode::StorepF, x, t[1].c, 0),
            st(Opcode::LoadF, e, global(&p, "v_z"), x),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-9.3: a parenthesised vector field is loaded as a copy and its component is the
// copy's word, as a value, an argument and a store's target
#[test]
fn a_parenthesised_vector_fields_component_is_a_word_of_its_copy() {
    let p = fte_progs(
        "entity world; .vector fv; float gf0; void(float f) ff1 = #1;\nvoid() t = { \
         gf0 = (world.fv).z * 2; ff1((world.fv).y); (world.fv).x = 1; };\n",
    );
    let (world, fv, gf0, ff1) = (
        global(&p, "world"),
        global(&p, "fv"),
        global(&p, "gf0"),
        global(&p, "ff1"),
    );
    let t = body(&p, "t");
    let (a, b, c) = (t[0].c, t[2].c, t[5].c);
    assert_eq!(
        t,
        [
            st(Opcode::LoadV, world, fv, a),
            st(MulF, a + 2, immediate(&p, 2.0), gf0),
            st(Opcode::LoadV, world, fv, b),
            st(StoreF, b + 1, 4, 0),
            st(Opcode::Call1, ff1, 0, 0),
            st(Opcode::LoadV, world, fv, c),
            st(StoreF, immediate(&p, 1.0), c, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-9.6: a component of a call's vector value is the word of the alias, read from the
// temporary a later clobber copies the value to, not from the return global
#[test]
fn a_components_of_a_calls_value_follows_the_alias_to_its_copy() {
    let p = fte_progs(
        "vector gv0; float gf0; vector(vector v) normalize = #9; float(float f) ff1 = #1;\n\
         void() t = { gf0 = (normalize(gv0)).y + ff1(1); gf0 = (normalize(gv0)).z; };\n",
    );
    let (gv0, gf0, normalize, ff1) = (
        global(&p, "gv0"),
        global(&p, "gf0"),
        global(&p, "normalize"),
        global(&p, "ff1"),
    );
    let t = body(&p, "t");
    let copy = t[3].b;
    assert_eq!(
        t,
        [
            st(Opcode::StoreV, gv0, 4, 0),
            st(Opcode::Call1, normalize, 0, 0),
            st(StoreF, immediate(&p, 1.0), 4, 0),
            st(Opcode::StoreV, 1, copy, 0),
            st(Opcode::Call1, ff1, 0, 0),
            st(AddF, copy + 1, 1, gf0),
            st(Opcode::StoreV, gv0, 4, 0),
            st(Opcode::Call1, normalize, 0, 0),
            st(StoreF, 3, gf0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-9.6: a word of a call's value is a word of its alias: a component field statement
// of a call's entity copies nothing, a shortened `NOT` of a component revives the alias and
// tests the copy's word, and a cast keeps the word
#[test]
fn a_word_of_a_calls_value_follows_its_alias() {
    let p = fte_progs(
        "entity self; .vector fv; vector(vector v) normalize = #9; entity() fe = { return self; };\n\
         void() g = {}; float x; vector v;\n\
         void() a = { fe().fv.y; g(); };\n\
         void() b = { if (!(normalize(v)).y) x = 1; };\n\
         void() c = { x = (float)(normalize(v)).y; };\n",
    );
    let (fe, g, x) = (global(&p, "fe"), global(&p, "g"), global(&p, "x"));
    assert_eq!(
        body(&p, "a"),
        [
            st(Opcode::Call0, fe, 0, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Done, 0, 0, 0)
        ]
    );
    let b = body(&p, "b");
    assert_eq!(b[2].op, u32::from(Opcode::StoreV.number()));
    assert_eq!(b[2].a, 1);
    assert_eq!(b[3], st(Opcode::If, b[2].b + 1, 2, 0));
    assert_eq!(body(&p, "c")[2], st(StoreF, 2, x, 0));
}
