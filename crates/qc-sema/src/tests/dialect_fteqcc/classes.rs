// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-9 Classes: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-9.

use qc_diag::Code;

use crate::symbol::{DefId, DefKind};
use crate::tests::fixtures::classes::class_messages;
use crate::tests::fixtures::dialect_full::{CLASSES, defs_named, targets};
use crate::tests::fixtures::members::{member, target_of};
use crate::tests::fixtures::passes::{errors_with, passes_errors};
use crate::tests::fixtures::type_declarations::{check, declared_errors};
use crate::tests::{errors, fte_index_of, messages, one};

// spec FTEF-9.14: an implicit cast between entity types warns when neither the value's class nor
// one it derives from has the target's members; a class with no parent derives from the entity
#[test]
fn a_class_cast_warns_when_no_class_in_the_chain_has_the_members() {
    let warned = [
        (
            "class C { float a; }; entity e; void() h = { C c = e; };",
            "Implicit cast from entity to class C",
        ),
        (
            "class C { float a; }; class D { string b; }; D d; void(C c) k = {}; \
             void() h = { k(d); };",
            "Implicit cast from class D to class C",
        ),
        (
            "class C { float a; }; class D { float a; string b; }; D d; void() h = { C c = d; };",
            "Implicit cast from class D to class C",
        ),
        (
            "class C { float a; virtual void() m; }; class D { float a; nonvirtual void() m; }; \
             D d; void() h = { C c = d; };",
            "Implicit cast from class D to class C",
        ),
    ];
    for (source, message) in warned {
        let found: Vec<_> = class_messages(source)
            .into_iter()
            .filter(|(code, _)| *code != Code::E0211)
            .collect();
        assert_eq!(found, one(Code::W0220, message), "{source}");
    }
    let silent = [
        "class C { }; entity e; void(C c) k = {}; void() h = { k(e); C c2 = e; };",
        "class C { float a; }; C c; void() h = { entity e = c; };",
        "class C { float a; }; class D : C { float b; }; C c; void() h = { D d = c; };",
        "class C { float a; static float s; }; class D { float a; }; D d; \
         void() h = { C c = d; };",
        "class B { string z; }; class C : B { float a; }; class D : B { float a; }; D d; \
         void() h = { C c = d; };",
        "class C { float a; }; entity e; void() h = { C c = (C)e; };",
        "class C { .C next; }; class D { .C next; }; D d; void() h = { C c = d; };",
    ];
    for source in silent {
        assert_eq!(class_messages(source), [], "{source}");
    }
}

// spec FTEF-9.14: a global initialised with a cast of a variable is no constant
// spec FTEF-34.9: the types a global initialiser's casts write are read as a body's
#[test]
fn a_global_initialised_with_a_cast_of_a_variable_is_no_constant() {
    assert_eq!(
        class_messages("class C { }; entity e; C c = (C)e;"),
        one(Code::E0214, "initializer for 'c' is not constant")
    );
    assert_eq!(
        class_messages("float e; float c = (float)e;"),
        one(Code::E0214, "initializer for 'c' is not constant")
    );
    assert_eq!(class_messages("const float e = 2; float c = (float)e;"), []);
    assert_eq!(class_messages("float c = (float)5;"), []);
}

// spec FTEF-9.15, QCD-3.57: a virtual member a parent has as a nonvirtual function is refused
#[test]
fn a_virtual_member_a_parent_has_as_nonvirtual_is_refused() {
    assert_eq!(
        class_messages(
            "class C { nonvirtual void() m = {}; }; class D : C { virtual void() m = {}; };"
        ),
        one(
            Code::E0350,
            "m defined as virtual in D, but nonvirtual in C"
        )
    );
    assert_eq!(
        class_messages(
            "class C { virtual void() m = {}; }; class D : C { virtual void() m = {}; };"
        ),
        []
    );
}

