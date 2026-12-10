// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-11 Declarations: the tests that pin `docs/spec/language.md`, section QC-11.

use std::rc::Rc;

use qc_diag::Code;
use qc_syntax::Dialect;

use crate::lower::lower_file;
use crate::resolve::{ResolveOptions, resolve_module};
use crate::symbol::{DefKind, FileId};
use crate::tests::fixtures::definitions::{fte_codes, vanilla_codes};
use crate::tests::fixtures::dialect_resolution::all_codes;
use crate::tests::fixtures::resolution::resolved_codes;
use crate::tests::fixtures::tree::{kinds, node, typed_body};
use crate::tests::fixtures::vanilla_checks::vanilla_diags;
use crate::tests::{FLOAT, d, fte_index_of, index_of, nth_offset};
use crate::tree::{Init, Kind, Stmt};
use crate::ty::{SimpleType, Type};

// spec QC-11.3: a literal of another type than the definition's, or any literal for an entity,
// void or field, is "wrong immediate type"; a frame macro is a float
// spec QCD-3.7: the error is E0207 "wrong immediate type for NAME", at the initialiser
#[test]
fn vanilla_literals_must_have_the_definitions_type() {
    for source in [
        "float x = \"a\";\n",
        "entity e = 1;\n",
        ".float fl = 1;\n",
        "string s = 1;\n",
        "vector v = 1;\n",
        "void vv = 1;\n",
        "float x = '1 2 3';\n",
        "$frame a\nstring x = $a;\n",
        "void() g = { local entity e = 1; };\n",
        "void() g = { local string s = 1; };\n",
    ] {
        assert_eq!(vanilla_codes(source), [Code::E0207], "{source:?}");
    }
    for source in [
        "string s = \"\";\n",
        "float x = -1;\n",
        "vector v = '0 0 0';\n",
        "$frame a\nfloat x = $a;\n",
        "void() g = { local float x = 1; };\n",
    ] {
        assert_eq!(vanilla_codes(source), [], "{source:?}");
    }
    let index = index_of("float x = \"a\";\n");
    let d = &index.diagnostics[0].diagnostic;
    assert_eq!(d.message, "wrong immediate type for x");
    assert_eq!(d.span.start, "float x = ".len());
}

// spec QC-11.11: a vector's initialiser does not initialise its components under the vanilla
// profile
// spec FTEF-19.58: under FTEQCC the components have the vector's words
#[test]
fn a_vectors_components_and_its_initialiser() {
    assert_eq!(vanilla_codes("vector v = '1 2 3';\nfloat v_x = 2;\n"), []);
    assert_eq!(vanilla_codes("vector v = '1 2 3';\nfloat v_x = 1;\n"), []);
    assert_eq!(fte_codes("vector v = '1 2 3';\nfloat v_x = 1;\n"), []);
    assert_eq!(
        fte_codes("vector v = '1 2 3';\nfloat v_x = 2;\n"),
        [Code::E0363]
    );
    assert_eq!(fte_codes("float x = 0x10;\nfloat x = 16;\n"), []);
}

// spec QC-11.12: a field component is of a type no `.float` written in the source is, in
// either order, while a `float` component is a `float`
#[test]
fn field_components_have_their_own_type() {
    assert_eq!(vanilla_codes(".vector fv;\n.float fv_x;\n"), [Code::E0205]);
    assert_eq!(vanilla_codes(".float fv_x;\n.vector fv;\n"), [Code::E0205]);
    assert_eq!(vanilla_codes(".vector fv;\n.vector fv;\n"), []);
    assert_eq!(vanilla_codes("vector v;\nfloat v_x;\n"), []);
    // FTEQCC compares types structurally.
    assert_eq!(fte_codes(".vector fv;\n.float fv_x;\n"), []);
    assert_eq!(fte_codes(".float fv_x;\n.vector fv;\n"), []);
}

