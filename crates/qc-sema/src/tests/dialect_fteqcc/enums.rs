// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-8 enum, enumflags and typed or scoped enums: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-8.

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::FileId;
use crate::tests::fixtures::dialect_full::defs_named;
use crate::tests::fixtures::shapes::named;
use crate::tests::fixtures::statements::lined;
use crate::tests::fixtures::type_declarations::declared_errors;
use crate::tests::{FLOAT, diags, errors, fte_index_of, fte_index_of as index, messages};
use crate::ty::{SimpleType, Type};

// spec FTEF-8.6: a named enum's type casts as its base and prints by its name
#[test]
fn named_enum_types_cast_as_their_base() {
    let messages = |source: &str| -> Vec<String> {
        diags(&format!("#pragma target fte\n{source}\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    assert_eq!(
        messages("enum EN { A }; EN e; string s = e;"),
        ["Cannot cast from EN to string"]
    );
    assert_eq!(
        messages("enum EN : int { A }; EN e; void() f = { local string s = e; };"),
        ["Implicit cast from EN to string"]
    );
    assert_eq!(
        messages("enum EN { A }; EN e; void() f = { local entity s = e; };"),
        ["Cannot cast from EN to entity"]
    );
    let standard: Vec<String> = diags("enum EN { A }; EN e; void() f = { local int i = e; };\n")
        .into_iter()
        .map(|(_, message)| message)
        .collect();
    assert_eq!(standard, ["ftoi emulation: denormals are unsafe"]);
    assert_eq!(
        messages("enum EN : int { A }; enum EN { B }; EN e; void() f = { local string s = e; };"),
        [
            "legacy enum base type. Use \"enum [class] [name_e]:type\" instead",
            "Implicit cast from EN to string"
        ]
    );
    assert!(messages("enum EN { A }; string s = A; EN e = 1i;").is_empty());
}

// spec FTEF-8.2: an enum written as a typedef's type declares its names, which are
// constants a later declaration uses.
#[test]
fn a_typedef_enum_declares_its_names() {
    let index = fte_index_of("typedef enum { RED, GREEN } color_t;\ncolor_t c = GREEN;\n");
    assert_eq!(errors(&index), Vec::<Code>::new(), "{:?}", messages(&index));
    let green = defs_named(&index, "GREEN");
    assert_eq!(green.len(), 1);
    assert_eq!(index.refs.iter().filter(|r| r.def == green[0]).count(), 1);
    assert_eq!(defs_named(&index, "color_t").len(), 1);
}

// spec FTEF-8.2: an enum written in the struct type a declaration names declares its names once.
#[test]
fn an_enum_in_a_declarations_struct_declares_its_names_once() {
    let index = fte_index_of("struct { enum { A, B } e; } s;\nfloat x = B;\n");
    assert_eq!(errors(&index), Vec::<Code>::new(), "{:?}", messages(&index));
    assert_eq!(defs_named(&index, "B").len(), 1);
    let index = fte_index_of("class C { enum { CA, CB } m; };\nfloat y = CB;\n");
    assert_eq!(errors(&index), Vec::<Code>::new(), "{:?}", messages(&index));
    assert_eq!(defs_named(&index, "CB").len(), 1);
}

// spec FTEF-8.2: an enum written as a parameter's type declares its names.
// spec FTEF-15.3: an unnamed parameter declares nothing, and `(void)` has no parameters.
#[test]
fn parameter_forms_resolve() {
    let index = fte_index_of(
        "float(float, optional enumflags:float{WP_A, WP_B} flags) which;\nfloat(void) none;\n\
         void() f = { which(WP_A, WP_B); none(); };\n",
    );
    let codes = errors(&index);
    assert_eq!(codes, [Code::E0211, Code::E0211], "{:?}", messages(&index));
    let none = defs_named(&index, "none")[0];
    let Type::Function(func) = &index.defs[none.index()].ty else {
        panic!("not a function");
    };
    assert!(func.params.is_empty());
}

// spec FTEF-8.6: a named enum's type stands for its base type; FTEF-7.2: a typedef's for its
// type; a struct's name stands for nothing else
#[test]
fn named_types_are_aliased_to_their_types() {
    let i = index(
        "enum E { A };\nenum F : string { B = \"b\" };\ntypedef float T;\n\
         typedef struct { float f; } S;\nE e;\nF g;\nT t;\nS s;\nfloat plain;\n",
    );
    assert_eq!(i.alias(&named("E")), Some(&FLOAT));
    assert_eq!(
        i.alias(&named("F")),
        Some(&Type::Simple(SimpleType::String))
    );
    assert_eq!(i.alias(&named("T")), Some(&FLOAT));
    assert!(!i.alias(&named("S")).is_some() || i.struct_shape(&named("S")).is_some());
    assert!(!i.alias(&FLOAT).is_some());
}

// spec FTEF-8.7: a keyword that starts a type after `enum` is the enum's legacy base type, read
// whole, then the `{` is expected
#[test]
fn a_keyword_type_after_enum_is_its_base() {
    let legacy = "legacy enum base type. Use \"enum [class] [name_e]:type\" instead";
    let expected = |list: &[&str]| -> Vec<(u32, String)> {
        list.iter().map(|m| (1, (*m).to_owned())).collect()
    };
    assert_eq!(
        lined("enum enum { A };\n"),
        expected(&["expected {, found ;"])
    );
    assert_eq!(
        lined("enumflags enumflags { A, B };\n"),
        expected(&["expected {, found ;"])
    );
    assert_eq!(lined("enum enum { B } { A };\n"), expected(&[legacy]));
    assert_eq!(
        lined("enum struct S { float a; } { A };\n"),
        expected(&[legacy, "values for enums of this type must be initialised"])
    );
    assert_eq!(
        lined("enum accessor A : float { A };\n"),
        expected(&["expected }, found A"])
    );
}

// spec FTEF-8.5: the parameter lists after a struct's or an enum's body make the declarators'
// type a function
#[test]
fn a_parameter_list_after_a_body_makes_a_function() {
    let warnings = |source: &str| -> Vec<Code> {
        let mut db = Db::new();
        db.set_dialect(Dialect::Fteqcc);
        db.set_file(
            FileId::new(0),
            PathBuf::from("t.qc"),
            source.as_bytes().to_vec(),
        );
        db.analyze_module(&ModuleInput {
            compiled: vec![FileId::new(0)],
            command_line: CommandLine::new::<&str>(&[]),
            ..ModuleInput::default()
        })
        .diagnostics()
        .map(|d| d.diagnostic.code)
        .collect()
    };
    assert_eq!(
        warnings("enum { A }(float) h = #1; void() g = { h(1, 2); };\n"),
        [Code::W0252]
    );
    assert_eq!(
        warnings("struct S { float a; } (float) h = #1; void() g = { h(1); };\n"),
        []
    );
}

// spec FTEF-8.5: an enum's declarators are of its type, an anonymous enum's of its base, and an
// `enum class` value is no float
#[test]
fn an_enums_declarators_are_of_its_type() {
    for source in [
        "enum E { A } x; float y; void() g = { y = x; };",
        "enum { A } x; float y; void() g = { y = x; };",
        "enum E { A } x; E y; void() g = { y = x; };",
    ] {
        assert_eq!(declared_errors(source, &[]), [], "{source}");
    }
    assert_eq!(
        declared_errors("enum E { A } x; float y = x;", &[]),
        [Code::E0214]
    );
    assert_eq!(
        declared_errors("enum class E : float { A } x; float y = x;", &[]),
        [Code::E0213]
    );
}

// spec FTEF-8.5: a typedef of an enum names the enum's type, an anonymous enum's base, which
// another type's name refuses
#[test]
fn a_typedef_of_an_enum_names_its_type() {
    assert_eq!(declared_errors("typedef enum E { A } E, F; F x;", &[]), []);
    assert_eq!(
        declared_errors("class E { float e; }; typedef enum { A } E;", &[]),
        [Code::E0219]
    );
}