// spec FTEF-9.16, QCD-7.107: an unqualified member function is assumed nonvirtual with a
// warning, unless a `virtual:` or `nonvirtual:` label set the default
#[test]
fn an_unqualified_member_function_warns() {
    assert_eq!(
        class_messages("class C { void() m = {}; };"),
        one(Code::W0265, "C::m was not qualified. Assuming non-virtual.")
    );
    for source in [
        "class C { virtual: void() m = {}; };",
        "class C { nonvirtual: void() m = {}; };",
        "class C { static void() m = {}; };",
        "class C { float a; };",
    ] {
        assert_eq!(class_messages(source), [], "{source}");
    }
}

// spec FTEF-9.16, QCD-7.107: a constructor is warned of being static, returning a value and
// taking arguments, each naming the token after its name
#[test]
fn a_constructor_is_warned_of_its_qualifiers_and_type() {
    assert_eq!(
        class_messages("class C { static float() C = { return 1; }; };"),
        [
            (
                Code::W0265,
                "Constructor C::= should not be static.".to_owned()
            ),
            (
                Code::W0265,
                "Constructor C::= does not return void.".to_owned()
            ),
        ]
    );
    assert_eq!(
        class_messages("class C { nonvirtual void(float a) C = {}; };"),
        one(
            Code::W0265,
            "Constructor arguments are not supported at this time C::=. Use named fields instead."
        )
    );
    assert_eq!(
        class_messages("class C { float() C[2]; };"),
        one(Code::W0265, "Constructor C::; does not return void.")
    );
    assert_eq!(class_messages("class C { nonvirtual void() C = {}; };"), []);
}

// spec FTEF-9.16, QCD-3.58: more than one of `virtual`, `nonvirtual` and `static` or `const` is
// refused
#[test]
fn conflicting_member_qualifiers_are_refused() {
    assert_eq!(
        class_messages("class C { virtual static void() m = {}; };"),
        one(Code::E0351, "Multiple conflicting qualifiers on C::=.")
    );
    assert_eq!(
        class_messages("class C { const nonvirtual void() m; };")[0],
        (
            Code::E0351,
            "Multiple conflicting qualifiers on C::;.".to_owned()
        )
    );
}

// spec FTEF-9.16: a member function nothing defines is named by its class, and an array of member
// functions is not reported
#[test]
fn a_member_function_with_no_body_is_named_by_its_class() {
    assert_eq!(
        class_messages("class C { virtual void() n; };"),
        one(Code::E0211, "function C::n has no body")
    );
    assert_eq!(
        class_messages("class C { static void() C, n; };"),
        [
            (
                Code::W0265,
                "Constructor C::, should not be static.".to_owned()
            ),
            (Code::E0211, "function C::C has no body".to_owned()),
            (Code::E0211, "function C::n has no body".to_owned()),
        ]
    );
    assert_eq!(class_messages("class C { virtual void() n[2]; };"), []);
}

// spec FTEF-9.17: a member's `0` is its token's text, a vector's being its last component's
#[test]
fn a_member_zero_is_its_token_text() {
    let refused = |value: &str| {
        class_messages(&format!("class C {{ float a = {value}; }};"))
            .iter()
            .any(|(code, _)| *code == Code::E0257)
    };
    for value in ["0", "0i"] {
        assert!(!refused(value), "{value}");
    }
    for value in ["0x0", "00", "0.0", "-0", "1"] {
        assert!(refused(value), "{value}");
    }
    let vector = |value: &str| class_messages(&format!("class C {{ vector v = {value}; }};"));
    assert_eq!(vector("'0 0 0'"), []);
    assert_eq!(vector("'1 0 0'"), []);
    assert_eq!(
        vector("'0 0 1'"),
        one(Code::E0257, "Can only initialise member functions")
    );
    assert_eq!(class_messages("class C { string s = 0; };"), []);
}

