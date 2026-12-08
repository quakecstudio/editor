// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-10 Accessors: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-10.

use std::path::PathBuf;

use qc_diag::Code;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::resolve::ModuleIndex;
use crate::symbol::{DefId, DefKind, FileId};
use crate::tests;
use crate::tests::fixtures::statements::lined;
use crate::tests::fixtures::type_declarations::{check, declared_errors};
use crate::tests::{errors, fte_index_of as index, fte_index_of, messages, nth_offset};

/// The definition named `name`, found through [`ModuleIndex::definitions`].
fn def(index: &ModuleIndex, name: &str) -> DefId {
    index
        .definitions()
        .find(|(_, d)| d.name == name)
        .map(|(id, _)| id)
        .unwrap()
}

const SOURCE: &str = "float a[3];\nconst float c = 2;\nvar float v = 1;\nfloat e = c + 1;\n\
                      void() f;\nvoid() f = { local float x; x = c; };\nfloat bad = nothing;\n";

// No spec statement: the accessors read the index's own tables, so a dependent sees what the
// resolver recorded.
#[test]
fn the_index_is_read_through_its_accessors() {
    let i = index(SOURCE);
    assert!(!i.defs().is_empty());
    assert_eq!(i.defs(), &i.defs[..]);
    let pairs: Vec<_> = i
        .definitions()
        .map(|(id, d)| (id.index(), d.clone()))
        .collect();
    let expected: Vec<_> = i.defs.iter().cloned().enumerate().collect();
    assert_eq!(pairs, expected);
    assert!(!i.refs().is_empty());
    assert_eq!(i.refs(), &i.refs[..]);
    assert!(!i.redeclarations().is_empty());
    assert_eq!(i.redeclarations(), &i.redeclarations[..]);
    assert!(!i.diagnostics().is_empty());
    assert_eq!(i.diagnostics(), &i.diagnostics[..]);

    let f = def(&i, "f");
    assert!(i.body(f).is_some());
    assert_eq!(i.body(f), i.bodies.get(&f));
    assert_eq!(i.body(def(&i, "c")), None);
    let e = def(&i, "e");
    assert!(i.initial_value(e).is_some());
    assert_eq!(i.initial_value(e), i.initial_values.get(&e));
    assert_eq!(i.array_len(def(&i, "a")), Some(3));
    assert!(i.is_constant(def(&i, "c")));
    assert!(!i.is_constant(def(&i, "v")));
}

// spec FTEF-10.2: an accessor's members are no globals, and their bodies see `this`, `value`
// and the index.
#[test]
fn accessor_members_resolve() {
    let index = fte_index_of(
        "float(float b, float i) bufstr_get = #0;\n\
         accessor strbuf : float { inline get float at[float idx] = { return bufstr_get(this, idx); }; \
         set float at[float idx] = { bufstr_get(this, value); }; };\n\
         strbuf b;\nvoid() f = { local float n = b.at[1]; };\n",
    );
    assert_eq!(errors(&index), Vec::<Code>::new(), "{:?}", messages(&index));
}

// spec FTEF-10.3: a `get` or `set` member of a class is an accessor member: its name may be
// selected on an instance, and its body is a function `Class::get_name` with `this` and
// `value`.
#[test]
fn a_class_accessor_member_is_a_function_and_a_member_name() {
    let source = "class H { float v; get float twice = { return nope; }; };\nH h;\n\
                  void() f = { local float n = h.twice; };\n";
    let index = fte_index_of(source);
    assert_eq!(messages(&index), ["Unknown value \"nope\"."]);
    assert!(index.defs.iter().any(|d| d.name == "H::get_twice"));
    let params: Vec<_> = index
        .defs
        .iter()
        .filter(|d| d.kind == DefKind::Param)
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(params, ["this", "value"]);
}

