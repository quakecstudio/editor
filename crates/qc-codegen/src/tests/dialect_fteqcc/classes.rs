// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-9 Classes: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-9.

use qc_progs::Op;
use qc_progs::opcode::Opcode;

use crate::ir::Name;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{CLASS_HEADER, field_offset, names_in, record_type};
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{body, compile_fteqcc, fte_progs, global, string};
use crate::{CompileError, Internal};

// spec FTEF-9.29: a scoped call, `super::m()`, calls the function `CLASS::NAME` a virtual
// member's body defines, not the field, also when it is written before the body it calls
#[test]
fn a_scoped_call_calls_the_virtual_members_function() {
    let source = |order: &str| {
        format!(
            "entity self;\nclass A {{ virtual void() V; }};\nclass B : A {{ virtual void() V; }};\n\
             {order}"
        )
    };
    for bodies in [
        "void A::V(void) { };\nvoid B::V(void) { super::V(); };\n",
        "void B::V(void) { super::V(); };\nvoid A::V(void) { };\n",
    ] {
        let index = Module::fteqcc(&source(bodies));
        let member = |class: &str| {
            index
                .definitions()
                .find(|(_, d)| {
                    d.name == "V"
                        && !d.generated
                        && d.member_of
                            .and_then(|c| index.def(c))
                            .is_some_and(|c| c.name == class)
                })
                .map(|(id, _)| id)
                .unwrap()
        };
        let function = index.virtual_function(member("A")).unwrap();
        let calls: Vec<_> = index
            .code(member("B"))
            .statements()
            .iter()
            .filter(|s| s.op == Op::Call0)
            .map(|s| s.a)
            .collect();
        assert_eq!(calls, [Some(Name::Def(function, 0))], "{bodies}");
    }
}

// spec FTEF-9.18: `super::m()` calls the parent's function `CLASS::NAME`, not its field
#[test]
fn a_super_call_calls_the_parent_s_function() {
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nentity self;\nentity() spawn = #14;\n\
         class P { float m_x; virtual void(void) R; };\nvoid P::R(void) { m_x = 1; };\n\
         class W : P { virtual void(void) R; };\nvoid W::R(void) { super::R(); };\n",
    )
    .unwrap();
    let call = body(&compiled.progs, "W::R")[0];
    assert_eq!(call.a, global(&compiled.progs, "P::R"));
}

// spec FTEF-9.25: a class's data member and virtual member function are entity fields the
// field table lists, a member given 0 is not, and a definition of a class type is written as an
// entity
#[test]
fn a_classes_fields_are_listed_and_its_objects_are_entities() {
    let progs = compile_fteqcc(
        "#pragma target fte\nentity self;\nentity() spawn = #14;\n\
         class base { float m; float z = 0; vector w; vector n = 0; virtual void() think;\n\
         virtual void() pure = 0; };\n\
         void() base::think = { m = m + z; w_x = m; n_x = m; };\n\
         base *bp;\ntypedef base *bptr;\nbptr tp;\n\
         void() f = { local base b; b = spawn(base); b.think(); bp = &b; };\n",
    )
    .unwrap()
    .progs;
    let fields: Vec<(String, u32)> = progs
        .field_defs
        .iter()
        .map(|d| (string(&progs, d.s_name), d.type_bits))
        .filter(|(name, _)| name.starts_with("base::"))
        .collect();
    let listed = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, ty)| *ty);
    assert_eq!(listed("base::__mm"), Some(2));
    assert_eq!(listed("base::__mw"), Some(3));
    assert_eq!(listed("base::__mw_x"), Some(2));
    assert_eq!(listed("base::__mthink"), Some(6));
    for given_0 in ["base::__mz", "base::__mn", "base::__mn_x", "base::__mpure"] {
        assert_eq!(listed(given_0), None, "{given_0}: {fields:?}");
    }
    assert_eq!(record_type(&progs, "b"), 4);
    assert_eq!(
        record_type(&progs, "bp"),
        7,
        "a pointer to a class is a pointer"
    );
    assert_eq!(record_type(&progs, "tp"), 7, "through a typedef too");
}