// spec FTEF-9.18: `Class::name` names the member through the class: a field, a static global or
// constant, or the member function
#[test]
fn a_scoped_member_name_is_the_member() {
    assert_eq!(
        class_messages("class C { float a; }; float x = C::a;"),
        one(Code::E0213, "Cannot cast from .float to float")
    );
    for member in ["static float a;", "static float a = 1;"] {
        assert_eq!(
            class_messages(&format!("class C {{ {member} }}; float x = C::a;")),
            one(Code::E0214, "initializer for 'x' is not constant"),
            "{member}"
        );
    }
    for source in [
        "class C { const float a = 1; }; float x = C::a;",
        "class C { nonvirtual void() m = {}; }; void() x = C::m;",
        "class C { virtual void() m = {}; }; void() x = C::m;",
        "class C { virtual void() m; }; void() x = C::m; void() C::m = {};",
        "class C { static float a; }; void() g = { local float x = C::a; C::a = 2; };",
    ] {
        assert_eq!(class_messages(source), [], "{source}");
    }
}

// spec FTEF-9.19: a vector data member has its components' fields, an array of vectors none
#[test]
fn a_vector_member_has_component_fields() {
    assert_eq!(
        class_messages("class C { vector v; }; C c; void() g = { c.v_x = 1; c.v_y = 2; };"),
        []
    );
    assert_eq!(
        class_messages("class C { vector v; }; C c; void() g = { c.v_w = 1; };"),
        one(Code::E0319, "Unknown field \"v_w\" in class \"C\"")
    );
    assert_eq!(
        class_messages("class C { vector v[2]; }; C c; void() g = { c.v_x = 1; };"),
        one(Code::E0319, "Unknown field \"v_x\" in class \"C\"")
    );
}

// spec FTEF-9.1: a class and its parent; members of the parent are members of the child.
// spec FTEF-17.1: a class's name is a type and a value, `spawn(Thing)`.
// spec FTEF-17.14: members resolve through the class and its parents, a member function by its
// bare name, a field as `this.field`.
#[test]
fn class_members_resolve() {
    let index = fte_index_of(CLASSES);
    assert_eq!(errors(&index), Vec::<Code>::new(), "{:?}", messages(&index));
    let base_field = defs_named(&index, "m_flBase");
    assert_eq!(base_field.len(), 1);
    // `m_flBase` is used in Base::Spawned and in Thing::Thing, both the parent's member.
    assert_eq!(
        targets(&index, CLASSES, "m_flBase")
            .iter()
            .filter(|d| **d == base_field[0])
            .count(),
        2
    );
    let thing = defs_named(&index, "Thing")[0];
    assert!(targets(&index, CLASSES, "Thing").contains(&thing));
    // A member is not a global by its name.
    assert!(index.defs[base_field[0].index()].member_of.is_some());
}

// spec FTEF-9.2: a virtual member function is a field, a nonvirtual or static one a function.
// spec FTEF-9.3: a data member is a field of the class.
// spec FTEF-9.4: `Class::member` defines the member its class declares, and refers to it.
#[test]
fn member_kinds_and_definitions() {
    let index = fte_index_of(CLASSES);
    let kind = |name: &str| index.defs[defs_named(&index, name)[0].index()].kind;
    assert_eq!(kind("Spawned"), DefKind::Field);
    assert_eq!(kind("Helper"), DefKind::Function);
    assert_eq!(kind("Make"), DefKind::Function);
    assert_eq!(kind("m_flTime"), DefKind::Field);
    // Base and Thing each declare `Spawned`; each definition refers to its own.
    let spawned: Vec<DefId> = defs_named(&index, "Spawned")
        .into_iter()
        .filter(|d| !index.defs[d.index()].generated)
        .collect();
    assert_eq!(spawned.len(), 2);
    let defined: Vec<_> = targets(&index, CLASSES, "Spawned");
    assert!(defined.contains(&spawned[0]) && defined.contains(&spawned[1]));
    assert!(index.defs[spawned[1].index()].initialized);
}