// spec FTEF-10.2: an accessor member bound to a function, `get float size = GetSize;`, refers to
// that function, and a `set` member with a body defines the write function.
#[test]
fn an_accessor_member_may_name_its_function() {
    let source = "accessor box : float { get float size = GetSize; set float size = { }; };\n\
                  float(box this) GetSize = #1;\n";
    let index = fte_index_of(source);
    assert_eq!(messages(&index), Vec::<String>::new());
    let get_size = index
        .defs
        .iter()
        .position(|d| d.name == "GetSize")
        .map(DefId::new)
        .unwrap();
    assert_eq!(index.refs.iter().filter(|r| r.def == get_size).count(), 1);
    let initialized = |name: &str| {
        index
            .defs
            .iter()
            .find(|d| d.name == name)
            .unwrap()
            .initialized
    };
    assert!(initialized("GetSize"));
    assert!(initialized("box::set_size"));
    assert!(index.defs.iter().all(|d| d.name != "box::get_size"));
}

// spec FTEF-10.7: an accessor member is read by its `get` and stored by its `set`, its index
// made the indexer's type and the stored value the `set` member's
// spec QCD-4.54: E0348 for a read with no `get`
// spec QCD-4.55: E0349 for a store with no `set`
// spec FTEF-10.8: an accessor type and its base cast with a warning, and a member's body is
// checked with `this` of the accessor's type
// spec QCD-7.106: W0264 for a cast between an accessor type and its base
#[test]
fn accessor_reads_and_stores() {
    let defs = "string(float b, float i) bufstr_get = #0; \
                void(float b, float i, string s) bufstr_set = #0;\n\
                accessor strbuf : float { inline get string at[float idx] = \
                { return bufstr_get(this, idx); }; inline set string at[float idx] = \
                { bufstr_set(this, idx, value); }; get float size = { return 1; }; \
                set float only = { }; };\n\
                strbuf h; float a; string s;\n";
    let fte_messages = |source: &str| -> Vec<String> {
        let mut db = Db::new();
        db.set_dialect(Dialect::Fteqcc);
        let file = FileId::new(0);
        db.set_file(file, PathBuf::from("t.qc"), source.as_bytes().to_vec());
        db.analyze_module(&ModuleInput {
            compiled: vec![file],
            ..ModuleInput::default()
        })
        .diagnostics()
        .map(|d| d.diagnostic.message.clone())
        .collect()
    };
    let body = |statement: &str| {
        let messages = fte_messages(&format!("{defs}void() g = {{ {statement} }};\n"));
        // The accessor's own bodies warn of `this` passed as its base.
        messages
            .into_iter()
            .filter(|m| m != "Implicit cast from strbuf to float")
            .collect::<Vec<_>>()
    };
    for quiet in ["s = h.at[1];", "h.at[1] = s;", "a = h.size;"] {
        assert_eq!(body(quiet), Vec::<String>::new(), "{quiet}");
    }
    let cases = [
        ("h.at[1] = a;", vec!["Cannot cast from float to string"]),
        ("a = h.at[1];", vec!["Cannot cast from string to float"]),
        ("h.size = 2;", vec!["Accessor has no set function"]),
        ("a = h.only;", vec!["Accessor only has no get function"]),
        (
            "a = h.nope;",
            vec![
                "nope is not a member of strbuf",
                "Cannot cast from void to float",
            ],
        ),
        (
            "s = h.at[\"x\"];",
            vec!["Implicit type mismatch. Needed float, got string."],
        ),
        (
            "h.at[1] += \"x\";",
            vec!["Type mismatch on assignment. string += string is not supported"],
        ),
    ];
    for (statement, expected) in cases {
        assert_eq!(body(statement), expected, "{statement}");
    }
    assert_eq!(
        fte_messages(&format!("{defs}void() g = {{}};\n"))
            .iter()
            .filter(|m| *m == "Implicit cast from strbuf to float")
            .count(),
        2
    );
    let casts = "accessor H : float; H h; float b;\nvoid() g = { b = h; h = b; };\n";
    assert_eq!(
        fte_messages(casts),
        [
            "Implicit cast from H to float",
            "Implicit cast from float to H"
        ]
    );
    assert_eq!(
        fte_messages("accessor H : string; H h; float b;\nvoid() g = { b = h; };\n"),
        ["Cannot cast from string to float"]
    );
}