// spec FTEF-9.26: in a class's function a virtual method named bare, or through `self`, is
// called with `self` kept, stored to itself and restored; through the keyword `this` with
// nothing kept, until the function has read a member; a nonvirtual one is a plain call
#[test]
fn a_method_named_bare_keeps_and_restores_self() {
    let class = "class base { float m; virtual void() Init; nonvirtual void() Plain; \
                 virtual void() Run; };\nvoid base::Init(void) { m = 1; }\n\
                 void base::Plain(void) { m = 2; }\n";
    let of = |run: &str| {
        let progs = fte_progs(&format!(
            "{CLASS_HEADER}{class}void base::Run(void) {{ {run} }}\n"
        ));
        (names_in(&progs, "base::Run"), progs)
    };
    let kept = ["LOADF_FNC", "STORE_ENT", "STORE_ENT", "CALL0", "STORE_ENT"];
    let (bare, progs) = of("Init();");
    assert_eq!(bare, kept);
    let t = body(&progs, "base::Run");
    let this = global(&progs, "self");
    // `oself = self; self = self; ...; self = oself`.
    assert_eq!((t[1].a, t[2].a, t[2].b), (this, this, this));
    assert_eq!((t[4].a, t[4].b), (t[1].b, this));
    assert_eq!(of("self.Init();").0, kept);
    assert_eq!(of("this.Init();").0, ["LOADF_FNC", "CALL0"]);
    assert_eq!(of("Plain(); this.Plain();").0, ["CALL0", "CALL0"]);
    // After a member is read the name `this` is the alias it was read through.
    let after = of("x = m; this.Init();").0;
    assert_eq!(after[..1], ["LOADF_F"]);
    assert_eq!(after[1..], kept);
}

// spec FTEF-9.27: the function table stores each class's function fields from the root down
// in declaration order: a member a class below declares again by each class in turn, one
// declared twice twice; then each constructor is called, a virtual one too
#[test]
fn a_spawn_function_stores_each_classs_fields_in_turn() {
    let progs = fte_progs(&format!(
        "{CLASS_HEADER}class base {{ float m; virtual void() Init; virtual void() Respawn; \
         void() base; virtual void() Init; }};\nvoid base::Init(void) {{ m = 1; }}\n\
         void base::Respawn(void) {{ m = 2; }}\nvoid base::base(void) {{ m = 3; }}\n\
         class kid : base {{ float k; virtual void() Init; virtual void() Extra; \
         virtual void() kid; }};\nvoid kid::Init(void) {{ k = 1; }}\n\
         void kid::Extra(void) {{ k = 2; }}\nvoid kid::kid(void) {{ k = 3; }}\n"
    ));
    let stored = |name: &str| -> Vec<String> {
        body(&progs, name)
            .iter()
            .filter(|s| {
                s.op == u32::from(Opcode::StorepFnc.number())
                    || s.op == u32::from(Opcode::Call0.number())
            })
            .map(|s| {
                progs
                    .global_defs
                    .iter()
                    .find(|d| i64::from(d.ofs) == i64::from(s.a))
                    .map(|d| string(&progs, d.s_name))
                    .unwrap()
            })
            .collect()
    };
    assert_eq!(
        stored("spawnfunc_base"),
        ["base::Init", "base::Respawn", "base::Init", "base::base"]
    );
    assert_eq!(
        stored("spawnfunc_kid"),
        [
            "base::Init",
            "base::Respawn",
            "base::Init",
            "kid::Init",
            "kid::Extra",
            "kid::kid",
            "kid::kid",
            "base::base"
        ]
    );
    // Each override is stored to the field its parent's function was.
    let t = body(&progs, "spawnfunc_kid");
    assert_eq!(t[0].b, t[6].b);
}

// spec FTEF-9.27: a function member given 0 is stored in the table as it is
#[test]
fn a_function_member_given_null_is_stored_in_the_table() {
    let progs = fte_progs(&format!(
        "{CLASS_HEADER}class base {{ virtual void(void) changed = 0; virtual void() Run; }};\n\
         void base::Run(void) {{ if (changed) changed(); }}\n"
    ));
    assert_eq!(
        names_in(&progs, "spawnfunc_base"),
        ["FLDADDRESS", "STOREP_FNC", "FLDADDRESS", "STOREP_FNC"]
    );
}