// spec QC-11.13: a local, or the global it is, is initialised once
#[test]
fn locals_are_initialised_once() {
    for source in [
        "float x = 1;\nvoid() g = { local float x = 2; };\n",
        "float x;\nvoid() g = { local float x = 2; };\nvoid() h = { local float x = 3; };\n",
        "void() g = { local float y = 1; local float y = 2; };\n",
    ] {
        assert!(vanilla_codes(source).contains(&Code::E0206), "{source:?}");
    }
    assert!(
        !vanilla_codes("float x;\nvoid() g = { local float x = 1; };\n").contains(&Code::E0206)
    );
    // FTEQCC keeps no plain local initialised; a `const` or `static` one it compares.
    assert_eq!(
        fte_codes("void() g = { float x = 1; float x = 2; };\n"),
        [Code::W0207]
    );
    assert_eq!(
        fte_codes("void() g = { static float x = 1; static float x = 2; };\n"),
        [Code::E0363]
    );
    assert_eq!(
        fte_codes("void() g = { const float x = 1; const float x = 2; };\n"),
        [Code::W0207, Code::E0363]
    );
}

// spec QC-11.7: an array of vectors has no components (FTEF-19.58: `!arraysize`)
#[test]
fn vector_arrays_have_no_components() {
    assert_eq!(fte_codes("vector v[2];\nvector v_x;\n"), []);
    assert_eq!(fte_codes("vector v;\nvector v_x;\n"), [Code::E0205]);
}

// spec QC-11.5: a local declared again in its function with the same type is that local
// again, with no warning; QCD-7.3 is for a global only.
#[test]
fn a_local_declared_twice_is_one_local() {
    let index = index_of("void() f = { local float x; local float x; x = 1; };");
    assert_eq!(all_codes(&index), Vec::<Code>::new());
    assert_eq!(index.defs.iter().filter(|d| d.name == "x").count(), 1);
}

// spec QC-11.7: under FTEQCC too, a vector local has components, and they shadow a global
// of the same name (FTE-22.1).
#[test]
fn shadowing_vectors_have_components() {
    let index = fte_index_of("float org_x;\nvoid(vector org) f = { org_x = 1; };\n");
    assert_eq!(all_codes(&index), Vec::<Code>::new());
    let used = index
        .refs
        .iter()
        .find(|r| index.defs[r.def.index()].name == "org_x")
        .unwrap();
    assert_eq!(index.defs[used.def.index()].kind, DefKind::Param);
}

// spec QC-11.5: a function's body after its prototype declares the same definition again, so
// go-to-definition from the body's name jumps to the prototype and find-references lists the
// body with the declarations.
#[test]
fn a_redeclaration_names_its_definition() {
    let source = "void() f;\nvoid() g = { f(); };\nvoid() f = { };";
    let index = index_of(source);
    let prototype = nth_offset(source, "f", 0);
    let body = nth_offset(source, "f", 2);
    let (def, location) = index
        .definition_at(FileId::new(0), body)
        .expect("the prototype");
    assert_eq!(location.span.start, prototype);
    let starts: Vec<usize> = index
        .references(def, true)
        .iter()
        .map(|l| l.span.start)
        .collect();
    assert_eq!(starts, [prototype, body, nth_offset(source, "f", 1)]);
    // Without the declarations, only the call.
    assert_eq!(index.references(def, false).len(), 1);
}

// spec QC-11.5: a second declaration with another type is reported and still names the first
// definition.
#[test]
fn a_mismatched_redeclaration_names_its_definition() {
    let source = "float x;\nstring x;";
    let index = index_of(source);
    let second = nth_offset(source, "x", 1);
    let (def, location) = index
        .definition_at(FileId::new(0), second)
        .expect("the first x");
    assert_eq!(location.span.start, nth_offset(source, "x", 0));
    assert_eq!(index.redeclarations.len(), 1);
    assert_eq!(index.redeclarations[0].def, def);
}

// spec QC-11.1: a file is a sequence of declarations; each name becomes a definition.
#[test]
fn file_level_names_become_definitions() {
    let index = index_of("float a;\nvector b;\nstring c;");
    let names: Vec<&str> = index.defs.iter().map(|d| d.name.as_str()).collect();
    // The vector's components follow it (QC-11.7).
    assert_eq!(names, ["a", "b", "b_x", "b_y", "b_z", "c"]);
    assert!(index.defs.iter().all(|d| d.kind == DefKind::Global));
}