// spec FTEF-10.8: a literal of an accessor's base type casts to it with a warning, an operator
// casts an accessor operand to its opcode's type, negation refuses one, and a member that takes
// an index needs its `[`
// spec QCD-7.106: W0264 "Implicit cast from A to B"
#[test]
fn accessor_values_in_expressions() {
    let body = |statement: &str| -> Vec<(Code, String)> {
        let source = format!(
            "#pragma target fte\naccessor A : float {{ get float y = {{ return 1; }}; \
             get float z[__int32 i] = {{ return 1; }}; set float z[__int32 i] = {{}}; }};\n\
             A a; float f;\nvoid() g = {{ {statement} }};\n"
        );
        let mut db = Db::new();
        db.set_dialect(Dialect::Fteqcc);
        let file = FileId::new(0);
        db.set_file(file, PathBuf::from("t.qc"), source.into_bytes());
        db.analyze_module(&ModuleInput {
            compiled: vec![file],
            ..ModuleInput::default()
        })
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
    };
    let cast = |from: &str, to: &str| (Code::W0264, format!("Implicit cast from {from} to {to}"));
    assert_eq!(body("a = 1;"), [cast("float", "A")]);
    assert_eq!(body("local A l = 0;"), [cast("float", "A")]);
    assert_eq!(body("a = 1i;"), []);
    assert_eq!(body("f = a * f;"), [cast("A", "float")]);
    assert_eq!(body("f = f + a;"), [cast("A", "float")]);
    assert_eq!(
        body("f = -a;"),
        [(Code::E0302, "type mismatch for -".to_owned())]
    );
    for (statement, found) in [("a.z = f;", "="), ("f = a.z + 1;", "+"), ("f = a.z;", ";")] {
        assert_eq!(
            body(statement),
            [(Code::E0204, format!("expected [, found {found}"))],
            "{statement}"
        );
    }
    assert_eq!(body("a.z[1] = f; f = a.z[1];"), []);
}

// spec FTEF-10.10: a class's accessor member may not be virtual or static
// spec QCD-4.78: E0377 "virtual accessors are not supported at this time"
// spec QCD-4.79: E0378 "static accessors are not supported"
#[test]
fn class_accessors_are_neither_virtual_nor_static() {
    let messages = |words: &str| -> Vec<(Code, String)> {
        fte_index_of(&format!(
            "class C : entity {{ {words} float x = {{ return 1; }}; }};\n"
        ))
        .diagnostics
        .iter()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
    };
    let virtual_ = (
        Code::E0377,
        "virtual accessors are not supported at this time".to_owned(),
    );
    let static_ = (Code::E0378, "static accessors are not supported".to_owned());
    assert!(messages("get").is_empty());
    assert_eq!(messages("virtual get"), std::slice::from_ref(&virtual_));
    assert_eq!(messages("get virtual"), std::slice::from_ref(&virtual_));
    assert_eq!(messages("static get"), std::slice::from_ref(&static_));
    assert_eq!(messages("const get"), std::slice::from_ref(&static_));
    assert_eq!(messages("virtual static get"), [virtual_, static_]);
}

