// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-17 Name resolution: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-17.

use std::path::PathBuf;
use std::rc::Rc;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::lower::{Binum, LiteralValue, lower_file};
use crate::symbol::{DefId, DefKind, FileId};
use crate::tests;
use crate::tests::fixtures::classes::class_messages;
use crate::tests::fixtures::definitions::diagnostics;
use crate::tests::fixtures::dialect_builtins::fte_errors;
use crate::tests::fixtures::dialect_full::{CLASSES, defs_named, targets};
use crate::tests::fixtures::dialect_statements::coded_messages;
use crate::tests::fixtures::members::{member, target_of};
use crate::tests::fixtures::operators::one_pair;
use crate::tests::fixtures::passes::passes_errors;
use crate::tests::fixtures::reviewer::{bound, fte_binding, fte_module_errors};
use crate::tests::fixtures::type_declarations::declared_errors;
use crate::tests::{diags, errors, fte_index_of, index_of, messages, nth_offset, one};
use crate::ty::{SimpleType, Type};

// spec FTEF-17.17: autocvar() is the global of its default's type and value
// spec QCD-4.68: E0367 "autocvar default value is not constant"
// spec QCD-4.69: E0368 "autocvar NAME was already initialised with another value"
#[test]
fn autocvar_calls_give_their_cvar_a_value() {
    let messages = |body: &str| -> Vec<String> {
        diags(&format!(
            "#pragma target fte\nfloat x;\nvoid() f = {{ {body} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    assert_eq!(
        messages("local string s = autocvar(sv_x, 1);"),
        ["Cannot cast from float to string"]
    );
    assert_eq!(
        messages("local float a = autocvar(sv_x, x);"),
        ["autocvar default value is not constant"]
    );
    assert_eq!(
        messages("local float a = autocvar(sv_x, 1); local float b = autocvar(sv_x, 2);"),
        ["autocvar sv_x was already initialised with another value"]
    );
    assert!(
        messages("local float a = autocvar(sv_x, 1); local float b = autocvar(sv_x, 1);")
            .is_empty()
    );
    assert_eq!(
        messages(
            "local string a = autocvar(sv_s, \"a\"); local string b = autocvar(sv_s, \"b\", \"d\");"
        ),
        ["autocvar sv_s was already initialised with another value"]
    );
    // The call defines the global, which the rest of the module refers to and redeclares.
    let module = |source: &str| -> Vec<String> {
        diags(&format!("#pragma target fte\n{source}\n"))
            .into_iter()
            .map(|(_, message)| message)
            .collect()
    };
    let call = "void() f = { local float a = autocvar(sv_x, 1); };";
    assert_eq!(
        module(&format!(
            "{call} void() g = {{ local string b = autocvar_sv_x; }};"
        )),
        ["Cannot cast from float to string"]
    );
    assert_eq!(
        module(&format!("{call} string autocvar_sv_x;")),
        ["Type mismatch on redeclaration of autocvar_sv_x. string, should be float"]
    );
    assert_eq!(
        module(&format!("string autocvar_sv_x; {call}")),
        ["Type mismatch on redeclaration of autocvar_sv_x. float, should be string"]
    );
    assert!(module(&format!("{call} float autocvar_sv_x;")).is_empty());
    let changed = |value: &str| module(&format!("{call} float autocvar_sv_x = {value};"));
    assert_eq!(changed("1").len(), 2);
    assert_eq!(
        changed("2").last().map(String::as_str),
        Some("incompatible redeclaration")
    );
}

// spec FTEF-17.19: a path new to its list warns of a backslash, once per list
// spec QCD-7.110: W0317 "backslashes in path names are non-portable - PATH"
#[test]
fn backslashes_in_paths_warn_once_per_list() {
    let messages = |body: &str| -> Vec<String> {
        diags(&format!(
            "entity world;\nvoid(string s) precache_sound = #19;\n\
             void(string s) precache_model = #20;\nvoid(entity e, string m) setmodel = #3;\n\
             void(entity e, float c, string s, float v, float a) sound = #8;\n\
             void(entity e, string s) localsound = #9;\n\
             void(string s) precache_texture = #10;\nvoid(string s) precache_file = #11;\n\
             void(string s) other = #12;\n\
             string P = \"m\\\\p.mdl\";\nvoid() f = {{ {body} }};\n"
        ))
        .into_iter()
        .map(|(_, message)| message)
        .collect()
    };
    let warn = |path: &str| format!("backslashes in path names are non-portable - {path}");
    assert_eq!(
        messages(r#"precache_sound("a\\b.wav"); precache_sound("a\\b.wav");"#),
        [warn(r"a\b.wav")]
    );
    assert_eq!(
        messages(r#"precache_sound("a\\b.wav"); precache_model("a\\b.wav");"#),
        [warn(r"a\b.wav"), warn(r"a\b.wav")]
    );
    assert_eq!(
        messages("setmodel(world, P); precache_model(P);"),
        [warn(r"m\p.mdl")]
    );
    assert_eq!(
        messages(r#"sound(world, 0, "c\\d.wav", 1, 1); localsound(world, "c\\d.wav");"#),
        [warn(r"c\d.wav")]
    );
    assert_eq!(messages(r#"used_model("e\\f.mdl");"#)[0], warn(r"e\f.mdl"));
    // Each list is its own: a texture, a file, a sound and a model of one path each warn.
    assert_eq!(
        messages(
            r#"precache_texture("g\\h"); precache_model("g\\h"); precache_file("g\\h");
               precache_sound("g\\h"); precache_texture("g\\h");"#
        ),
        [warn(r"g\h"), warn(r"g\h"), warn(r"g\h"), warn(r"g\h")]
    );
    // FTEQCC also warns "Model "m\p.mdl" was used but not directly precached" here, from its
    // output stage, which this profile does not model (FTEF-19.63).
    assert_eq!(messages("setmodel(world, P);"), [warn(r"m\p.mdl")]);
    assert!(messages(r#"other("a\\b");"#).is_empty());
    assert!(messages(r#"precache_sound("a/b.wav"); setmodel(world, "");"#).is_empty());
    assert!(
        messages(r#"setmodel("x\\y.mdl", world);"#)
            .iter()
            .all(|m| !m.starts_with("backslashes"))
    );
}

// spec FTEF-17.20: `spawn(CLASS, field: value)` is a value of the class, its fields the class's
// members or field definitions
// spec QCD-4.74: E0373 "Spawn operator with undefined class: NAME"
// spec QCD-4.75: E0374 "Named field is not a field."
// spec QCD-7.111: W0318 "That = should be a :"
#[test]
fn spawn_takes_a_class_and_its_fields() {
    let messages = |body: &str| -> Vec<(Code, String)> {
        diags(&format!(
            "entity() spawn = #14;\nclass B : entity {{ float b; }};\nclass C : B {{ float x; }};\n\
             class D : entity {{ float w; }};\nstruct S {{ float a; }};\n.float y; entity e; \
             float n;\nvoid() f = {{ {body} }};\n"
        ))
        .into_iter()
        .filter(|(_, message)| !message.contains("spawnfunc"))
        .collect()
    };
    let d = |code: Code, message: &str| (code, message.to_owned());
    let not_field = d(Code::E0374, "Named field is not a field.");
    for fine in [
        "local C c = spawn(C);",
        "local C c = spawn(e, C, x: 1, y: \"s\", b: 3);",
        "e = spawn();",
    ] {
        assert!(messages(fine).is_empty(), "{fine}: {:?}", messages(fine));
    }
    assert_eq!(
        messages("local float v = spawn(C);"),
        [d(Code::E0213, "Cannot cast from class C to float")]
    );
    assert_eq!(
        messages("e = spawn(C, y = 2);"),
        [d(Code::W0318, "That = should be a :")]
    );
    assert_eq!(
        messages("e = spawn(C, n: 2);"),
        std::slice::from_ref(&not_field)
    );
    assert_eq!(
        messages("e = spawn(C, 5);"),
        std::slice::from_ref(&not_field)
    );
    assert_eq!(
        messages("e = spawn(C, w: 1);"),
        [
            d(Code::E0319, "Unknown field \"w\" in class \"C\""),
            not_field
        ]
    );
    assert_eq!(
        messages("e = spawn(n);"),
        [d(Code::E0204, "expected ,, found )")]
    );
    assert_eq!(
        messages("e = spawn(e, n);"),
        [d(Code::E0373, "Spawn operator with undefined class: n")]
    );
    assert_eq!(
        messages("e = spawn(e, x: 1);"),
        [d(Code::E0373, "Spawn operator with undefined class: x")]
    );
    assert_eq!(
        messages("local S s = spawn(S);"),
        [d(Code::E0201, "\")\" - not a name")]
    );
}

// spec FTEF-17.15: a member defined with a type `typecmp` tells from the declared one is a type
// mismatch, a bare constructor being of type `void()`
#[test]
fn a_member_defined_with_another_type_is_refused() {
    let mismatch = |message: &str| one(Code::E0205, message);
    let found = |source: &str| -> Vec<(Code, String)> {
        class_messages(source)
            .into_iter()
            .filter(|(code, _)| *code != Code::E0211)
            .collect()
    };
    assert_eq!(
        found("class C { nonvirtual void(float x) m; }; void() C::m = {};"),
        mismatch("Type mismatch on redeclaration of C::m. void(), should be void(float x)")
    );
    assert_eq!(
        found("class C { virtual void(float x) m; }; float(float x) C::m = { return 1; };"),
        mismatch("Type mismatch on redeclaration of C::m. float(float x), should be void(float x)")
    );
    assert_eq!(
        found("class C { C(); }; C() C::C = {};"),
        mismatch("Type mismatch on redeclaration of C::C. C(), should be void()")
    );
    assert_eq!(
        found("class C { nonvirtual void(C x) m; }; void(entity x) C::m = {};"),
        mismatch(
            "Type mismatch on redeclaration of C::m. void(entity x), should be void(class C x)"
        )
    );
    for source in [
        "class C { nonvirtual void(float x) m; }; void(float y) C::m = {};",
        "class C { C(); }; void() C::C = {};",
        "typedef void(float) fn; class C { nonvirtual fn m; }; void(float x) C::m = {};",
    ] {
        assert_eq!(class_messages(source), [], "{source}");
    }
}

// spec FTEF-17.16: an inline member body sees only the members declared before it, and `this` is
// the entity as the class
#[test]
fn an_inline_body_sees_earlier_members() {
    assert_eq!(
        class_messages("class C { void() m = { n(); }; void() n = {}; };")
            .into_iter()
            .filter(|(code, _)| *code != Code::W0265)
            .collect::<Vec<_>>(),
        one(Code::E0301, "Unknown value \"n\".")
    );
    for (source, member) in [
        (
            "class C { nonvirtual void() m = { this.n(); }; nonvirtual void() n = {}; };",
            "n",
        ),
        (
            "class C { nonvirtual void() m = { this.a = 1; }; float a; };",
            "a",
        ),
    ] {
        assert_eq!(
            class_messages(source),
            one(
                Code::E0319,
                &format!("Unknown field \"{member}\" in class \"C\"")
            ),
            "{source}"
        );
    }
    for source in [
        "class C { float a; nonvirtual void() m = { this.a = 1; a = 2; }; };",
        "class C { nonvirtual void() m; float a; }; void() C::m = { a = 1; this.a = 2; };",
        "class C { nonvirtual void() m = { local entity e = this; local C c = this; }; };",
    ] {
        assert_eq!(class_messages(source), [], "{source}");
    }
    assert_eq!(
        class_messages("class C { nonvirtual void() m = { local float f = this; }; };"),
        one(Code::E0213, "Cannot cast from class C to float")
    );
}

// spec FTEF-17.3: a class's members are its own, in declaration order, then its parents';
// a type that names no class has none
#[test]
fn a_class_lists_its_members_and_its_parents() {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    let source = "entity self;\nclass Base { float a; float b; };\n\
        class Mid : Base { float c; };\nclass Top : Mid { float d; };\nclass Other { float e; };\n";
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        source.as_bytes().to_vec(),
    );
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FileId::new(0)],
        command_line: CommandLine::new::<&str>(&[]),
        ..ModuleInput::default()
    });
    let index = &analysis.index;
    let names = |class: &str| -> Vec<String> {
        index
            .class_members(&crate::Type::Named(class.into()))
            .into_iter()
            .filter_map(|id| index.def(id).map(|def| def.name.clone()))
            .collect()
    };
    assert_eq!(names("Top"), ["d", "c", "a", "b"]);
    assert_eq!(names("Base"), ["a", "b"]);
    assert_eq!(names("Other"), ["e"]);
    assert!(names("Nothing").is_empty());
    assert!(
        index
            .class_members(&crate::Type::Simple(crate::SimpleType::Vector))
            .is_empty()
    );
}

// spec FTEF-17.21: a class, struct or accessor type is its own type to a redeclaration, an
// `enum` its base, and an accessor its base only to `typecmp_lax`
#[test]
fn named_types_in_redeclarations() {
    let messages = |source: &str| -> Vec<String> {
        diagnostics(&fte_index_of(source))
            .into_iter()
            .map(|(_, message)| message)
            .filter(|m| !m.ends_with("has no body"))
            .collect()
    };
    let class = "class C : entity { float m; }; class D : entity { float m; };\n";
    assert_eq!(
        messages(&format!("{class}C c; entity c;\n")),
        ["Type mismatch on redeclaration of c. entity, should be class C"]
    );
    assert_eq!(
        messages(&format!("{class}void(entity e) f; void(C e) f = {{}};\n")),
        ["Type mismatch on redeclaration of f. void(class C e), should be void(entity e)"]
    );
    assert_eq!(
        messages(&format!("{class}void(C e) f; void(D e) f = {{}};\n")),
        ["Type mismatch on redeclaration of f. void(class D e), should be void(class C e)"]
    );
    assert!(messages("enum E { A };\nvoid(E e) f; void(float e) f = {};\n").is_empty());
    assert!(messages("struct S { float a; };\nvoid(S s) f; void(S s) f = {};\n").is_empty());
    assert_eq!(
        messages("accessor box : float;\nbox b; float b;\n"),
        ["Optional arguments differ on redeclaration of b. float, should be box"]
    );
    assert_eq!(
        messages("float(float h) g = #1;\naccessor box : float { get float x = g; };\n"),
        ["Type mismatch on redeclaration of g. float(box this), should be float(float h)"]
    );
}

// spec FTEF-17.10: a builtin FTEQCC binds no number for is compared by its text, so the pinned
// FTEQCC's two "Bad builtin immediate" errors for `#16d` given twice (the parser's E0209) are
// the only ones; the vanilla profile reports every second initialiser
#[test]
fn unbound_builtins_and_vanilla_compare_as_before() {
    assert_eq!(fte_errors("void() f = #16d;\nvoid() f = #16d;\n"), []);
    assert_eq!(
        fte_errors("void() f = #16d;\nvoid() f = #17d;\n"),
        [Code::E0363]
    );
    // A `#` before neither a number nor a string binds nothing, and is no builtin 0.
    for (source, literal) in [
        ("void() f = #;\n", None),
        (
            "void() f = #\"\";\n",
            Some(LiteralValue::Builtin {
                number: Binum::BY_NAME,
                name: None,
            }),
        ),
        (
            "void() f = :ex_a;\n",
            Some(LiteralValue::Builtin {
                number: Binum::BY_NAME,
                name: Some("ex_a".to_owned()),
            }),
        ),
    ] {
        let parse = qc_syntax::parse_with(source.as_bytes(), Dialect::Fteqcc);
        let decls = lower_file(&parse, Dialect::Fteqcc, crate::FileId::new(0)).decls;
        let lowered = decls[0].literal().cloned();
        match literal {
            None => assert!(
                matches!(lowered, Some(LiteralValue::Text(_))),
                "{source}: {lowered:?}"
            ),
            Some(literal) => assert_eq!(lowered, Some(literal), "{source}"),
        }
    }
    let vanilla: Vec<Code> = index_of("void() f = #5;\nvoid() f = #5;\n")
        .diagnostics
        .iter()
        .map(|d| d.diagnostic.code)
        .collect();
    assert_eq!(vanilla, [Code::E0206]);
}

// spec FTEF-17.3: a member access resolves through the class of a typed local, a cast and a
// call's return type, and an entity field resolves on a class instance.
#[test]
fn member_access_follows_the_base_type() {
    let index = fte_index_of(CLASSES);
    let time = defs_named(&index, "m_flTime")[0];
    let uses = targets(&index, CLASSES, "m_flTime");
    assert_eq!(uses.iter().filter(|d| **d == time).count(), 3);
    let health = defs_named(&index, "health")[0];
    assert!(targets(&index, CLASSES, "health").contains(&health));
}

// spec FTEF-17.3: a member of a class not known from the base resolves by name, for navigation
// spec FTEF-24.6: an entity's member no definition has, or a class's member on a plain entity,
// is "Unknown field" (the pinned FTEQCC, 2026-10-27: both lines of this program)
// spec QCD-4.25: E0319 "Unknown field \"NAME\" in class \"CLASS\""
#[test]
fn unknown_members_are_reported() {
    let index = fte_index_of(
        "class A { float m_a; };\nentity e;\nvoid() f = { e.m_a = 1; e.nothing = 2; };\n",
    );
    assert_eq!(
        messages(&index),
        [
            "Unknown field \"m_a\" in class \"entity\"",
            "Unknown field \"nothing\" in class \"entity\""
        ]
    );
    let m_a = defs_named(&index, "m_a")[0];
    assert_eq!(index.refs.iter().filter(|r| r.def == m_a).count(), 1);
}

// spec FTEF-17.1: a type's name may be declared again: a class forward, a typedef twice.
// spec FTEF-7.2: a typedef's name is a type a declaration uses.
#[test]
fn type_names_may_be_declared_again() {
    let index = fte_index_of(
        "class A;\nclass A { float x; };\ntypedef float handle_t;\ntypedef float handle_t;\n\
         handle_t h;\nstruct s;\nstruct s { float y; };\n",
    );
    assert_eq!(errors(&index), Vec::<Code>::new());
    let h = defs_named(&index, "h")[0];
    assert_eq!(index.defs[h.index()].ty, Type::Named("handle_t".into()));
}

// spec FTEF-17.4: `this`, `super`, `prior` and the intrinsics are no names to define, and
// `autocvar` and `sizeof` take a name and a type word.
#[test]
fn intrinsics_resolve() {
    let index = fte_index_of(
        "float() f = { local float n = sizeof(int) + autocvar(cl_speed, 3); \
         local vector v = randomv(); \
         _(\"text\"); return 0; };\n\
         class C { float() m; };\nfloat() C::m = { return this ? 0 : 1; };\n",
    );
    assert_eq!(errors(&index), Vec::<Code>::new(), "{:?}", messages(&index));
}

// spec FTEF-17.10: a second initialiser written the same way, a builtin of the same number and
// an enum declared again are no redeclaration; a different one is.
// spec FTEF-8.2: an enum's names are constants.
#[test]
fn equal_initialisers_are_accepted() {
    let index = fte_index_of(
        "const vector v = [0, 0, 0];\nconst vector v = [0, 0, 0];\n\
         void() b = #12;\nvoid() b = #12;\n\
         enum { A, B };\nenum { A, B };\nconst float B = 1;\n",
    );
    assert_eq!(errors(&index), Vec::<Code>::new(), "{:?}", messages(&index));
    let different = fte_index_of("void() b = #12;\nvoid() b = #13;\n");
    assert_eq!(errors(&different), [Code::E0363]);
}

// spec FTEF-17.10: a builtin's number is the `binum` FTEQCC binds (FTE-17.6): `#16777217i` is
// not `#16777216`, and `#4294967313i` is `#17`
#[test]
fn builtins_compare_by_the_number_fteqcc_binds() {
    let int = fte_index_of("void() b = #16777217i;\nvoid() b = #16777216;\n");
    assert_eq!(errors(&int), [Code::E0363]);
    let wrapped = fte_index_of("void() b = #4294967313i;\nvoid() b = #17;\n");
    assert_eq!(
        errors(&wrapped),
        Vec::<Code>::new(),
        "{:?}",
        messages(&wrapped)
    );
}

// spec FTEF-17.10: an initialiser that is no literal is compared by its text, token for token:
// the same tokens spaced differently are the same value, other tokens are not.
#[test]
fn other_initialisers_compare_token_for_token() {
    let spaced = fte_index_of("const float a = 1 + 2;\nconst float a = 1+2;\n");
    assert_eq!(
        errors(&spaced),
        Vec::<Code>::new(),
        "{:?}",
        messages(&spaced)
    );
    let other = fte_index_of("const float a = 1 + 2;\nconst float a = 1 + 3;\n");
    assert_eq!(errors(&other), [Code::E0363]);
}

// spec FTEF-17.21: a redeclaration whose type involves a type name or an unknown type is no
// mismatch; one between two simple types still is, and so is a pointer against a non-pointer.
// spec FTEF-11.2: `__variant` mixes with a concrete type without a type error.
#[test]
fn opaque_types_are_compatible() {
    let index = fte_index_of(
        "typedef float bool;\nbool flag;\nfloat flag;\n__variant(float) get;\nfloat(float) get = #1;\n\
         float *p;\nfloat *p;\n",
    );
    assert_eq!(errors(&index), Vec::<Code>::new(), "{:?}", messages(&index));
    let mismatch = fte_index_of("float x;\nstring x;\n");
    assert_eq!(errors(&mismatch), [Code::E0205]);
    let pointer = fte_index_of("float *p;\nentity p;\n");
    assert_eq!(errors(&pointer), [Code::E0205]);
}

// spec FTEF-17.11: a function with no body is an error whether or not it is referred to,
// unless it is marked `noref` and not referred to; a member function a class declares and no
// `Class::member` defines has none either (FTEF-19.41).
#[test]
fn undefined_functions_are_reported_unless_noref_and_unused() {
    let unused = fte_index_of("void() never;\n");
    assert_eq!(errors(&unused), [Code::E0211]);
    assert_eq!(
        unused
            .diagnostics
            .first()
            .map(|d| d.diagnostic.message.as_str()),
        Some("function never has no body")
    );
    let used = fte_index_of("void() needed;\nvoid() f = { needed(); };\n");
    assert_eq!(errors(&used), [Code::E0211]);
    let noref = fte_index_of("noref void() never;\n");
    assert_eq!(errors(&noref), Vec::<Code>::new());
    let member = fte_index_of("class A { nonvirtual void M(void); };\n");
    assert_eq!(errors(&member), [Code::E0211]);
    let defined = fte_index_of("class A { nonvirtual void M(void); };\nvoid A::M(void) {};\n");
    assert_eq!(errors(&defined), Vec::<Code>::new());
    let noref_used = fte_index_of("noref void() needed;\nvoid() f = { needed(); };\n");
    assert_eq!(errors(&noref_used), [Code::E0211]);
}

// spec FTEF-17.9: a builtin given for a function with a body keeps the body, with a warning
// spec QCD-7.23: W0206 "incompatible redeclaration. Ignoring replacement of qc function with builtin."
#[test]
fn builtin_after_body_is_a_warning() {
    let index =
        fte_index_of("float(float a) sin = { return a; };\nfloat(float angle) sin = #60;\n");
    assert_eq!(
        errors(&index),
        Vec::<Code>::new(),
        "{:?}",
        coded_messages(&index)
    );
    assert_eq!(
        coded_messages(&index),
        ["W0206 incompatible redeclaration. Ignoring replacement of qc function with builtin."]
    );
    assert!(!Code::W0206.is_error());
    // A builtin marked `noref` marks the body's definition unused first, so the two are not
    // compared (copper's client module, under `#pragma noref 1`).
    let index =
        fte_index_of("float(float a) sin = { return a; };\nnoref float(float angle) sin = #60;\n");
    assert_eq!(coded_messages(&index), Vec::<String>::new());
    // A builtin and then a body, or a body twice, is a "redeclaration of function body" and
    // still "NAME redeclared" (QCD-3.6, FTEF-19.57).
    let index = fte_index_of("float(float a) cos = #61;\nfloat(float a) cos = { return a; };\n");
    assert_eq!(errors(&index), [Code::E0216, Code::E0363]);
    let index = fte_index_of("float() g = { return 1; };\nfloat() g = { return 2; };\n");
    assert_eq!(errors(&index), [Code::E0216, Code::E0363]);
    // A builtin of another type is the type mismatch of QCD-3.5.
    let index = fte_index_of("float(float a) tan = { return a; };\nvoid() tan = #62;\n");
    assert_eq!(errors(&index), [Code::E0205]);
    // Vanilla keeps QCD-3.6.
    let vanilla =
        tests::index_of("float(float a) sin = { return a; };\nfloat(float a) sin = #60;\n");
    assert_eq!(errors(&vanilla), [Code::E0206]);
}

// spec FTEF-17.9: as in FTEF-17.8, a function marked `noref` is not compared, so a builtin
// given for it after its body is neither the warning nor "NAME redeclared".
#[test]
fn builtin_after_a_noref_body_is_accepted() {
    let index =
        fte_index_of("noref float(float a) sin = { return a; };\nfloat(float a) sin = #60;\n");
    assert_eq!(coded_messages(&index), Vec::<String>::new());
}

/// Two classes with a member `m` each, `A` first, so a member access whose base's class is
/// not known resolves to `A`'s by name (FTEF-17.3); every access below whose base is a `B`
/// must find `B`'s. `C::inner` and `C::Get()` are of class `A` while the globals `inner` and
/// `Get` are of class `B`.
const TWO_CLASSES: &str = "\
entity self;
class A { float m; };
class B { float m; nonvirtual void Touch(void); };
class C { A inner; static A Get(void) = #5; };
B b;
B *pb;
B inner;
B Get(void) { return b; };
B make_b(void) { return b; };
void B::Touch(void) { this.m = 0; };
void() user = {
\tb.m = 1;
\t((B)self).m = 2;
\tmake_b().m = 3;
\tpb->m = 4;
\tC::inner.m = 5;
\tC::Get().m = 6;
};
";

// spec FTEF-17.3: the member after `.` is the member of the class of the base when that is
// known from a name's declared type, `this`, a cast in parentheses, a call's return type or a
// pointer to a class.
#[test]
fn a_member_access_resolves_in_the_class_of_its_base() {
    let index = fte_index_of(TWO_CLASSES);
    // spec FTEF-24.5: a member through a pointer to a class is no struct's (the pinned FTEQCC,
    // 2026-10-27: line 15, `pb->m`)
    // spec FTEF-24.7: the class prints as `class B`
    assert_eq!(
        messages(&index),
        ["indirection in class B - not a struct or union"]
    );
    let b_m = member(&index, "B", "m");
    for needle in ["this.m", "b.m", "self).m", "make_b().m", "pb->m"] {
        assert_eq!(
            target_of(&index, TWO_CLASSES, needle, 0),
            Some(b_m),
            "{needle}"
        );
    }
}

// spec FTEF-17.3: a scoped base, `Class::name` or `Class::name()`, is not the global of the
// same name: its class is not taken from that global's type.
#[test]
fn a_scoped_base_is_not_the_global_of_its_name() {
    let index = fte_index_of(TWO_CLASSES);
    let a_m = member(&index, "A", "m");
    assert_eq!(
        target_of(&index, TWO_CLASSES, "inner.m", 0),
        Some(a_m),
        "C::inner.m"
    );
    assert_eq!(
        target_of(&index, TWO_CLASSES, "Get().m", 0),
        Some(a_m),
        "C::Get().m"
    );
}

// spec FTEF-17.14: `Class::member` declares a member the class does not, of the kind its type
// gives, and a later `Class::member` refers to it; a scope that is no class names the global
// `Scope::member`.
#[test]
fn a_scoped_definition_adds_a_member_or_a_global() {
    let source = "class A { float x; };\n\
                  float A::extra;\nfloat A::extra;\n\
                  void A::Extra(void);\nvoid A::Extra(void) { this.extra = 1; };\n\
                  float Other::g = 1;\nvoid() f = { local float n = Other::g; };\n";
    let index = fte_index_of(source);
    // FTEF-19.15: a member the class does not declare is a warning, and a scope that is no
    // class an error, after which the global is still recorded.
    assert_eq!(
        messages(&index),
        ["Other is not a class", "\"Other\" is not a type"]
    );
    let warnings: Vec<&str> = index
        .diagnostics
        .iter()
        .filter(|d| d.diagnostic.code == Code::W0216)
        .map(|d| d.diagnostic.message.as_str())
        .collect();
    assert_eq!(
        warnings,
        [
            "A::extra is not part of class A",
            "A::Extra is not part of class A"
        ]
    );
    let extra = member(&index, "A", "extra");
    assert_eq!(index.defs[extra.index()].kind, DefKind::Field);
    assert!(!index.defs[extra.index()].initialized);
    assert_eq!(index.refs.iter().filter(|r| r.def == extra).count(), 2);
    let function = member(&index, "A", "Extra");
    assert_eq!(index.defs[function.index()].kind, DefKind::Function);
    assert!(index.defs[function.index()].initialized);
    let global = index
        .defs
        .iter()
        .position(|d| d.name == "Other::g")
        .map(DefId::new)
        .unwrap();
    assert_eq!(index.defs[global.index()].member_of, None);
    assert_eq!(
        target_of(&index, source, "Other::g", 0),
        None,
        "the definition"
    );
    // FTEF-19.33: the use's scope is no type, so the use names nothing.
    assert_eq!(target_of(&index, source, "Other::g", 1), None, "the use");
}

// spec FTEF-17.18: `self` in a member function is `this`, with F331's warning when it is on
// spec QCD-7.109: W0316 "'self' used inside OO function, use 'this'."
// spec FTEF-17.16: an inline member function sees the members declared before it, where a
// warning pragma ahead of the class moves the text the parser read
#[test]
fn self_in_member_functions_is_this() {
    let messages = |pragma: &str| -> Vec<String> {
        let source = format!(
            "{pragma}\nentity self; .float y;\nclass C : entity {{ float x;\n\
             void() m = {{ this.x = 1; self.x = 2; self.y = 3; z = 1; }}; float z; }};\n"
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
        .filter(|d| !d.diagnostic.message.ends_with("Assuming non-virtual."))
        .map(|d| format!("{}: {}", d.diagnostic.code.as_str(), d.diagnostic.message))
        .collect()
    };
    let this = "W0316: 'self' used inside OO function, use 'this'.";
    let unknown = "E0301: Unknown value \"z\".";
    assert_eq!(
        messages("#pragma warning enable F331"),
        [unknown, this, this]
    );
    assert_eq!(messages("#pragma warning disable F331"), [unknown]);
}

// spec FTEF-17.14: in a member function a field named bare is `this.field`, its value of the
// type the field holds
#[test]
fn a_bare_field_in_a_member_function_is_its_value() {
    let class = "entity self;\nclass C { float x; nonvirtual void() m; };\n";
    assert_eq!(
        diags(&format!(
            "{class}void() C::m = {{ local float a; a = x + 1; }};\n"
        )),
        []
    );
    assert_eq!(
        diags(&format!(
            "{class}void() C::m = {{ local float a; a = x * \"s\"; }};\n"
        )),
        [
            one_pair(Code::E0302, "type mismatch for * (float and string)"),
            one_pair(Code::E0213, "Cannot cast from string to float"),
        ]
    );
}

// spec FTEF-17.21: a pointer is compared with a pointer by what it points to, and is never the
// type of a non-pointer
#[test]
fn pointers_are_compared_by_what_they_point_to() {
    for (source, mismatch) in [
        ("float a;\nextern \"C\" { float *a; }\n", true),
        ("extern \"C\" { float *a; }\nfloat a;\n", true),
        (
            "extern \"C\" { float *a; }\nextern \"C\" { float *a; }\n",
            false,
        ),
        (
            "extern \"C\" { float *a; }\nextern \"C\" { string *a; }\n",
            true,
        ),
        (
            "extern \"C\" { float **a; }\nextern \"C\" { float *a; }\n",
            true,
        ),
        (
            "typedef float t;\nextern \"C\" { float *a; }\nextern \"C\" { t *a; }\n",
            false,
        ),
        (
            "#pragma flag disable qcfuncs\nfloat *a, b;\nfloat b;\n",
            false,
        ),
        (
            "#pragma flag disable qcfuncs\nfloat *a, b;\nfloat *b;\n",
            true,
        ),
    ] {
        let want: Vec<Code> = if mismatch {
            vec![Code::E0205]
        } else {
            Vec::new()
        };
        assert_eq!(passes_errors(source), want, "{source:?}");
    }
}

// spec FTEF-17.3: the type a value names goes through one pointer to a named type, and no
// other type names one
#[test]
fn reviewer_type_name_goes_through_a_pointer() {
    let named = Type::Named(Rc::from("Thing"));
    assert_eq!(named.type_name(), Some("Thing"));
    assert_eq!(Type::Pointer(Rc::new(named)).type_name(), Some("Thing"));
    for ty in [
        Type::Unknown,
        Type::Simple(SimpleType::Entity),
        Type::Field(Rc::new(Type::Named(Rc::from("Thing")))),
        Type::Pointer(Rc::new(Type::Simple(SimpleType::Float))),
    ] {
        assert_eq!(ty.type_name(), None, "{ty:?}");
    }
}

// spec FTEF-17.1: under the FTEQCC profile a member function's body finds the class's
// members before a global of the same name
#[test]
fn reviewer_member_before_global() {
    let source = "float hp;\nclass c { float hp; nonvirtual void() hurt = { this.hp = 1; }; };";
    let index = fte_index_of(source);
    assert!(index.diagnostics.is_empty(), "{:?}", index.diagnostics);
    let use_at = nth_offset(source, "hp", 2);
    let (def, _) = index.definition_at(FileId::new(0), use_at).unwrap();
    assert!(index.def(def).unwrap().member_of.is_some());
}

// spec FTEF-17.10: under FTEQCC a builtin initialised again with the same number, written as a
// float or a fraction of zeros, or with the same `#0:NAME`, is accepted, and with another
// number is E0363, as the pinned FTEQCC compiles the first two and reports "incompatible
// redeclaration" for the third
#[test]
fn reviewer_builtins_initialised_again_compare_by_number() {
    for (source, redeclared) in [
        ("void() f = #16;\nvoid() f = #16.0;\n", false),
        ("void() f = #0:ex_a;\nvoid() f = #0:ex_a;\n", false),
        ("void() f = #5;\nvoid() f = #6;\n", true),
    ] {
        let index = fte_index_of(source);
        let codes: Vec<_> = index
            .diagnostics
            .iter()
            .filter(|d| d.diagnostic.code.is_error())
            .map(|d| d.diagnostic.code)
            .collect();
        let expected = if redeclared {
            vec![qc_diag::Code::E0363]
        } else {
            vec![]
        };
        assert_eq!(codes, expected, "{source}");
    }
}

// spec FTEF-17.8: a builtin first given to a `noref` definition is never compared, however
// often it is initialised again or with whatever engine name; the pinned FTEQCC compiles both
// with no error
#[test]
fn reviewer_a_noref_builtin_is_never_compared() {
    for source in [
        "noref void() f = #5:ex_a;\nvoid() f = #5:ex_b;\nvoid() f = #5:ex_b;\n",
        "noref void() f = #5:ex_a;\nvoid() f = #5:ex_b;\nvoid() f = #5:ex_a;\n",
    ] {
        assert!(fte_module_errors(&[source], false).is_empty(), "{source}");
    }
}

// spec FTEF-17.11: a bodyless function a macro writes is an error, whether or not it is
// referred to
#[test]
fn reviewer_a_bodyless_function_a_macro_writes_is_an_error() {
    let (errors, _) = fte_binding("#define V(a, ...) a,##__VA_ARGS__", "V(#5, g)");
    assert_eq!(errors, [qc_diag::Code::E0211]);
    let (errors, _) = fte_binding("#define V(a, ...) a __VA_ARGS__", "V(#5, :ex_a, b)");
    assert_eq!(errors, [qc_diag::Code::E0211]);
    assert_eq!(fte_binding("noref void() g;", "#5"), bound(5, "f"));
}

// spec FTEF-17.14: a field named bare in a member function is `this.field` through the global
// `self`, without which FTEQCC ends; a member function is found either way
#[test]
fn a_field_is_found_through_self() {
    for source in [
        "class C { float a; void() m = { a = 1; }; };",
        "class C { float a; virtual void() m = { a = 1; }; };",
        "class C { float a; void() m; }; void C::m(void) { a = 1; };",
    ] {
        assert_eq!(declared_errors(source, &[]), [Code::E0301], "{source}");
        assert_eq!(
            declared_errors(&format!("entity self; {source}"), &[]),
            [],
            "{source}"
        );
    }
    for source in [
        "class C { float a; void() m = { this.a = 1; }; };",
        "class C { void() m = {}; void() n = { m(); }; };",
    ] {
        assert_eq!(declared_errors(source, &[]), [], "{source}");
    }
}