// spec FTEF-9.5: every class defines `spawnfunc_Name`, never undefined, which a program may
// define itself.
#[test]
fn classes_define_spawn_functions() {
    let index = fte_index_of("class A { };\nvoid() f = { spawnfunc_A(); };\n");
    assert_eq!(errors(&index), Vec::<Code>::new());
    let defined =
        fte_index_of("class A { };\nvoid() spawnfunc_A = { };\nvoid() f = { spawnfunc_A(); };\n");
    assert_eq!(errors(&defined), Vec::<Code>::new());
}

/// Two classes for their spawn functions: `B` declares `V` again, and `A` gives `W` no body.
const SPAWNED: &str = "\
entity self;
.string classname;
class A { virtual void() V; virtual void() W; void A(void); };
void A::V(void) { };
void A::A(void) { };
class B : A { virtual void() V; void B(void); };
void B::V(void) { super::V(); };
void B::B(void) { };
";

// spec FTEF-9.29: a virtual member's body defines the function `CLASS::NAME`, a member of its
// class the model makes
#[test]
fn a_virtual_member_body_defines_its_function() {
    let index = fte_index_of(SPAWNED);
    assert_eq!(messages(&index), ["function A::W has no body"]);
    let member = |class: &str, name: &str| {
        defs_named(&index, name)
            .into_iter()
            .find(|d| {
                let def = &index.defs[d.index()];
                !def.generated
                    && def
                        .member_of
                        .is_some_and(|c| index.defs[c.index()].name == class)
            })
            .unwrap()
    };
    let base_v = member("A", "V");
    let function = index.virtual_function(base_v).unwrap();
    let def = &index.defs[function.index()];
    assert_eq!(def.kind, DefKind::Function);
    assert_eq!(def.member_of, index.defs[base_v.index()].member_of);
    assert!(def.generated);
    assert!(def.initialized);
    // `W` has no body, so its function is not defined.
    let w = index.virtual_function(member("A", "W")).unwrap();
    assert!(!index.defs[w.index()].initialized);
}

// spec FTEF-9.27: a class's spawn function the program gives no body is the model's: the class's
// name stored to `classname`, each class's virtual members' functions from the root down, one a
// class below declares again by each in turn, and each constructor called, the class's own first
#[test]
fn a_spawn_function_is_written_by_the_model() {
    let index = fte_index_of(SPAWNED);
    let spawnfunc = |name: &str| defs_named(&index, name)[0];
    let ids: Vec<_> = index.spawn_functions().iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, [spawnfunc("spawnfunc_A"), spawnfunc("spawnfunc_B")]);
    let spawn = &index.spawn_functions()[1].1;
    assert_eq!(index.defs[spawn.this.index()].name, "self");
    let (classname, name) = spawn.classname.as_ref().unwrap();
    assert_eq!(index.defs[classname.index()].name, "classname");
    assert_eq!(name.as_slice(), b"B");
    let name = |def: DefId| {
        let def = &index.defs[def.index()];
        let class = def.member_of.map(|c| index.defs[c.index()].name.clone());
        format!("{}::{}", class.unwrap_or_default(), def.name)
    };
    // `A`'s `V`, then `B`'s own, which `B` declares again.
    let table: Vec<_> = spawn
        .table
        .iter()
        .map(|&(member, function)| (name(member), name(function)))
        .collect();
    assert_eq!(
        table,
        [
            ("A::V".to_owned(), "A::V".to_owned()),
            ("B::V".to_owned(), "B::V".to_owned())
        ]
    );
    assert!(index.defs[spawn.table[1].1.index()].generated);
    let constructors: Vec<_> = spawn.constructors.iter().map(|&c| name(c)).collect();
    assert_eq!(constructors, ["B::B", "A::A"]);
    // A spawn function the program defines is its own.
    let defined = fte_index_of("class A { };\nvoid() spawnfunc_A = { };\n");
    assert_eq!(defined.spawn_functions(), []);
}