// spec FTEF-10.11: an accessor member whose value is a name declares that function with the
// member's function type
#[test]
fn accessor_members_declare_the_functions_they_name() {
    let messages = |source: &str| -> Vec<String> {
        fte_index_of(source)
            .diagnostics
            .iter()
            .map(|d| d.diagnostic.message.clone())
            .collect()
    };
    assert_eq!(
        messages("float() g = { return 1; };\naccessor A : float { get float x = g; };\n"),
        ["Type mismatch on redeclaration of g. float(A this), should be float()"]
    );
    assert_eq!(
        messages("accessor A : float { get float x = nope; };\n"),
        ["function nope has no body"]
    );
    assert!(
        messages(
            "accessor A : float { get float x[float i] = g; };\n\
             float(A this, float i) g = { return 1; };\n"
        )
        .is_empty()
    );
    assert!(
        messages("class C : entity { set float x = s; };\nvoid(C this, float value) s = {};\n")
            .is_empty()
    );
    assert_eq!(
        messages("class C : entity { get float x = g; };\nfloat() g = { return 1; };\n")
            .first()
            .map(String::as_str),
        Some("Type mismatch on redeclaration of g. float(), should be float(class C this)")
    );
}

// spec FTEF-10.7: an accessor's unnamed indexer, `get T[I]`, is what `base[index]` reads and
// stores, the index cast to its type and the value to the member's
#[test]
fn an_accessor_indexer_reads_and_stores() {
    let defs = "string(float b, float i) bufstr_get = #0; \
                void(float b, float i, string s) bufstr_set = #0;\n\
                accessor strbuf : float { inline get string[float idx] = \
                { return bufstr_get(this, idx); }; inline set string[float idx] = \
                { bufstr_set(this, idx, value); }; };\nstrbuf h; float x; string s;\n";
    let found = |statement: &str| -> Vec<String> {
        let mut db = Db::new();
        db.set_dialect(Dialect::Fteqcc);
        let file = FileId::new(0);
        let source = format!("#pragma target fte\n{defs}void() f = {{ {statement} }};\n");
        db.set_file(file, PathBuf::from("t.qc"), source.into_bytes());
        db.analyze_module(&ModuleInput {
            compiled: vec![file],
            ..ModuleInput::default()
        })
        .diagnostics()
        .map(|d| d.diagnostic.message.clone())
        .filter(|m| m != "Implicit cast from strbuf to float")
        .collect()
    };
    assert!(found("s = h[1];").is_empty());
    assert!(found("h[2] = \"a\";").is_empty());
    assert_eq!(found("x = h[1];"), ["Cannot cast from string to float"]);
    assert_eq!(found("h[1] = 5;"), ["Cannot cast from float to string"]);
    assert_eq!(
        found("s = h[\"a\"];"),
        ["Implicit type mismatch. Needed float, got string."]
    );
}

// spec FTEF-10.12: a second accessor member of one name defines its function again with no
// error, in an accessor or a class
#[test]
fn accessor_members_may_be_defined_again() {
    let messages = |source: &str| -> Vec<String> {
        fte_index_of(source)
            .diagnostics
            .iter()
            .map(|d| d.diagnostic.message.clone())
            .collect()
    };
    assert!(
        messages(
            "accessor A : float { get float x = { return 1; }; get float x = { return 2; }; };\n"
        )
        .is_empty()
    );
    assert!(messages("accessor A : float { set float x = { }; set float x = { }; };\n").is_empty());
    assert!(
        messages(
            "class C : entity { get float x = { return 1; }; get float x = { return 2; }; };\n"
        )
        .is_empty()
    );
    assert_eq!(
        messages("float() g = { return 1; };\nfloat() g = { return 2; };\n"),
        [
            "redeclaration of function body",
            "incompatible redeclaration"
        ]
    );
}

// spec FTEF-10.2: an accessor body's `this` and `value` have empty spans at the member's
// name, which cover only that position, so a position elsewhere is on no symbol.
#[test]
fn an_empty_span_covers_only_its_position() {
    let source = "accessor strbuf : float { get float at = { return this; }; };\n";
    let index = tests::fte_index_of(source);
    let this = index
        .defs
        .iter()
        .position(|d| d.name == "this")
        .expect("the this parameter");
    let at = index.defs[this].location.span;
    assert_eq!(
        (at.start, at.end),
        (nth_offset(source, " at ", 0) + 1, at.start)
    );
    for offset in [0, nth_offset(source, "return", 0), source.len() - 1] {
        assert!(
            index.definition_at(FileId::new(0), offset).is_none(),
            "at {offset}"
        );
    }
}

