// SPDX-License-Identifier: GPL-3.0-or-later

//! Resolution of the full FTEQCC dialect (`docs/spec/dialect-fteqcc.md`, FTEF-17): classes and
//! their members, type names, intrinsics, and the redeclaration and undefined-function rules
//! FTEQCC applies.

use std::path::PathBuf;

use qc_diag::Code;
use qc_syntax::Dialect;

use super::fte_index_of;
use crate::db::Db;
use crate::expand::ModuleInput;
use crate::ir;
use crate::resolve::ModuleIndex;
use crate::symbol::{DefId, DefKind, FileId};
use crate::ty::Type;

/// The error codes of an index.
fn errors(index: &ModuleIndex) -> Vec<Code> {
    index
        .diagnostics
        .iter()
        .filter(|d| d.diagnostic.code.is_error())
        .map(|d| d.diagnostic.code)
        .collect()
}

/// The messages of an index's errors.
fn messages(index: &ModuleIndex) -> Vec<String> {
    index
        .diagnostics
        .iter()
        .filter(|d| d.diagnostic.code.is_error())
        .map(|d| d.diagnostic.message.clone())
        .collect()
}

/// The definitions named `name`, in order.
fn defs_named(index: &ModuleIndex, name: &str) -> Vec<DefId> {
    index
        .defs
        .iter()
        .enumerate()
        .filter(|(_, d)| d.name == name)
        .map(|(i, _)| DefId::new(i))
        .collect()
}

/// The definition each use of `name` in `source` resolves to, in order of the uses.
fn targets(index: &ModuleIndex, source: &str, name: &str) -> Vec<DefId> {
    let mut out = Vec::new();
    for (offset, _) in source.match_indices(name) {
        let boundary = |b: Option<u8>| b.is_none_or(|b| !(b.is_ascii_alphanumeric() || b == b'_'));
        let before = offset
            .checked_sub(1)
            .and_then(|i| source.as_bytes().get(i).copied());
        let after = offset
            .checked_add(name.len())
            .and_then(|i| source.as_bytes().get(i).copied());
        if !boundary(before) || !boundary(after) {
            continue;
        }
        if let Some(r) = index.refs.iter().find(|r| r.location.span.start == offset) {
            out.push(r.def);
        }
    }
    out
}

const CLASSES: &str = "\
entity self;
.float health;
.void() think;
float time;
entity() spawn = #14;
class Base
{
\tfloat m_flBase;
\tvirtual void Spawned(void);
\tnonvirtual void Helper(void);
};
class Thing : Base
{
\tvoid Thing(void);
\tfloat m_flTime;
\tvirtual void Spawned(void);
\tstatic Thing Make(void);
};
void Base::Spawned(void) { this.m_flBase = 1; };
void Base::Helper(void) { };
void Thing::Thing(void) { this.m_flTime = time; this.m_flBase = 2; };
void Thing::Spawned(void) { super::Spawned(); Helper(); think = Base::Helper; };
Thing Thing::Make(void) { Thing t = spawn(Thing); t.m_flTime = 3; t.health = 1; return t; };
void() user = { Thing t = Thing::Make(); t.Spawned(); ((Thing)self).m_flTime = 4; };
";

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

// spec FTEF-16.4: `super::member` is the parent's member, `Class::member` the class's, and
// `::name` a global.
#[test]
fn scoped_names_resolve() {
    let index = fte_index_of(CLASSES);
    let helper = defs_named(&index, "Helper")[0];
    assert!(targets(&index, CLASSES, "Helper").contains(&helper));
    let global = fte_index_of("float g;\nvoid() f = { local float g; ::g = 1; };\n");
    assert_eq!(errors(&global), Vec::<Code>::new());
    let unknown = fte_index_of("class A { };\nvoid() f = { A::missing(); };\n");
    assert_eq!(messages(&unknown), ["Unknown value \"A::missing\""]);
    // `super::` in a class whose parent is the entity is not checked.
    let entity_parent =
        fte_index_of("class A { virtual void B(void); };\nvoid A::B(void) { super::B(); };\n");
    assert_eq!(errors(&entity_parent), Vec::<Code>::new());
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
// class the model makes, which a scoped call, `super::m()`, calls.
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
    // `super::V()` in `B::V` calls `A`'s function, not the field.
    let calls: Vec<_> = index
        .body(member("B", "V"))
        .unwrap()
        .generated()
        .iter()
        .filter(|s| s.op == qc_progs::Op::Call0)
        .map(|s| s.a)
        .collect();
    assert_eq!(calls, [Some(ir::Name::Def(function, 0))]);
    // A scoped call written before the body it calls calls the function too.
    let early = fte_index_of(
        "entity self;\nclass A { virtual void() V; };\nclass B : A { virtual void() V; };\n\
         void B::V(void) { super::V(); };\nvoid A::V(void) { };\n",
    );
    let b_v = defs_named(&early, "V")
        .into_iter()
        .find(|d| {
            let def = &early.defs[d.index()];
            !def.generated
                && def
                    .member_of
                    .is_some_and(|c| early.defs[c.index()].name == "B")
        })
        .unwrap();
    let a_v = defs_named(&early, "V")
        .into_iter()
        .find(|d| {
            let def = &early.defs[d.index()];
            !def.generated
                && def
                    .member_of
                    .is_some_and(|c| early.defs[c.index()].name == "A")
        })
        .unwrap();
    let call = early
        .body(b_v)
        .unwrap()
        .generated()
        .iter()
        .find(|s| s.op == qc_progs::Op::Call0)
        .map(|s| s.a);
    assert_eq!(
        call,
        Some(early.virtual_function(a_v).map(|f| ir::Name::Def(f, 0)))
    );
    assert!(early.virtual_function(a_v).is_some());
}