// spec FTEF-9.28: a nonvirtual member read through an object is its function, with no load; a
// virtual one is loaded from the object
#[test]
fn a_nonvirtual_member_read_through_an_object_is_its_function() {
    let progs = fte_progs(&format!(
        "{CLASS_HEADER}entity e;\nclass base {{ nonvirtual void(void) Plain; \
         virtual void() Run; }};\nvoid base::Plain(void) {{ }}\nvoid base::Run(void) {{ }}\n\
         void() f = {{ base t = (base)e; void() fn = t.Plain; fn = t.Run; }};\n"
    ));
    assert_eq!(
        names_in(&progs, "f"),
        ["STORE_ENT", "STORE_FNC", "LOADF_FNC"]
    );
    assert_eq!(body(&progs, "f")[1].a, global(&progs, "base::Plain"));
}

const POOL_SOURCE: &str = "#pragma target fte\n\
    entity self; entity other; entity world; float time;\n\
    void end_sys_globals;\n\
    .float modelindex; .vector origin; .float health;\n\
    void end_sys_fields;\n\
    .float later;\n\
    class A { float a1; vector av; float a2; string as; float health; float arr[3];\n\
              virtual void() Think; void() A; };\n\
    class B : A { float b1; float a2; entity be; vector bv[2]; };\n\
    class C { float c1; float c2; float c3; int ci; };\n\
    .float last;\n\
    void() A::Think = { a1 = a2 + health + arr[1]; };\n\
    void() A::A = { };\n\
    void(A x, B y, C z) use = { x.a1 = y.b1 + z.c3; y.bv[1] = x.av; z.ci = 1; x.Think();\n\
                               self.last = self.later; };\n";

// spec FTEF-9.29: a member is held in its basic type's pool at the first word past its class's
// and the classes' above it, so classes apart share fields; the pools' fields follow every
// field the program declares, in the order the pools were made
#[test]
fn class_members_are_laid_into_shared_pools() {
    let p = fte_progs(POOL_SOURCE);
    let at = |name: &str| field_offset(&p, name);
    assert_eq!((at("later"), at("last")), (5, 6), "declared fields first");
    assert_eq!((at("A::__ma1"), at("A::__ma2")), (7, 8));
    assert_eq!(
        (at("C::__mc1"), at("C::__mc2"), at("C::__mc3")),
        (7, 8, 9),
        "a class apart shares the pool's words"
    );
    assert_eq!(at("B::__mb1"), 13, "after every float of the class above");
    assert_eq!((at("::float[0]"), at("::float[6]")), (7, 13));
    assert_eq!((at("A::__mas"), at("A::__mThink")), (32, 33));
    assert_eq!((at("B::__mbe"), at("C::__mci")), (34, 35));
    assert_eq!(p.entityfields, 36);
    // A member no body names is a field too.
    assert_eq!(at("C::__mc2"), 8);
}

// spec FTEF-9.29: a member a class above has is that member's field, with no definition of
// its own, and a member named as an entity field is that field, counted among its class's
// words
#[test]
fn a_member_above_or_an_entity_field_is_not_pooled() {
    let p = fte_progs(POOL_SOURCE);
    let at = |name: &str| field_offset(&p, name);
    assert_eq!(at("A::__mhealth"), at("health"));
    assert_eq!(
        global(&p, "A::__mhealth"),
        global(&p, "health"),
        "the entity field's own global"
    );
    assert_eq!(
        at("::float[2]"),
        9,
        "the pool's word the entity field counts for"
    );
    assert!(
        !p.field_defs
            .iter()
            .any(|d| string(&p, d.s_name) == "B::__ma2"),
        "the member above's field"
    );
}

// spec FTEF-9.29: an array member takes its elements' words in turn, and a pool's fields are
// its length times its element's words, a vector's counted twice over
// spec FTEF-31.33: an array of fields has a record for each element
#[test]
fn a_pool_of_vectors_takes_its_length_times_three() {
    let p = fte_progs(POOL_SOURCE);
    let at = |name: &str| field_offset(&p, name);
    assert_eq!(
        (at("A::__marr[0]"), at("A::__marr[1]"), at("A::__marr[2]")),
        (10, 11, 12)
    );
    assert_eq!((at("A::__mav"), at("A::__mav_y")), (14, 15));
    assert_eq!((at("B::__mbv[0]"), at("B::__mbv[1]")), (17, 20));
    assert_eq!((at("::vector[0]"), at("::vector[1]")), (14, 17));
    assert_eq!(
        at("A::__mas"),
        32,
        "eighteen fields for six words of vectors"
    );
}

