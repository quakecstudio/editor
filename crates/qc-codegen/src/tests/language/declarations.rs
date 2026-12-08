// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-11 Declarations: the tests that pin `docs/spec/language.md`, section QC-11.

use qc_progs::PROGS_DEF_SAVEGLOBAL;
use qc_progs::opcode::Opcode::{StoreF, StoreV};

use crate::tests::fixtures::declarations::defs_named;
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{
    body, fte_progs, function, global, immediate, immediate_vector, progs, st, words,
};

// spec QC-11.6, QC-20.2: an initialised global is a constant: its value is in the global area,
// it is not saved, and a literal of the same value is the constant.
#[test]
fn an_initialised_global_is_a_shared_constant() {
    let p = progs("float CONST = 3;\nfloat a;\nvoid() f = { a = 3; };\n");
    let k = global(&p, "CONST");
    assert_eq!(words(&p, k, 1), [3.0_f32.to_bits()]);
    assert_eq!(body(&p, "f")[0], st(StoreF, k, global(&p, "a"), 0));
    assert_eq!(defs_named(&p, "CONST")[0].0, 2, "a float, not saved");
}

// spec QC-11.10, QC-20.2: a local initialiser is stored once in the global area, and a later
// literal of its value is the local.
#[test]
fn a_local_initialiser_is_a_constant_too() {
    let p = progs("float a;\nvoid() f = { local float l = 5; a = 5; };\n");
    let l = global(&p, "l");
    assert_eq!(words(&p, l, 1), [5.0_f32.to_bits()]);
    assert_eq!(body(&p, "f")[0], st(StoreF, l, global(&p, "a"), 0));
}

// spec QC-11.11: a vector's initialiser does not initialise its components, so a component may
// be initialised over the vector's word.
#[test]
fn a_vector_initialiser_leaves_its_components() {
    let p = progs("vector v = '1 2 3';\nfloat v_x = 2;\n");
    let v = global(&p, "v");
    assert_eq!(words(&p, v, 3), [2.0_f32, 2.0, 3.0].map(f32::to_bits));
    assert_ne!(
        defs_named(&p, "v_y")[0].0 & PROGS_DEF_SAVEGLOBAL,
        0,
        "v_y is saved"
    );
}

// spec QC-11.2, QC-13.5: functions one declaration defines with one parameter list each have
// their own parameters, made when their bodies start.
#[test]
fn functions_of_one_declaration_have_their_own_parameters() {
    let p = progs("float(float x) a = { return x; }, b = { return x + 2; };\n");
    let (a, b) = (function(&p, "a"), function(&p, "b"));
    assert_ne!(a.parm_start, b.parm_start);
    let xs: Vec<u32> = defs_named(&p, "x").iter().map(|(_, ofs)| *ofs).collect();
    assert_eq!(
        xs,
        [
            u32::try_from(a.parm_start).unwrap(),
            u32::try_from(b.parm_start).unwrap()
        ]
    );
    assert_eq!(body(&p, "b")[0].a, b.parm_start);
}

// spec QC-11.7: a local vector's components are at its own words, not a field's components of
// the same names
#[test]
fn a_local_vectors_components_are_its_own() {
    let p = fte_progs(
        ".vector velocity;\nvoid() t = { vector velocity; velocity = '1 2 3'; velocity_z = 200; };\n",
    );
    let t = body(&p, "t");
    let local = t[0].b;
    assert_eq!(
        t[0],
        st(StoreV, immediate_vector(&p, [1.0, 2.0, 3.0]), local, 0)
    );
    assert_eq!(t[1], st(StoreF, immediate(&p, 200.0), local + 2, 0));
}

// spec QC-11.7: an entity's vector field at a constant index is its component's `.float` field,
// loaded, the first of the name at file level, as `e.f_y` is; a local of the name is not it.
// spec FTEF-9.29: a class's vector member's component is its class's member, not a global of the
// name.
#[test]
fn vector_field_components_lower() {
    let source = "entity self; float g; float(float x) fabs = #43;\n\
         void() e1 = { local float movedir_y = 1; g = movedir_y; }; .vector movedir;\n\
         void() t1 = { g = self.movedir[0]; }; void() t2 = { g = self.movedir[2]; };\n\
         void() t3 = { g = fabs(self.movedir[1]); };\n\
         void() t4 = { g = self.movedir[0] + self.movedir[1]; };\n\
         float mv_y; class C : entity { vector mv; }; C c; void() t5 = { g = c.mv[1]; };\n\
         void() t6 = { self.movedir[1] = 2; };\n";
    let report = fteqcc_report(format!("#pragma target fte\n{source}").as_bytes());
    // FTE-13.18: a store to a bare component is a store to its own field.
    assert_eq!(report.lowered, 7, "{report:?}");
    assert!(report.gaps.is_empty(), "{report:?}");
}
