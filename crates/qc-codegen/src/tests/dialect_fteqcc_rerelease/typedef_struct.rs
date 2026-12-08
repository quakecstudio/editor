// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-14 typedef struct and member access: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-14.

use qc_progs::Op;
use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{AddF, Call1, Done, MulF, StoreF, StoreV};

use crate::ir::Name;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{STRUCT, global_words, numbers, ops_of, string_word};
use crate::tests::{body, compile_fteqcc, fte_progs, global, immediate, st};

// FTE-13.1, FTEF-31.8: a vector local's aggregate stores each element to its component, and a
// `.vector` field at a constant index is its component's field, read by `LOAD_F`
// spec FTE-14.10: a vector's braces are floats each folded into the statement that made it, as
// the pinned FTEQCC folds the `LOAD_F` here into the first component (`-Tid`, 2026-11-22)
#[test]
fn a_generated_aggregate_stores_each_component() {
    let source = "entity self; .vector md; void() t = { vector v = { self.md[0], 2, 3 }; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let body = &index.code(def("t"));
    let generated = body.statements();
    let v = index.locals(body).first().map(|&(_, id)| id).unwrap();
    assert_eq!(generated[0].op, Op::LoadF);
    assert_eq!(generated[0].b, Some(Name::Def(def("md_x"), 0)));
    assert_eq!(generated[0].c, Some(Name::Def(v, 0)));
    let stores: Vec<_> = generated[1..3].iter().map(|s| (s.op, s.b)).collect();
    assert_eq!(
        stores,
        [
            (Op::StoreF, Some(Name::Def(v, 1))),
            (Op::StoreF, Some(Name::Def(v, 2))),
        ]
    );
}

