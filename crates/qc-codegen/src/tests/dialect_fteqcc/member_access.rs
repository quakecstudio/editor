// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-24 Member access as FTEQCC types it: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-24.

use qc_progs::Op;
use qc_progs::opcode::Opcode;

use crate::ir::Name;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{CLASS_HEADER, names_in};
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{body, fte_progs, global};

// FTEF-24.2, FTEF-26.2: a vector field's component reads the vector by `LOAD_V` and names its
// word; a global's component is the global's word; a field read once is not read again when
// `x + 0` folds to it
#[test]
fn a_generated_body_names_vector_components_and_reads_a_field_once() {
    let source = "entity self; .vector fv; .float f; vector v; float g; \
        void() t = { g = (self.fv).y + 1; g = v.z * 2; g = self.f + 0; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let statements: Vec<_> = index
        .code(def("t"))
        .statements()
        .iter()
        .map(|s| (s.op, s.a))
        .collect();
    let field = Some(Name::Def(def("self"), 0));
    assert_eq!(
        statements,
        [
            (Op::LoadV, field),
            (Op::AddF, Some(Name::MadeWord(0, 1))),
            (Op::MulF, Some(Name::Def(def("v"), 2))),
            (Op::LoadF, field),
            (Op::Done, None),
        ]
    );
}

// FTEF-24.2, FTE-18.13: a component of a call's vector is a word of the return global, and of
// the copy a jump makes of it once the jump has copied it
#[test]
fn a_generated_body_names_a_word_of_a_calls_vector() {
    let source = "vector() f; float k; void() t = { k = (f()).y * 2; if ((f()).z) k = 1; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let statements: Vec<_> = index
        .code(t)
        .statements()
        .iter()
        .map(|s| (s.op, s.a))
        .collect();
    assert_eq!(statements[1], (Op::MulF, Some(Name::ReturnWord(1))));
    assert_eq!(statements[3], (Op::StoreV, Some(Name::Return)));
    assert_eq!(statements[4], (Op::IfnotI, Some(Name::MadeWord(3, 2))));
}

// spec FTEF-24.18: under `qccx` an entity's `[f]` is its float field at the value `f`, and its
// `^[f]` its vector field, read and stored as any field; the field's value is read first
#[test]
fn qccx_indexes_entities_by_field() {
    let out = fte_progs(
        "#pragma flag enable qccx\nentity e; float f; float o; .entity owner; entity self;\n\
         vector v;\nvoid() main = { f = e[o]; e[o] = 3; v = e^[o]; e^[o] = v; \
         f = self.owner[o + 1]; };\n",
    );
    let main = body(&out, "main");
    let (e, f, o, v) = (
        global(&out, "e"),
        global(&out, "f"),
        global(&out, "o"),
        global(&out, "v"),
    );
    let op = |op: Opcode| u32::from(op.number());
    // Read from the pinned FTEQCC's progs of the same source.
    assert_eq!(
        (main[0].op, main[0].a, main[0].b, main[0].c),
        (op(Opcode::LoadF), e, o, f)
    );
    assert_eq!(
        (main[1].op, main[1].a, main[1].b),
        (op(Opcode::Address), e, o)
    );
    assert_eq!((main[2].op, main[2].b), (op(Opcode::StorepF), main[1].c));
    assert_eq!(
        (main[3].op, main[3].a, main[3].b, main[3].c),
        (op(Opcode::LoadV), e, o, v)
    );
    assert_eq!(
        (main[4].op, main[4].a, main[4].b),
        (op(Opcode::Address), e, o)
    );
    assert_eq!((main[5].op, main[5].a), (op(Opcode::StorepV), v));
    assert_eq!((main[6].op, main[6].a), (op(Opcode::AddF), o));
    assert_eq!(main[7].op, op(Opcode::LoadEnt));
    assert_eq!(
        (main[8].op, main[8].a, main[8].b),
        (op(Opcode::LoadF), main[7].c, main[6].c)
    );
}