// spec QC-11.7: a vector global declares float globals `v_x`, `v_y` and `v_z`, which a body
// uses by name.
#[test]
fn vector_global_declares_its_components() {
    let index = index_of("vector v;\nvoid() f = { v_x = v_y + v_z; };");
    let float = Type::Simple(SimpleType::Float);
    for name in ["v_x", "v_y", "v_z"] {
        let def = index.defs.iter().find(|d| d.name == name).unwrap();
        assert_eq!(def.ty, float);
        assert_eq!(def.kind, DefKind::Global);
    }
    assert!(index.diagnostics.is_empty(), "{:?}", index.diagnostics);
}

// spec QC-11.7: a `.vector` field declares `.float` fields `f_x`, `f_y` and `f_z`.
#[test]
fn vector_field_declares_float_fields() {
    let index = index_of(".vector o;\nentity e;\nvoid() f = { e.o_z = 1; };");
    let def = index.defs.iter().find(|d| d.name == "o_z").unwrap();
    assert_eq!(def.kind, DefKind::Field);
    let float_field = Type::Field(Rc::new(Type::Simple(SimpleType::Float)));
    assert_eq!(def.ty, float_field);
    assert!(index.diagnostics.is_empty(), "{:?}", index.diagnostics);
}

// spec QC-11.7: a vector parameter and a vector local have components in the function's
// scope, which no other function sees (QC-12.4).
#[test]
fn vector_params_and_locals_declare_components() {
    let index = index_of(
        "void(vector org) f = { local vector d; d_x = org_y; };\n\
         void() g = { org_x = 1; };",
    );
    let unknown: Vec<&str> = index
        .diagnostics
        .iter()
        .filter(|d| d.diagnostic.code == Code::E0301)
        .map(|d| d.diagnostic.message.as_str())
        .collect();
    assert_eq!(unknown, ["Unknown value \"org_x\""]);
    let param_x = index.defs.iter().find(|d| d.name == "org_x").unwrap();
    assert_eq!(param_x.kind, DefKind::Param);
    let local_x = index.defs.iter().find(|d| d.name == "d_x").unwrap();
    assert_eq!(local_x.kind, DefKind::Local);
}

// spec QC-11.7: a component is an ordinary name, so a float of the same name declared before
// is the component, and one of another type is a type mismatch (QC-11.5).
#[test]
fn a_component_name_follows_redeclaration_rules() {
    assert!(resolved_codes("float v_x;\nvector v;").is_empty());
    assert_eq!(resolved_codes("string v_x;\nvector v;"), [Code::E0205]);
}

// spec QC-11.7: a vector local that reuses a vector global (QC-12.3) adds no components, and
// its components, the global's, raise no "local is the global" warning of their own.
#[test]
fn a_reused_vector_adds_no_components() {
    let index = index_of("vector v;\nvoid() f = { local vector v; v_x = 1; };");
    assert_eq!(index.defs.iter().filter(|d| d.name == "v_x").count(), 1);
    let warnings: Vec<Code> = index
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.code)
        .collect();
    assert_eq!(warnings, [Code::W0201]);
}

// spec QC-11.8: a global of function type is a function, not a variable.
#[test]
fn function_type_global_is_a_function() {
    let index = index_of("void() f = {};");
    assert_eq!(index.defs[0].kind, DefKind::Function);
}

// spec QC-11.9: a field declared at file level is a field definition.
#[test]
fn field_at_file_level_is_a_field() {
    let index = index_of(".float health;");
    assert_eq!(index.defs[0].kind, DefKind::Field);
}

// spec QC-11.5: a name may be declared repeatedly with the same type and refer to one
// definition (prototype then body).
#[test]
fn prototype_then_body_is_one_definition() {
    let index = index_of("void() f;\nvoid() f = {};\nvoid() f;");
    let fs: Vec<_> = index.defs.iter().filter(|d| d.name == "f").collect();
    assert_eq!(fs.len(), 1);
    assert!(fs[0].initialized);
    assert!(index.diagnostics.is_empty());
}