// spec FTEF-9.27: a class's spawn function the program gives no body is the model's: the class's
// name stored to `classname`, each class's virtual members' functions from the root down, one a
// class below declares again by each in turn, and each constructor called, the class's own first
#[test]
fn a_spawn_function_is_written_by_the_model() {
    use qc_progs::Op;
    let index = fte_index_of(SPAWNED);
    let spawnfunc = |name: &str| defs_named(&index, name)[0];
    assert_eq!(
        index.spawn_functions(),
        [spawnfunc("spawnfunc_A"), spawnfunc("spawnfunc_B")]
    );
    let body = index.body(spawnfunc("spawnfunc_B")).unwrap();
    assert!(body.followed());
    let ops: Vec<Op> = body.generated().iter().map(|s| s.op).collect();
    assert_eq!(
        ops,
        [
            Op::Address,
            Op::StorepFnc,
            Op::Address,
            Op::StorepFnc,
            Op::Address,
            Op::StorepFnc,
            Op::Call0,
            Op::Call0,
            Op::Done
        ]
    );
    assert_eq!(body.string(ir::StringIndex::new(0)), Some(b"B".as_slice()));
    let name = |n: Option<ir::Name>| match n {
        Some(ir::Name::Def(def, 0)) => {
            let def = &index.defs[def.index()];
            let class = def.member_of.map(|c| index.defs[c.index()].name.clone());
            format!("{}::{}", class.unwrap_or_default(), def.name)
        }
        other => format!("{other:?}"),
    };
    let generated = body.generated();
    // `A`'s `V`, then `B`'s own, which `B` declares again.
    assert_eq!(name(generated[2].b), "A::V");
    assert_eq!(name(generated[3].a), "A::V");
    assert_eq!(name(generated[4].b), "B::V");
    assert_eq!(name(generated[5].a), "B::V");
    let Some(ir::Name::Def(function, 0)) = generated[5].a else {
        panic!("no function stored: {:?}", generated[5]);
    };
    assert!(index.defs[function.index()].generated);
    assert_eq!(name(generated[6].a), "B::B");
    assert_eq!(name(generated[7].a), "A::A");
    // A spawn function the program defines is its own.
    let defined = fte_index_of("class A { };\nvoid() spawnfunc_A = { };\n");
    assert_eq!(defined.spawn_functions(), []);
}