// spec FTEF-9.29: a class is an entity and a pointer to one a pointer; an enum is its base
// type; each basic type has its pool, of its own element's words; a member that is itself a
// field is in the field pool; a member named as a vector entity field has the field's
// components
// spec FTEF-9.25: a member given 0 is no constant and has no field record
#[test]
fn each_basic_type_has_its_pool() {
    let p = fte_progs(
        "#pragma target fte\n\
         entity self; entity other; entity world; float time;\n\
         void end_sys_globals;\n\
         .float modelindex; .vector origin; .float health;\n\
         void end_sys_fields;\n\
         typedef enum { E_A, E_B } en_t;\n\
         class Z { };\n\
         class A { float f; en_t e; int i; unsigned int u; __double d; __int64 q; float *p;\n\
                   __variant v; Z z; string s; __double da[2]; vector origin; float f2 = 0;\n\
                   Z *zp; .float fld; };\n\
         class B : A { float f; int i2; };\n\
         void(A x, B y) use = { x.f = y.f; x.d = 1; x.q = 2; x.da[1] = 3; y.i2 = x.i; };\n",
    );
    let at = |name: &str| field_offset(&p, name);
    assert_eq!((at("A::__mf"), at("A::__me")), (5, 6));
    assert_eq!((at("A::__mi"), at("B::__mi2"), at("A::__mu")), (8, 9, 10));
    assert_eq!(
        (at("A::__md"), at("A::__mda[0]"), at("A::__mda[1]")),
        (11, 13, 15)
    );
    assert_eq!(
        at("A::__mq"),
        19,
        "the doubles' four words take eight fields"
    );
    assert_eq!((at("A::__mp"), at("A::__mzp")), (23, 24));
    assert_eq!(at("::pointer[1]"), 24, "a pointer to a class is a pointer");
    assert_eq!(at("A::__mv"), 25);
    assert_eq!(at("A::__mz"), at("::entity[0]"));
    assert_eq!(at("A::__mfld"), at("::field[0]"));
    assert_eq!(
        (
            at("A::__morigin"),
            at("A::__morigin_y"),
            at("A::__morigin_z")
        ),
        (at("origin"), at("origin_y"), at("origin_z"))
    );
    assert!(
        !p.field_defs
            .iter()
            .any(|d| string(&p, d.s_name) == "A::__mf2"),
        "a member given 0 has no field record"
    );
    assert!(global(&p, "A::__mf2") > 0);
}

// spec FTEF-9.29: a member of a type with no pool, a struct, is not laid out, and a member the
// model cannot size leaves no later member a place, whether or not a body names it
#[test]
fn a_member_with_no_pool_is_refused() {
    let class = |members: &str| {
        format!(
            "{CLASS_HEADER}struct S {{ float a; float b; }};\nconst float N = 4;\n\
             class A {{ float f; {members} }};\nvoid(A o) use = {{ o.f = 1; }};\n"
        )
    };
    assert!(compile_fteqcc(&class("float g;")).is_ok());
    let refused = compile_fteqcc(&class("S s;"));
    assert!(refused.is_err(), "{:?}", refused.map(drop));
    let refused = compile_fteqcc(&class("float sized[x]; float g;"));
    assert!(refused.is_err(), "{:?}", refused.map(drop));
}