// spec FTEF-10.13: an accessor's member takes one name `QCC_TypeForName` finds as its type,
// "Invalid type: NAME" for another; after its `=` a name is a function's alone and any other
// token starts a body, which expects its `{`
#[test]
fn an_accessor_member_reads_as_fteqcc_reads_it() {
    let first = |member: &str| -> Option<String> {
        let source = format!("accessor A1 : float\n{{\n{member}\n}};\n");
        lined(&source)
            .into_iter()
            .next()
            .map(|(_, message)| message)
    };
    let cases = [
        (
            "inline get get float twice = { return this * 2; };",
            "Invalid type: get",
        ),
        (
            "inline get twice = { return this * 2; };",
            "Invalid type: twice",
        ),
        (
            "set set float twice = { this = value / 2; };",
            "Invalid type: set",
        ),
        (
            "set float twice = ; { this = value / 2; };",
            "expected {, found ;",
        ),
        (
            "set float twice = = { this = value / 2; };",
            "expected {, found =",
        ),
        (
            "set float = twice = { this = value / 2; };",
            "expected }, found =",
        ),
    ];
    for (member, message) in cases {
        assert_eq!(first(member).as_deref(), Some(message), "{member}");
    }
}

// spec FTEF-10.6, QCD-3.54: an accessor's base is a type and no struct, the same each time, and
// one is needed; another type's name is no accessor's; under `-Fcaseinsens` the accessor is
// found in any case
#[test]
fn an_accessors_base_is_checked() {
    check(
        Code::E0258,
        &[
            "accessor A;",
            "accessor A : float; accessor A;",
            "accessor A : float; accessor A : vector;",
            "accessor A : struct S { float a; };",
            "struct S { float a; }; accessor A : S;",
        ],
        &[
            "accessor A : float; accessor A : float;",
            "accessor A : float *;",
            "float A; accessor A : float;",
        ],
    );
    assert_eq!(declared_errors("accessor A : nosuch;", &[]), [Code::E0203]);
    assert_ne!(
        declared_errors("typedef float A; accessor A : float;", &[]),
        []
    );
    let other_case = "accessor A : float; a x;";
    assert_eq!(declared_errors(other_case, &["-Fcaseinsens"]), []);
    assert_eq!(declared_errors(other_case, &[]), [Code::E0203]);
}

// spec FTEF-10.6: an accessor is declared wherever its type is written, so one with no base
// in a body, a parameter, a member, a cast or a `sizeof` is refused, and a base that is the
// accessor itself is no type
#[test]
fn an_accessor_written_as_a_type_is_declared_there() {
    for source in [
        "void() g = { local accessor A x; };",
        "void(accessor A a) h = #6;",
        "struct O { accessor A x; };",
        "void() g = { local float x = sizeof(accessor A); };",
        "typedef accessor A t;",
        "accessor A : float; void() g = { local accessor A x; };",
    ] {
        assert_eq!(declared_errors(source, &[]), [Code::E0258], "{source}");
    }
    assert_eq!(declared_errors("accessor A : A;", &[]), [Code::E0203]);
    assert_eq!(
        declared_errors(
            "accessor A : float; void(accessor A : float a) h = #6;",
            &[]
        ),
        []
    );
}

// spec FTEF-10.6: an accessor with its base as a class member's type is refused
#[test]
fn an_accessor_with_its_base_in_a_class_is_refused() {
    assert_eq!(
        declared_errors("class O { accessor A : float x; };", &[]),
        [Code::E0258]
    );
    assert_eq!(
        declared_errors("accessor A : float; class O { A x; };", &[]),
        []
    );
}