// spec FTEF-9.2: `virtual:` makes the member functions after it virtual and `nonvirtual:`
// ends that; a member's own `nonvirtual` or `static` overrides the label, and a member
// function with no qualifier and no label is not virtual.
#[test]
fn access_labels_set_the_default_member_kind() {
    let index = fte_index_of(
        "class K {\n\
         \tvirtual: void V(void); nonvirtual void X(void); static void S(void);\n\
         \tpublic: void Pub(void);\n\
         \tnonvirtual: void N(void);\n\
         };\n\
         class L { void Plain(void); };\n",
    );
    let kind = |class: &str, name: &str| index.defs[member(&index, class, name).index()].kind;
    assert_eq!(kind("K", "V"), DefKind::Field);
    assert_eq!(kind("K", "X"), DefKind::Function);
    assert_eq!(kind("K", "S"), DefKind::Function);
    assert_eq!(
        kind("K", "Pub"),
        DefKind::Field,
        "`public:` keeps `virtual:`"
    );
    assert_eq!(kind("K", "N"), DefKind::Function);
    assert_eq!(kind("L", "Plain"), DefKind::Function);
}

// spec FTEF-9.4: `Name(void);` with no return type in class `Name` is its constructor, a
// member named after the class at that name; a member function returning the class is no
// constructor.
#[test]
fn a_constructor_is_a_member_named_after_its_class() {
    let source = "class C { C(void); Other(void); };\nvoid C::C(void) { };\n";
    let index = fte_index_of(source);
    let ctor = member(&index, "C", "C");
    let at = index.defs[ctor.index()].location.span;
    assert_eq!(source.get(at.range()), Some("C"));
    assert_eq!(at.start, source.find("C(void)").unwrap());
    assert_eq!(target_of(&index, source, "C::C", 0), Some(ctor));
    assert_eq!(
        index.defs.iter().filter(|d| d.member_of.is_some()).count(),
        1,
        "`Other(void);` names no member"
    );
    let factory = fte_index_of("class D { D() clone; };\n");
    let named_d = factory.defs.iter().filter(|d| d.name == "D").count();
    assert_eq!(named_d, 1, "only the class itself is named D");
}

// spec FTEF-9.4: a member function's body written in the class is resolved in the class: its
// names are the class's members, and a name that is none is "Unknown value".
#[test]
fn an_inline_member_body_resolves_in_its_class() {
    let source = "class M { float count; nonvirtual void Bump(void) = { this.count = this.count + 1; \
                  nope = 2; }; };\n";
    let index = fte_index_of(source);
    assert_eq!(messages(&index), ["Unknown value \"nope\"."]);
    let count = member(&index, "M", "count");
    assert_eq!(index.refs.iter().filter(|r| r.def == count).count(), 2);
}

// spec FTEF-9.20: `virtual`, `nonvirtual` and `inline` written on a member that is no function,
// and `inline` on a prototype or a virtual function, end FTEQCC
// spec QCD-4.80: E0379 for each
#[test]
fn words_only_a_member_function_takes() {
    let messages = |member: &str| -> Vec<(Code, String)> {
        fte_index_of(&format!("class C : entity {{ {member} }};\n"))
            .diagnostics
            .iter()
            .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
            .filter(|(_, m)| !m.ends_with("Assuming non-virtual.") && !m.ends_with("has no body"))
            .collect()
    };
    let e = |message: &str| vec![(Code::E0379, message.to_owned())];
    let virtuality = e("virtual keyword on member that is not a function");
    assert_eq!(messages("virtual float m;"), virtuality);
    assert_eq!(messages("nonvirtual float m;"), virtuality);
    assert_eq!(
        messages("inline float m;"),
        e("inline keyword on member that is not a function")
    );
    let prototype = e("inline keyword on function prototype or virtual function");
    assert_eq!(messages("inline void() m;"), prototype);
    assert_eq!(messages("virtual inline void() m = { };"), prototype);
    assert!(messages("inline void() m = { };").is_empty());
    assert!(messages("virtual: float x;").is_empty());
    assert_eq!(messages("virtual: inline void() m = { };"), prototype);
}