// spec FTEF-24.17: a selector in parentheses that is no definition is read where it is
// written, and the field is its value, for a read, a store and a compound assignment
// spec FTEF-9.29: a class's member that is itself a field is read and stored as any member
#[test]
fn a_computed_field_selector_is_read_and_is_the_field() {
    let p = fte_progs(&format!(
        "{CLASS_HEADER}entity other;\n.float health;\nclass A {{ float f; .float fld; }};\n\
         void(A a) t = {{ a.fld = health; x = self.(a.fld); other.(a.fld) = x;\n\
                         self.(a.fld) += 3; }};\n\
         void(A a) use = {{ t(a); }};\n"
    ));
    assert_eq!(
        names_in(&p, "t"),
        [
            "STOREF_I",
            "LOADF_FLD",
            "LOADF_F",
            "LOADF_FLD",
            "STOREF_F",
            "LOADF_FLD",
            "FLDADDRESS",
            "ADDSTOREP_F"
        ]
    );
    let t = body(&p, "t");
    let member = global(&p, "A::__mfld");
    assert_eq!((t[1].b, t[3].b, t[5].b), (member, member, member));
    assert_eq!(
        (t[2].a, t[2].b, t[2].c),
        (global(&p, "self"), t[1].c, global(&p, "x"))
    );
    assert_eq!(t[4].b, t[3].c, "stored through the field read");
    assert_eq!(t[6].b, t[5].c);
}

// spec FTEF-24.2: a vector definition's component is the word its selector names, read and
// written in place.
#[test]
fn vector_components_lower() {
    let source = "vector v; float g;\n\
         void() t = { g = v.x; v.y = g; g = v_z; g = v.b + v.r; v.g = v.z * 2; };\n";
    let report = fteqcc_report(source.as_bytes());
    assert_eq!(report.lowered, 1, "{report:?}");
    // A constant vector's component is a constant, and an element's or a field's is read
    // through its base: none is a definition's word.
    for other in [
        "const vector c = '1 2 3'; float g; void() u = { g = c.y; };",
        "vector va[3]; float g; void() u = { g = va[1].y; va[2].z = g; };",
        "vector va[3]; float g, k; void() u = { g = va[k].z; va[k].x = g; };",
        "#pragma target fte\nvector va[3]; float g; int k; void() u = { g = va[k].z; };",
        "#pragma target fte_5529\nvector va[3]; float g; int k; void() u = { g = va[k].z; };",
        "#pragma target dp\nvector va[3]; float g; float k; void() u = { g = va[k].z; };",
        ".vector fv; entity e; float g; void() u = { g = e.fv.y; };",
    ] {
        fteqcc_report(other.as_bytes());
    }
}

// spec FTEF-24.8: an array's `length` is its size, a constant read from nothing.
#[test]
fn array_lengths_lower() {
    let source = "string sa[4]; float fa[3]; int k; float g;\n\
         void() t = { k = sa.length; g = fa.length + 1; };\n";
    let report = fteqcc_report(source.as_bytes());
    assert_eq!(report.lowered, 1, "{report:?}");
    // A struct's member named `length` is its word; an array named in parentheses is no
    // definition's name.
    let source = "struct { float w; float length; } s; string sa[4]; float g; int k;\n\
         void() t = { g = s.length; k = (sa).length; };\n\
         .float ff[3]; entity e; void() u = { k = e.ff.length; };\n\
         string() f = #1; void() v = { k = f().length; };\n";
    fteqcc_report(source.as_bytes());
    let report = fteqcc_report(
        b"struct { float w; float length; } s; float g; void() t = { g = s.length; };",
    );
    assert_eq!(report.lowered, 1, "{report:?}");
}

// spec FTEF-24.18: under `qccx` an entity's `[f]` and `^[f]` are its field at the value `f`,
// the field read before the entity, read and stored as a field is
#[test]
fn qccx_fields_lower() {
    let source = "#pragma flag enable qccx\nentity e; float f; float o; .entity owner; entity self;\n\
         vector v; float() fc = { return 1; }; float(float a) h = { return a; };\n\
         void() t = { f = e[o]; e[o] = 3; v = e^[o]; e^[o] = v; f = self.owner[o + 1]; \
         v = e^[fc(), h(2)]; e[o] = fc(); };\n";
    for pragma in ["", "#pragma target fte\n"] {
        let report = fteqcc_report(format!("{pragma}{source}").as_bytes());
        assert_eq!(report.lowered, 3, "{pragma}: {report:?}");
    }
}

// spec FTEF-24.1: the field an expression in parentheses selects is read, stored and updated on
// the entity.
#[test]
fn selected_fields_lower() {
    let report = fteqcc_report(
        b"#pragma target fte\nentity e; .float fl; var .float sel = fl; float x;\n\
          void() t = { e.(sel) = 1; x = e.(sel); e.(sel) += 2; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
}