// spec FTE-14.5: a struct takes its layout's words, and a member is its word
#[test]
fn a_struct_member_is_a_word_of_the_struct() {
    let p = fte_progs(&format!(
        "{STRUCT}P p;\nfloat after;\nfloat g;\nvoid() t = {{ g = p.f; p.f = 3; }};\n"
    ));
    let (p_ofs, g) = (global(&p, "p"), global(&p, "g"));
    assert_eq!(global(&p, "after"), p_ofs + 2);
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, p_ofs + 1, g, 0),
            st(StoreF, immediate(&p, 3.0), p_ofs + 1, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-14.6: a struct is copied by STORE_V for each three words and STORE_F for the rest
#[test]
fn a_struct_is_copied_by_word_groups() {
    let p =
        fte_progs("typedef struct { vector v; float f; } Q;\nQ a;\nQ b;\nvoid() t = { b = a; };\n");
    let (a, b) = (global(&p, "a"), global(&p, "b"));
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreV, a, b, 0),
            st(StoreF, a + 3, b + 3, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-14.7: a struct's initialiser writes each member at its word, an array one group per
// element
#[test]
fn a_struct_initialiser_writes_its_members_in_order() {
    let p = fte_progs(&format!(
        "{STRUCT}P ps[] = {{ {{ \"x\", 1 }}, {{ \"y\", 2 }} }};\n"
    ));
    assert_eq!(
        global_words(&p, "ps", 4),
        [
            string_word(&p, "x"),
            1.0_f32.to_bits(),
            string_word(&p, "y"),
            2.0_f32.to_bits()
        ]
    );
}

// spec FTE-14.9: a struct local of two words initialised with a struct value is copied, on
// the standard target, by STORE_FLD of each word
#[test]
fn a_struct_locals_initialiser_is_copied_by_store_fld() {
    let p = fte_progs(
        "void(string e) error = #10;\ntypedef struct { float f; string s; } P;\nP ps[2]; float x;\n\
         void() t = { P p = ps[x]; x = p.f; };\n",
    );
    let (x, get, local) = (global(&p, "x"), global(&p, "ArrayGet*ps"), global(&p, "p"));
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(MulF, x, immediate(&p, 2.0), t[0].c),
            st(StoreF, t[0].c, 4, 0),
            st(Call1, get, 0, 0),
            st(StoreF, 1, t[3].b, 0),
            st(AddF, t[0].c, immediate(&p, 1.0), 4),
            st(Call1, get, 0, 0),
            st(StoreF, 1, t[6].b, 0),
            st(Opcode::StoreFld, t[3].b, local, 0),
            st(Opcode::StoreFld, t[6].b, local + 1, 0),
            st(StoreF, local, x, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-14.5, FTE-9.1: `(gst.v).y` of a struct's vector member is the member's word after
// its first, as `gst.v.z` is, with no field load
#[test]
fn a_struct_members_component_is_its_word() {
    let p = fte_progs(
        "typedef struct { float a; vector v; } S; S gst; float x;\n\
         void() t = { x = (gst.v).y; x = gst.v.z; };\n",
    );
    let (gst, x) = (global(&p, "gst"), global(&p, "x"));
    assert_eq!(
        body(&p, "t"),
        [
            st(StoreF, gst + 2, x, 0),
            st(StoreF, gst + 3, x, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-14.9: a struct local of two words initialised with a struct definition of its type
// is copied, on the standard target, by STORE_FLD of each word, written from the semantic model
#[test]
fn a_struct_local_copies_a_definition_word_by_word() {
    let p = fte_progs(
        "typedef struct { float f; string s; } P;\nP a; float x;\n\
         void() t = { P p = a; x = p.f; };\n",
    );
    let (a, x, local) = (global(&p, "a"), global(&p, "x"), global(&p, "p"));
    assert_eq!(
        body(&p, "t"),
        [
            st(Opcode::StoreFld, a, local, 0),
            st(Opcode::StoreFld, a + 1, local + 1, 0),
            st(StoreF, local, x, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-14.9: a local's initialiser is stored three words at a time by `OP_STORE_V`, two
// left by `OP_STORE_I64`, which the standard target writes as `OP_STORE_FLD` of each, and one
// left by the local's own type
#[test]
fn a_locals_initialiser_is_stored_by_threes_a_pair_and_a_word() {
    use qc_progs::Op::{StoreF, StoreFld, StoreI64, StoreS, StoreV};
    let source = "typedef struct { float a; vector b; float c; } five;\n\
                  typedef struct { vector a; float b; } four;\n\
                  five g5;\nfour g4;\n__double k;\nstring s;\nfloat *gp;\n\
                  void() f = { local five l5 = g5; local four l4 = g4; local __double d = k;\n\
                  local string ls = s; local float *lp = gp; };\n";
    assert_eq!(
        ops_of(source),
        numbers([
            StoreV, StoreFld, StoreFld, StoreV, StoreF, StoreFld, StoreFld, StoreS, StoreF
        ])
    );
    assert_eq!(
        ops_of(&format!("#pragma target fte\n{source}")),
        numbers([StoreV, StoreI64, StoreV, StoreF, StoreI64, StoreS, StoreF])
    );
}

// spec FTE-14.10: a local struct's braces store each value to its member in turn, by the
// store of the member's type, in the members' order or the one a `.name =` gives; then each
// member no value was stored at is stored a zero, a union's other members not, and of an
// array member only its first element; a value of another type is cast to its member's, a
// float for a vector `'1 1 1'` times it or a vector constant, and an array member's braces are
// its elements', each braces of its own type. The opcodes are the pinned FTEQCC's for these
// bodies (`-Tid`), recorded on 2026-11-21
#[test]
fn a_local_structs_braces_store_each_member() {
    use qc_progs::Op::{AddF, Call0, MulF, MulFv, MulVf, StoreF, StoreFld, StoreS, StoreV};
    let progs = compile_fteqcc(
        "struct In { float x; float y; };\n\
         struct Out { float a; struct In in; vector v; float xs[2]; };\n\
         struct Pair { float a; vector b; string s; };\n\
         struct Two { float a; float b; };\n\
         union U { float a; float b; };\n\
         float() two = { return 2; };\n\
         void() d_two = { struct Two p = { 1, 2 }; };\n\
         void() d_mixed = { struct Pair p = { 1, '0 0 1', \"x\" }; };\n\
         void() d_designated = { struct Pair q = { .s = \"y\" }; };\n\
         void() d_values = { float n = 3; struct Two p = { n + 1, two() }; struct Two q = { 5 }; };\n\
         void() d_union = { union U u = { 3 }; };\n\
         void() d_nested = { float n = 9; struct Out o = { 1, { 2, 3 }, { 4, 5, n }, { 7, 8 } }; };\n\
         void() d_partial = { struct Out o = { 1 }; };\n\
         struct SA { float a[2]; float b; };\n\
         struct SV { vector v[2]; float c; };\n\
         void() d_exact = { struct SA s = { {1, 2}, 3 }; };\n\
         void() d_fewer = { struct SA s = { {1}, 3 }; };\n\
         void() d_vecs = { struct SV s = { { '1 2 3', {4, 5, 6} }, 7 }; };\n\
         void(vector v) d_wide = { struct Pair s = { 1, v * 2 }; };\n\
         void(float x) d_narrow = { struct Pair s = { 1, x * 2 }; };\n\
         void() d_lit = { struct Pair s = { 1, 2 }; };\n\
         void(float x) d_name = { struct Pair s = { 1, x }; };\n\
         void() d_short = { struct Pair s = { 1, {1, 2} }; };\n\
         void(float x) d_vl = { vector v = { x + 1, 2, 3 }; };\n\
         void(float x) d_vm = { struct Pair p = { 1, { x * 2, 5, 6 }, \"q\" }; };\n\
         void(float x) d_vs = { vector v = { x, 2 }; };\n\
         void() d_const = { const struct Pair p = { 1, '0 0 1', \"x\" }; };\n",
    )
    .unwrap()
    .progs;
    let ops = |name: &str| -> Vec<u32> {
        let mut ops: Vec<u32> = body(&progs, name).iter().map(|s| s.op).collect();
        ops.pop();
        ops
    };
    assert_eq!(ops("d_two"), numbers([StoreF, StoreF]));
    assert_eq!(ops("d_mixed"), numbers([StoreF, StoreV, StoreS]));
    assert_eq!(ops("d_designated"), numbers([StoreS, StoreF, StoreV]));
    assert_eq!(
        ops("d_values"),
        numbers([StoreF, AddF, Call0, StoreF, StoreF, StoreF])
    );
    assert_eq!(ops("d_union"), numbers([StoreF]));
    assert_eq!(ops("d_nested"), numbers([StoreF; 9]));
    assert_eq!(
        ops("d_partial"),
        numbers([StoreF, StoreFld, StoreFld, StoreV, StoreF])
    );
    // An array member's braces, as many as its elements or fewer, the rest not filled.
    assert_eq!(ops("d_exact"), numbers([StoreF, StoreF, StoreF]));
    assert_eq!(ops("d_fewer"), numbers([StoreF, StoreF]));
    // Each element of an array of vectors, a value or its own braces of three floats.
    assert_eq!(
        ops("d_vecs"),
        numbers([StoreV, StoreF, StoreF, StoreF, StoreF])
    );
    // The member's own type folded into it; a float cast to a vector member, then folded.
    assert_eq!(ops("d_wide"), numbers([StoreF, MulVf, StoreS]));
    assert_eq!(ops("d_narrow"), numbers([StoreF, MulF, MulFv, StoreS]));
    assert_eq!(ops("d_lit"), numbers([StoreF, StoreV, StoreS]));
    assert_eq!(ops("d_name"), numbers([StoreF, MulFv, StoreS]));
    // A vector's braces of fewer than three floats store those, and fill no other word.
    assert_eq!(ops("d_short"), numbers([StoreF, StoreF, StoreF, StoreS]));
    // A vector's braces, a local's or a member's, each value folded into what made it.
    assert_eq!(ops("d_vl"), numbers([AddF, StoreF, StoreF]));
    assert_eq!(ops("d_vm"), numbers([StoreF, MulF, StoreF, StoreF, StoreS]));
    assert_eq!(ops("d_vs"), numbers([StoreF, StoreF]));
    let vl = body(&progs, "d_vl");
    assert_eq!((vl[1].b, vl[2].b), (vl[0].c + 1, vl[0].c + 2));
    // A `const` local's braces are its value at compile time: no statement.
    assert_eq!(ops("d_const"), Vec::<u32>::new());
    // Each value goes to its member's own words.
    let p = body(&progs, "d_two");
    assert_eq!(p[1].b, p[0].b + 1);
    let mixed = body(&progs, "d_mixed");
    assert_eq!((mixed[1].b, mixed[2].b), (mixed[0].b + 1, mixed[0].b + 4));
    let named = body(&progs, "d_designated");
    assert_eq!((named[1].b, named[2].b), (named[0].b - 4, named[0].b - 3));
    let nested = body(&progs, "d_nested");
    let first = nested[1].b;
    let stored: Vec<i32> = nested[1..9].iter().map(|s| s.b).collect();
    assert_eq!(stored, (first..first + 8).collect::<Vec<i32>>());
    // The sum is folded into the member, and the call's value stored from the return global.
    let values = body(&progs, "d_values");
    assert_eq!(values[1].c + 1, values[3].b);
}

// spec FTE-14.10: braces of a struct with a member that starts at no word, a bitfield, are not
// followed and are refused, not stored to the wrong members; nor are designated and positional
// parts mixed
#[test]
fn braces_the_model_cannot_place_are_refused() {
    for body in [
        "struct Bits { float a; int b:4; float c; };\nvoid() f = { struct Bits p = { 1, 2 }; };\n",
        "struct P { float a; string s; };\nvoid() f = { struct P p = { 1, .s = \"y\" }; };\n",
    ] {
        assert!(compile_fteqcc(body).is_err(), "{body}");
    }
}

// spec FTE-14.9: each element of a local array's initialiser is stored as a local's initialiser
// is: a double's or a 64-bit integer's by `OP_STORE_FLD` of each word on the standard target
#[test]
fn an_array_initialisers_elements_are_stored_as_initialisers() {
    use qc_progs::Op::{StoreF, StoreFld, StoreI64};
    let source = "__double k;\nfloat x;\n\
                  void() f = { local __double da[2] = {k, k}; local float fa[2] = {x, x}; };\n";
    assert_eq!(
        ops_of(source),
        numbers([StoreFld, StoreFld, StoreFld, StoreFld, StoreF, StoreF])
    );
    assert_eq!(
        ops_of(&format!("#pragma target fte\n{source}")),
        numbers([StoreI64, StoreI64, StoreF, StoreF])
    );
}

// spec FTE-14.9, FTEF-32.15: a local array of vectors' braces are its elements', each stored
// by `OP_STORE_V`, however many there are; a vector's own are its components'
#[test]
fn an_array_of_vectors_is_initialised_an_element_at_a_time() {
    let progs = compile_fteqcc(
        "vector w;\nvector u;\n\
         void() f = { local vector va[2] = {w, u}; local vector vb[3] = {w, u, w}; };\n",
    )
    .unwrap()
    .progs;
    let (w, u) = (global(&progs, "w"), global(&progs, "u"));
    let t = body(&progs, "f");
    let sources: Vec<i32> = t[..5].iter().map(|s| s.a).collect();
    assert_eq!(sources, [w, u, w, u, w]);
    assert!(t[..5].iter().all(|s| s.op == u32::from(StoreV.number())));
    assert_eq!(t[1].b, t[0].b + 3);
}