// spec FTEF-9.7, QCD-3.40, QCD-3.41, QCD-3.42: a class's parent is a type that is a class or an
// entity, the same each time the class is given its members
#[test]
fn a_class_parent_is_read_as_a_type() {
    let insens = ["-Fcaseinsens"];
    assert_eq!(
        passes_errors("class C { float x; };\nclass D : C { float y; };\n"),
        []
    );
    assert_eq!(
        passes_errors("class D : Nope { float y; };\n"),
        [Code::E0240]
    );
    assert_eq!(passes_errors("class C : C { float z; };\n"), [Code::E0240]);
    assert_eq!(
        passes_errors("class C { float x; };\nclass D : c { float y; };\n"),
        [Code::E0240]
    );
    assert_eq!(
        errors_with(
            "class C { float x; };\nclass D : c { float y; };\n",
            &insens
        ),
        []
    );
    assert_eq!(
        passes_errors("class D : float { float y; };\n"),
        [Code::E0241]
    );
    assert_eq!(
        passes_errors("struct S { float a; };\nclass D : S { float y; };\n"),
        [Code::E0241]
    );
    assert_eq!(
        passes_errors("enum En { A };\nclass D : En { float y; };\n"),
        [Code::E0241]
    );
    assert_eq!(passes_errors("class D : entity { float y; };\n"), []);
    assert_eq!(
        passes_errors("typedef entity E;\nclass D : E { float y; };\n"),
        []
    );
    let changed = "class C { float x; };\nclass D { float y; };\n";
    assert_eq!(
        passes_errors(&format!("{changed}class C : D {{ float z; }};\n")),
        [Code::E0242]
    );
    assert_eq!(
        errors_with(&format!("{changed}class c : D {{ float z; }};\n"), &insens),
        [Code::E0242]
    );
}

// spec FTEF-9.10, QCD-3.53: a member given a value is a function, `static` or `const`, or the
// value is 0
#[test]
fn only_a_member_function_is_initialised() {
    check(
        Code::E0257,
        &[
            "class C { float a = 1; };",
            "class C { var float a = 1; };",
            "class C { string a = \"x\"; };",
        ],
        &[
            "class C { float a = 0; };",
            "class C { static float a = 1; };",
            "class C { const float a = 1; };",
            "class C { void() m = {}; };",
        ],
    );
}

// spec FTEF-9.12: a class whose name is a struct's is "Parent class changed", another sized
// type's name is refused too; under `-Fcaseinsens` a class in another case is the class
#[test]
fn a_class_named_as_another_type_is_refused() {
    check(
        Code::E0242,
        &[
            "struct S { float a; }; class S { float b; };",
            "class float { float a; };",
            "typedef float T; class T { float b; };",
            "enum E { A }; class E { float b; };",
        ],
        &["class C { float a; }; class C { float a; };"],
    );
    let other_case = "class C { float a; }; class c { float a; }; c x; C y;";
    assert_eq!(declared_errors(other_case, &["-Fcaseinsens"]), []);
    assert_eq!(declared_errors(other_case, &[]), []);
}

// spec FTEF-9.8: under `-Fcaseinsens` a class's name in another case is the class, as a type and
// after `class`; without it a name in another case is no type
#[test]
fn a_class_name_is_found_in_any_case() {
    let by_name = "class C { float a; }; c x;";
    assert_eq!(declared_errors(by_name, &["-Fcaseinsens"]), []);
    assert_eq!(declared_errors(by_name, &[]), [Code::E0203]);
    let after_class = "class C { float a; }; class c x;";
    assert_eq!(declared_errors(after_class, &["-Fcaseinsens"]), []);
    assert_eq!(declared_errors(after_class, &[]), []);
    let parent = "class D { float d; }; class C : d { float a; };";
    assert_eq!(declared_errors(parent, &["-Fcaseinsens"]), []);
    assert_eq!(declared_errors(parent, &[]), [Code::E0240]);
}