// spec FTEF-9.30: a virtual member named with a class, `this` or `super` before it is its
// function, read as a value or called; named bare it is loaded from its field
#[test]
fn a_class_scoped_virtual_member_is_its_function() {
    let p = fte_progs(&format!(
        "{CLASS_HEADER}.void() think;\n\
         class T {{ virtual void() Tick; void() Set; }};\n\
         class U : T {{ virtual void() Tick; void() Up; }};\n\
         void() T::Tick = {{ x = 1; }};\nvoid() U::Tick = {{ x = 3; }};\n\
         void() T::Set = {{ think = T::Tick; think = this::Tick; think = Tick; }};\n\
         void() U::Up = {{ think = super::Tick; think = U::Tick; }};\n\
         void(T t, U u) use = {{ t.Set(); u.Up(); t.think = T::Tick; }};\n"
    ));
    let (base, derived) = (global(&p, "T::Tick"), global(&p, "U::Tick"));
    assert_eq!(
        names_in(&p, "T::Set"),
        ["STOREF_I", "STOREF_I", "LOADF_FNC", "STOREF_I"]
    );
    let set = body(&p, "T::Set");
    assert_eq!((set[0].c, set[1].c), (base, base));
    assert_eq!(set[2].b, global(&p, "T::__mTick"), "bare, its field");
    let up = body(&p, "U::Up");
    assert_eq!((up[0].c, up[1].c), (base, derived));
    let stored = body(&p, "use")
        .into_iter()
        .rfind(|s| s.op == u32::try_from(qc_progs::Op::StorefI.number()).unwrap())
        .unwrap();
    assert_eq!(stored.c, base);
}

// spec FTEF-9.29: a member of a type FTEQCC has no pool for, an accessor's, a truth value's or
// a narrow integer's, is refused where its class is declared
#[test]
fn a_member_of_a_type_with_no_pool_is_refused_at_its_class() {
    for member in ["_Bool b;", "__int8 c;", "__int16 s;"] {
        let source = format!(
            "{CLASS_HEADER}float before;\nclass A {{ float f; {member} }};\n\
             void(A a) use = {{ a.f = 1; }};\n"
        );
        let class = source.find("class A").unwrap();
        match compile_fteqcc(&source) {
            Err(CompileError::Internal {
                internal: Internal::Unsupported,
                span,
                ..
            }) => assert!(span.start >= class, "{member}: at {span:?}"),
            other => panic!("{member}: {:?}", other.map(drop)),
        }
    }
}

// spec FTEF-9.3: a class's member is a field of the entity, read, stored, updated and
// compared as an entity's; FTEF-9.2: a virtual member function is called through its field,
// a nonvirtual one as the global it is.
#[test]
fn class_members_lower() {
    let source = "class CW { float m_x; CW m_next; nonvirtual void() Draw = {}; \
         virtual void(float v) SetX = { m_x = v; }; };\n\
         CW w; float g;\n\
         void() t = { g = w.m_x; w.m_next = w; w.m_x += 2; if (!w) g = 1; \
         if (w == w.m_next) g = 2; w.Draw(); w.SetX(2); g = w.m_x + 1; \
         w = g ? w : w.m_next; };\n";
    let report = fteqcc_report(source.as_bytes());
    assert_eq!(report.lowered, 1, "{report:?}");
    // A method's function is no field to load, and one of a call's value is not covered.
    let source = "class CW { nonvirtual void() Draw = {}; };\n\
         CW() fc = #1; void(void() fn) take = #2;\n\
         void(CW w) t = { take(w.Draw); };\nvoid() u = { fc().Draw(); };\n";
    fteqcc_report(source.as_bytes());
}

// spec FTEF-9.26: a method called through an object other than `self` is called with the
// object as `self`, kept before the arguments are passed, an argument naming `self` the kept
// one, and restored after the call.
#[test]
fn method_calls_swap_self() {
    let source = "entity self; float g;\n\
         class C { float m_x; virtual string() Get; nonvirtual void() Draw = {}; \
         virtual void(float v, entity e) SetX; virtual float(float v) Get2; };\n\
         .float hp;\n\
         void(C c) t = { c.Get(); c.Draw(); c.SetX(2, self); g = c.Get2(c.m_x); \
         g = c.Get2(self.hp); };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 1, "{pragma}: {report:?}");
    }
}

// spec FTEF-9.23: `spawn(Class)` calls `spawn`, keeps `self`, sets it to the new entity, calls
// `spawnfunc_Class` and restores it; the new entity, copied out of `RETURN` first, is the value.
#[test]
fn class_spawns_lower() {
    let source = "entity self; entity() spawn = #14; void(entity a, entity b) f = {};\n\
         entity() h = { return self; };\n\
         class CW { float a; };\n\
         void() spawnfunc_CW = {};\n\
         void() t = { local entity e; e = spawn(CW); spawn(CW); f(spawn(CW), spawn(CW)); \
         f(h(), spawn(CW)); };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 4, "{pragma}: {report:?}");
    }
}