// spec QC-11.8: a function defined by a body is not reported as undefined.
#[test]
fn defined_function_is_not_reported() {
    assert!(index_of("void() f = {};").diagnostics.is_empty());
}

// spec QC-11.8: a function defined by a builtin number is defined (it has an initialiser).
#[test]
fn builtin_function_is_defined() {
    assert!(index_of("void() f = #1;").diagnostics.is_empty());
}

// spec QC-11.9, QCD-3.8: a local field or function is "Fields and functions must be
// global".
#[test]
fn local_field_is_e0208() {
    let index = index_of("void() f = { local .float g; };");
    assert!(
        index
            .diagnostics
            .iter()
            .any(|d| d.diagnostic.code == Code::E0208)
    );
}

// spec QC-11.7: a vector local whose component name is a global reuses that global without
// the warning of QCD-7.3, since the source never names the component; the others are new.
#[test]
fn a_vector_local_component_reuses_a_global_silently() {
    let index = index_of("float v_x;\nvoid() f = { local vector v; v_x = v_y; };\n");
    assert!(index.diagnostics.is_empty(), "{:?}", index.diagnostics);
    let v_x: Vec<_> = index.defs.iter().filter(|d| d.name == "v_x").collect();
    assert_eq!(v_x.len(), 1);
    assert_eq!(v_x[0].kind, DefKind::Global);
    let v_y = index.defs.iter().find(|d| d.name == "v_y").unwrap();
    assert_eq!(v_y.kind, DefKind::Local);
}

// spec QC-11.5: a redeclaration whose type is unknown, the type of a declaration the parser
// read only in part, is no type mismatch in vanilla, whichever of the two is unknown.
#[test]
fn an_unknown_type_is_no_vanilla_mismatch() {
    let parse = qc_syntax::parse_with(b"float x;\nfloat x;\n", Dialect::Vanilla);
    let lowered = lower_file(&parse, Dialect::Vanilla, crate::FileId::new(0));
    for unknown in [0, 1] {
        let mut file = lowered.clone();
        file.decls[unknown].ty = Type::Unknown;
        let index = resolve_module(&[file], ResolveOptions::default());
        assert!(index.diagnostics.is_empty(), "{:?}", index.diagnostics);
    }
    let mut file = lowered;
    file.decls[1].ty = Type::Simple(SimpleType::String);
    let index = resolve_module(&[file], ResolveOptions::default());
    let codes: Vec<_> = index
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.code)
        .collect();
    assert_eq!(codes, [Code::E0205]);
}

// spec QC-11.10: each local a statement declares is a node with its definition and how it is
// initialised.
#[test]
fn a_vanilla_local_statement_is_its_declarators() {
    let index = index_of("void() t = { local float a = 2, b; };\n");
    let tree = typed_body(&index, "t").tree();
    let local = node(tree, tree.statements()[0]);
    assert_eq!(local.kind, Kind::Stmt(Stmt::Local));
    assert_eq!(
        kinds(tree, local),
        [Kind::Local(Init::Value), Kind::Local(Init::Absent)]
    );
    let declared: Vec<_> = local
        .children
        .iter()
        .map(|&id| node(tree, id).typed.clone())
        .map(|typed| (typed.def.is_some(), typed.ty))
        .collect();
    assert_eq!(declared, [(true, Some(FLOAT)), (true, Some(FLOAT))]);
}

// spec QC-11.12, QC-18.8: a vector field's component is of `qcc`'s `type_floatfield`, which no
// `.float` parameter is, so passing it is "type mismatch on parm N"
#[test]
fn a_field_component_is_no_float_field_argument() {
    assert_eq!(
        vanilla_diags(".vector fv;\nvoid(.float x) g = #1;\nvoid() f = { g(fv_x); };\n"),
        [d(Code::E0306, "type mismatch on parm 0")]
    );
    assert_eq!(
        vanilla_diags(".float ff;\nvoid(.float x) g = #1;\nvoid() f = { g(ff); };\n"),
        []
    );
}