// spec FTEF-9.13, QCD-3.55: a class given its body again is compared member by member and in
// number; a member's type is a type, and a struct by its name is no member
#[test]
fn a_class_body_given_again_is_compared() {
    check(
        Code::E0260,
        &[
            "class C { float a; }; class C { float b; };",
            "class C { float a; }; class C { vector a; };",
            "class C { float a; }; class C { float a; float b; };",
            "class C { float a; }; class C { };",
            "class C; class C { float a; }; class C { float b; };",
        ],
        &[
            "class C { float a; }; class C { float a; };",
            "class C; class C { float a; };",
            "class C { float a; }; class C { float a; } x;",
        ],
    );
    assert_eq!(
        declared_errors(
            "class C { float a; }; class c { float b; };",
            &["-Fcaseinsens"]
        ),
        [Code::E0260]
    );
    assert_eq!(declared_errors("class O { T x; };", &[]), [Code::E0203]);
    assert_eq!(
        declared_errors("struct S { float a; }; class O { S x; };", &[]),
        [Code::E0254]
    );
    assert_eq!(
        declared_errors("struct S { float a; }; class O { S *x; };", &[]),
        []
    );
    assert_eq!(
        declared_errors("class C { float a,; };", &[]),
        [Code::E0201]
    );
}

// spec FTEF-9.12: a class named as a sized type is refused with any body
#[test]
fn a_class_named_as_float_with_no_members_is_refused() {
    assert_eq!(declared_errors("class float { };", &[]), [Code::E0242]);
    assert_eq!(declared_errors("typedef float T; class T;", &[]), []);
}

// spec FTEF-9.13: the constructor is named exactly as the class, under `-Fcaseinsens` too, and
// declared without a body it is a function with none (FTEF-19.41)
#[test]
fn a_constructor_is_named_exactly_as_the_class() {
    assert_eq!(declared_errors("class C { C(); };", &[]), [Code::E0211]);
    assert_eq!(
        declared_errors("class C { C(); }; void C::C(void) {};", &[]),
        []
    );
    assert_eq!(
        declared_errors("class c { C(); };", &["-Fcaseinsens"]),
        [Code::E0203]
    );
}

// spec FTEF-9.13: a `static` or `ignore` member and an array size are compared as FTEQCC
// compares them
#[test]
fn a_class_body_compares_array_sizes_and_skips_globals() {
    check(
        Code::E0260,
        &[
            "class C { float a; }; class C { float a[2]; };",
            "class C { float a; }; class C { ignore float a; };",
        ],
        &["class C { float a; }; class C { float a; static float a; };"],
    );
}

// spec FTEF-9.10: the value that makes no "Can only initialise member functions" is `0` or
// `0i`, as written (FTEF-9.17)
#[test]
fn a_null_member_value_is_the_constant_zero() {
    for source in ["class C { float a = 0; };", "class C { float a = 0i; };"] {
        assert_eq!(declared_errors(source, &[]), [], "{source}");
    }
    for source in [
        "class C { float a = 0.0; };",
        "class C { float a = 00; };",
        "class C { float a = 0x0; };",
        "class C { float a = 0.5; };",
    ] {
        assert_eq!(declared_errors(source, &[]), [Code::E0257], "{source}");
    }
}

// spec FTEF-9.7: under `-Fcaseinsens` a basic type's word is no parent either
#[test]
fn a_basic_type_is_no_parent_in_any_case() {
    for parent in ["vector", "string", "void"] {
        let source = format!("class C : {parent} {{ float a; }};");
        assert_eq!(
            declared_errors(&source, &["-Fcaseinsens"]),
            [Code::E0241],
            "{parent}"
        );
        assert_eq!(declared_errors(&source, &[]), [Code::E0241], "{parent}");
    }
}