// spec FTEF-31.2: an array of fields read through an entity at an index that is no constant,
// by the array's getter, is not followed to the field read, which would read the array's first
#[test]
fn a_field_array_element_by_its_getter_is_not_followed() {
    let index = fte_index_of(
        "#pragma target fte\n.float arr[4];\nentity e;\nfloat r;\n\
         void f(int i) = { r = e.arr[i]; };\nvoid g() = { r = e.arr[1]; };\n",
    );
    let body = |name: &str| index.body(defs_named(&index, name)[0]).unwrap();
    assert!(!body("f").followed());
    assert!(body("g").followed());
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

// spec FTEF-19.16: an intrinsic is looked up as a name first, `random` among them, and `this`
// and `super` are errors outside a member function, `super` also in a class with no parent
#[test]
fn intrinsics_are_names_first_and_this_needs_a_class() {
    let index =
        fte_index_of("float() random = #7;\nvoid() f = { local float r; r = random(); };\n");
    assert_eq!(errors(&index), Vec::<Code>::new(), "{:?}", messages(&index));
    let random = defs_named(&index, "random")[0];
    assert_eq!(index.refs.iter().filter(|r| r.def == random).count(), 1);
    let undeclared = fte_index_of("void() f = { local float r; r = random(); };\n");
    assert_eq!(errors(&undeclared), Vec::<Code>::new());
    let outside = fte_index_of("void() f = { local entity e; e = this; e = super; };\n");
    assert_eq!(errors(&outside), [Code::E0310, Code::E0311]);
    let orphan =
        fte_index_of("class C { void() m; };\nvoid() C::m = { local entity e; e = super; };\n");
    assert_eq!(messages(&orphan), ["class C has no super"]);
    let child = fte_index_of(
        "class B { };\nclass C : B { void() m; };\n\
         void() C::m = { local entity e; e = super; };\n",
    );
    assert_eq!(errors(&child), Vec::<Code>::new(), "{:?}", messages(&child));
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

// spec FTEF-15.5: `wrap`, `weak` and `accumulate` definitions may be given again, `extern` has
// its body elsewhere, and a `var` function is a variable.
#[test]
fn redefinable_external_and_variable_functions() {
    let index = fte_index_of(
        "void() a = { };\n__wrap void() a = { prior(); };\n\
         __weak void() w = { };\nvoid() w = { };\n\
         __accumulate void() c = { };\n__accumulate void() c = { };\n\
         extern void() e;\nvar void() v;\n\
         void() user = { e(); v(); };\n",
    );
    assert_eq!(errors(&index), Vec::<Code>::new(), "{:?}", messages(&index));
    let v = defs_named(&index, "v")[0];
    assert_eq!(index.defs[v.index()].kind, DefKind::Global);
    let twice = fte_index_of("void() a = { };\nvoid() a = { };\n");
    assert_eq!(errors(&twice), [Code::E0216, Code::E0363]);
    // FTEF-19.57: a body after a wrap is one more body for the function.
    let after_wrap =
        fte_index_of("void() a = { };\n__wrap void() a = { prior(); };\nvoid() a = { };\n");
    assert_eq!(errors(&after_wrap), [Code::E0216, Code::E0363]);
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

// spec FTEF-12.6: `#pragma noref 1` marks the definitions after it, across files, until
// `#pragma noref 0`.
// spec FTEF-17.8: a `noref` definition may be initialised again with another value.
#[test]
fn noref_allows_reinitialisation() {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    let files = [
        (
            "ext.qc",
            "#pragma noref 1\nstring() info = #626;\n#pragma noref 0\nfloat() plain = #1;\n",
        ),
        ("mod.qc", "string() info = #0;\nfloat() plain = #2;\n"),
    ];
    for (index, (name, text)) in files.iter().enumerate() {
        db.set_file(
            FileId::new(index),
            PathBuf::from(name),
            text.as_bytes().to_vec(),
        );
    }
    let input = ModuleInput {
        prelude: Vec::new(),
        compiled: vec![FileId::new(0), FileId::new(1)],
        ..ModuleInput::default()
    };
    let analysis = db.analyze_module(&input);
    let codes: Vec<_> = analysis.diagnostics().map(|d| d.diagnostic.code).collect();
    assert_eq!(codes, [Code::E0363], "only the plain builtin is redeclared");
    let noref = fte_index_of("noref float x = 1;\nfloat x = 2;\n");
    assert_eq!(errors(&noref), Vec::<Code>::new());
}

// spec FTEF-4.1: a pointer declarator's type is a pointer to the declaration's type.
// spec FTEF-15.6: `struct { ... } a[4], *p;` declares variables of the struct.
#[test]
fn pointer_declarators_and_struct_variables() {
    let index =
        fte_index_of("struct seat_s { float x; } seats[4], *seat;\nvoid() f = { seat->x = 1; };\n");
    assert_eq!(errors(&index), Vec::<Code>::new(), "{:?}", messages(&index));
    let seat = defs_named(&index, "seat")[0];
    assert_eq!(
        index.defs[seat.index()].ty,
        Type::Pointer(std::rc::Rc::new(Type::Named("seat_s".into())))
    );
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

// spec FTEF-29.24: a store through a pointer of a narrow integer, a 64-bit value or a struct is
// followed, as a float's compound one is
#[test]
fn every_store_through_a_pointer_is_followed() {
    let index = fte_index_of(
        "#pragma target fte_5768\n__int8 *pc;\nfloat *pf;\n__int64 *pl; __int64 l;\n\
         typedef struct { float a; float b; } two_t; two_t *pt; two_t t2; int i;\n\
         void m() = { *pc = 1; };\nvoid f() = { *pf += 1; };\n\
         void w() = { pl[i] = l; };\nvoid s() = { *pt = t2; };\n",
    );
    let body = |name: &str| index.body(defs_named(&index, name)[0]).unwrap();
    for name in ["m", "f", "w", "s"] {
        assert!(body(name).followed(), "{name}");
    }
}
