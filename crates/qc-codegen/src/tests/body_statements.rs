// SPDX-License-Identifier: GPL-3.0-or-later

//! The statements a body is lowered to, by function: the order of its opcodes, the names its
//! operands are, and what it makes between them.

use std::ops::Deref;

use qc_progs::Op;
use qc_sema::ir::{Effect, Immediate, ImmediateKind, Name, StatementIndex, StringIndex};
use qc_sema::{Db, DefId, DefKind, FileId, ModuleIndex};
use qc_syntax::Dialect;

use crate::lower::{Body, Code};

/// A module of one file and the code each of its bodies is lowered to.
struct Module {
    index: ModuleIndex,
    code: Code,
}

impl Module {
    /// `source` as one file under `dialect`, unexpanded, so that offsets are the source's.
    fn of(source: &str, dialect: Dialect) -> Self {
        let mut db = Db::new();
        db.set_dialect(dialect);
        db.set_file_text(FileId::new(0), source.as_bytes().to_vec());
        let index = ModuleIndex::clone(&db.module_index(&[FileId::new(0)]));
        let code = Code::of(&index, dialect);
        Self { index, code }
    }

    /// `source` under id's `qcc`.
    fn vanilla(source: &str) -> Self {
        Self::of(source, Dialect::Vanilla)
    }

    /// `source` under FTEQCC.
    fn fteqcc(source: &str) -> Self {
        Self::of(source, Dialect::Fteqcc)
    }

    /// The first definition named `name`.
    fn id(&self, name: &str) -> DefId {
        self.index
            .definitions()
            .find(|(_, def)| def.name == name)
            .map(|(id, _)| id)
            .unwrap()
    }

    /// The lowered body of `function`.
    fn code(&self, function: DefId) -> &Body {
        self.code.body(function).unwrap()
    }

    /// Each local `body` declares, in order, with the index of the statement it is declared
    /// before.
    fn locals(&self, body: &Body) -> Vec<(u32, DefId)> {
        body.effects()
            .iter()
            .filter_map(|&(at, effect)| match effect {
                Effect::Make(Name::Def(id, 0))
                    if self.index.def(id).is_some_and(|d| d.kind == DefKind::Local) =>
                {
                    Some((at, id))
                }
                _ => None,
            })
            .collect()
    }
}

impl Deref for Module {
    type Target = ModuleIndex;

    fn deref(&self) -> &ModuleIndex {
        &self.index
    }
}

// QC-13.7: a body is its statements in order, its closing `DONE` included
#[test]
fn a_body_is_its_statements_in_order() {
    let source = "float a; vector v; void() t = { a = a + 1; v = v * a; a = !a; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    assert_eq!(
        index
            .code(t)
            .statements()
            .iter()
            .map(|statement| statement.op)
            .collect::<Vec<_>>(),
        [Op::AddF, Op::MulVf, Op::NotF, Op::Done]
    );
}

// spec QC-13.6, QC-13.7, QC-14.3, QC-14.4, QC-17.3, QC-17.7, QC-18.3, QC-18.4: a vanilla
// body is generated as `qcc` emits it: its `STATE` first, a field assignment's load turned to
// `ADDRESS` and stored through, a vector field's address keeping the two further words its
// load took, each argument stored with `STORE_V` as it is read, then `CALLn`, an `if`'s jumps,
// a `return` and the closing `DONE`
#[test]
fn a_vanilla_body_is_generated_as_qcc_emits_it() {
    let source = ".vector o; .float fl; entity e; float a; void(float x, vector y) f; \
        void() t = [1, t] { e.o = '1 2 3'; e.fl = a; a = e.fl + 2; f(a, e.o); \
        if (a) a = 1; else a = 2; return a; };";
    let index = Module::vanilla(source);
    let def = |name: &str| index.id(name);
    let body = &index.code(def("t"));
    let generated = body.statements();
    assert_eq!(
        generated.iter().map(|s| s.op).collect::<Vec<_>>(),
        [
            Op::State,
            Op::Address,
            Op::StorepV,
            Op::Address,
            Op::StorepF,
            Op::LoadF,
            Op::AddF,
            Op::StoreF,
            Op::StoreV,
            Op::LoadV,
            Op::StoreV,
            Op::Call2,
            Op::IfnotI,
            Op::StoreF,
            Op::Goto,
            Op::StoreF,
            Op::Return,
            Op::Done,
        ]
    );
    let a = Some(Name::Def(def("a"), 0));
    assert_eq!(generated[0].b, Some(Name::Def(def("t"), 0)));
    assert_eq!(
        (generated[1].a, generated[1].b, generated[1].c),
        (
            Some(Name::Def(def("e"), 0)),
            Some(Name::Def(def("o"), 0)),
            Some(Name::Made(1))
        )
    );
    assert_eq!(generated[2].b, Some(Name::Made(1)));
    assert!(body.effects().contains(&(2, Effect::Temp(2))));
    assert_eq!((generated[4].a, generated[4].b), (a, Some(Name::Made(3))));
    assert_eq!(
        (generated[6].a, generated[7].a, generated[7].b),
        (Some(Name::Made(5)), Some(Name::Made(6)), a)
    );
    assert_eq!(
        (generated[8].a, generated[8].b),
        (a, Some(Name::Parameter(0)))
    );
    assert_eq!(
        (generated[10].a, generated[10].b),
        (Some(Name::Made(9)), Some(Name::Parameter(1)))
    );
    assert_eq!(generated[11].a, Some(Name::Def(def("f"), 0)));
    assert_eq!(
        (generated[12].a, generated[12].b),
        (a, Some(Name::Jump(15)))
    );
    assert_eq!(generated[14].a, Some(Name::Jump(16)));
    assert_eq!(generated[16].a, a);
}

// spec QC-27.11, QC-11.10, QC-18.6: a vanilla body leaves an earlier field load as it is
// before a plain name's assignment, initialises a local once as a global is, and reads a call's
// value from the return global
#[test]
fn a_vanilla_body_keeps_qcc_quirks_it_follows() {
    let source = "entity e; .float fl; float a; float() g; \
        void() t = { e.fl; a = 2; };\
        void() u = { local float x = 1; a = x; };\
        void() w = { a = g() + g(); };";
    let index = Module::vanilla(source);
    let def = |name: &str| index.id(name);
    let t = &index.code(def("t"));
    assert_eq!(
        t.statements().iter().map(|s| s.op).collect::<Vec<_>>(),
        [
            qc_progs::Op::LoadF,
            qc_progs::Op::StoreF,
            qc_progs::Op::Done
        ]
    );
    let u = &index.code(def("u"));
    assert!(
        u.effects()
            .iter()
            .any(|(_, effect)| matches!(effect, Effect::Constant(_)))
    );
    let w = &index.code(def("w"));
    let add = w
        .statements()
        .iter()
        .find(|s| s.op == qc_progs::Op::AddF)
        .unwrap();
    assert_eq!((add.a, add.b), (Some(Name::Return), Some(Name::Return)));
}

// spec FTE-3.1, FTE-3.8: a switch is generated as FTEQCC lowers it on the vanilla opcodes: a
// `GOTO` to the tests past the body, the body, a `GOTO` past the tests, then each case tested
// in order, a value by `EQ_F` and `IF`, a 0 by `IFNOT` of the value, a range by `GE_F`, `LE_F`
// and `AND_F`, and a `GOTO` to `default:`
// spec FTE-3.2: control enters at the first case that matches, the tests in order, or at
// `default` when none does
#[test]
fn a_generated_body_holds_a_switch() {
    let source = "float a; void() t = { switch (a) { case 1: a = 2; break; case 0: a = 3; \
        case 4 .. 6: a = 5; default: a = 4; } };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let body = &index.code(t);
    let generated = body.statements();
    let jump = |at| Some(Name::Jump(at));
    assert_eq!(
        generated
            .iter()
            .map(|s| (
                s.op,
                s.a.filter(|a| matches!(a, Name::Jump(_))),
                s.b.filter(|b| matches!(b, Name::Jump(_)))
            ))
            .collect::<Vec<_>>(),
        [
            (Op::Goto, jump(7), None),
            (Op::StoreF, None, None),
            (Op::Goto, jump(15), None),
            (Op::StoreF, None, None),
            (Op::StoreF, None, None),
            (Op::StoreF, None, None),
            (Op::Goto, jump(15), None),
            (Op::EqF, None, None),
            (Op::IfI, None, jump(1)),
            (Op::IfnotI, None, jump(3)),
            (Op::GeF, None, None),
            (Op::LeF, None, None),
            (Op::AndF, None, None),
            (Op::IfI, None, jump(4)),
            (Op::Goto, jump(5), None),
            (Op::Done, None, None),
        ]
    );
    let a = Some(Name::Def(index.id("a"), 0));
    assert_eq!((generated[8].a, generated[9].a), (Some(Name::Made(7)), a));
    assert_eq!(generated[13].a, Some(Name::Made(12)));
}

// spec FTE-6.4, FTE-18.13: a store to a field of a call's entity takes the field's `ADDRESS` of
// the return global after the value; when the value is another call, the entity is copied out
// of the return global first and the `ADDRESS` reads the copy
#[test]
fn a_generated_body_stores_through_a_calls_entity() {
    let source = "entity() f; float() g; .float fl; void() t = { f().fl = 2; f().fl = g(); };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let body = &index.code(def("t"));
    let fl = Some(Name::Def(def("fl"), 0));
    assert_eq!(
        body.statements()
            .iter()
            .map(|s| (s.op, s.a, s.b))
            .collect::<Vec<_>>(),
        [
            (Op::Call0, Some(Name::Def(def("f"), 0)), None),
            (Op::Address, Some(Name::Return), fl),
            (
                Op::StorepF,
                Some(Name::Immediate(Immediate {
                    kind: ImmediateKind::Float,
                    words: [2.0_f32.to_bits(), 0, 0],
                })),
                Some(Name::Made(1))
            ),
            (Op::Call0, Some(Name::Def(def("f"), 0)), None),
            (Op::StoreF, Some(Name::Return), Some(Name::Made(4))),
            (Op::Call0, Some(Name::Def(def("g"), 0)), None),
            (Op::Address, Some(Name::Made(4)), fl),
            (Op::StorepF, Some(Name::Return), Some(Name::Made(6))),
            (Op::Done, None, None),
        ]
    );
}

// QC-14.4, QC-14.5, FTEF-34.16: the generated body holds its jumps: an `if`'s `IFNOT`, an
// `IF` where the test was `!x` of a float, a `while`'s test and `GOTO` back, a `return`'s
// `RETURN`
#[test]
fn a_generated_body_holds_its_jumps() {
    let source =
        "float a; void() t = { if (a) a = 1; if (!a) a = 2; while (a) a = a - 1; return; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    assert_eq!(
        index
            .code(t)
            .statements()
            .iter()
            .map(|statement| statement.op)
            .collect::<Vec<_>>(),
        [
            Op::IfnotI,
            Op::StoreF,
            Op::IfI,
            Op::StoreF,
            Op::IfnotI,
            Op::SubF,
            Op::Goto,
            Op::Return,
            Op::Done,
        ]
    );
}

// QC-14.4, QC-14.5: each jump names its target, the generated statement it goes to, and a
// conditional jump its condition: an `if`'s `IFNOT` past its arm, a `while`'s test to its end,
// `break` to the loop's end, `continue` and the loop's `GOTO` back to its test
#[test]
fn a_generated_body_names_its_jumps() {
    let source = "float a; void() t = { if (a) a = 1; while (a) { if (a) break; continue; } };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let a = Some(Name::Def(def("a"), 0));
    let jumps: Vec<_> = index
        .code(def("t"))
        .statements()
        .iter()
        .map(|statement| (statement.op, statement.a, statement.b))
        .filter(|(op, _, _)| matches!(op, Op::IfnotI | Op::Goto))
        .collect();
    let to = |at| Some(Name::Jump(at));
    assert_eq!(
        jumps,
        [
            (Op::IfnotI, a, to(2)),
            (Op::IfnotI, a, to(7)),
            (Op::IfnotI, a, to(5)),
            (Op::Goto, to(7), None),
            (Op::Goto, to(2), None),
            (Op::Goto, to(2), None),
        ]
    );
}

// FTE-18.13, FTEF-29.13: a call's value a later call copied out of the return global is
// named by its copy where an argument store reads it; a postfix's value and its step read the
// copy of the old value, and an element at a constant index is stored to its own word
#[test]
fn a_generated_body_names_copies_of_values() {
    let source = "float(float x) f; float(float a, float b) g; float k; float r[3]; \
        void() t = { k = g(f(1), f(2)); k = (k--) > 0; r[2] = k; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let generated = index.code(def("t")).statements();
    let made = |at: usize| u32::try_from(at).ok().map(Name::Made);
    let copy = generated
        .iter()
        .position(|s| s.op == Op::StoreF && s.a == Some(Name::Return))
        .unwrap();
    assert_eq!(generated[copy].b, made(copy));
    let first = generated
        .iter()
        .position(|s| s.b == Some(Name::Parameter(0)) && s.a == made(copy));
    assert!(first.is_some(), "the copy is stored to g's first parameter");
    let old = generated
        .iter()
        .position(|s| s.op == Op::StoreF && s.a == Some(Name::Def(def("k"), 0)))
        .unwrap();
    assert_eq!(generated[old].b, made(old));
    let step = &generated[old.wrapping_add(1)];
    assert_eq!((step.op, step.a), (Op::AddF, made(old)));
    let test = generated.iter().find(|s| s.op == Op::GtF).unwrap();
    assert_eq!(test.a, made(old));
    let element = generated.iter().rev().find(|s| s.op == Op::StoreF).unwrap();
    assert_eq!(element.b, Some(Name::Def(def("r"), 2)));
}

// FTEF-19.78: an update of an element at a variable index reads it by `ArrayGet`, the index
// stored to its parameter and held for the store, and stores it by `ArraySet`: the index and
// the value to its parameters, then `CALL2`; a plain read folds the index into the parameter
#[test]
fn a_generated_body_updates_an_element_by_its_array_functions() {
    let source = "float i, k; float arr[4]; void() t = { arr[i * 2] -= 1; k = arr[i * 3]; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let generated = index.code(t).statements();
    let ops: Vec<_> = generated.iter().map(|s| s.op).collect();
    assert_eq!(
        ops,
        [
            Op::MulF,
            Op::StoreF,
            Op::Call1,
            Op::SubF,
            Op::StoreF,
            Op::StoreF,
            Op::Call2,
            Op::MulF,
            Op::Call1,
            Op::StoreF,
            Op::Done,
        ]
    );
    let made = |at: u32| Some(Name::Made(at));
    let parameter = |slot| Some(Name::Parameter(slot));
    assert_eq!((generated[1].a, generated[1].b), (made(0), parameter(0)));
    assert_eq!((generated[4].a, generated[4].b), (made(0), parameter(0)));
    assert_eq!((generated[5].a, generated[5].b), (made(3), parameter(1)));
    assert_eq!(generated[7].c, parameter(0));
    let arr = index.id("arr");
    assert_eq!(generated[2].a, Some(Name::ArrayGet(arr)));
    assert_eq!(generated[6].a, Some(Name::ArraySet(arr)));
}

// FTE-18.6: a variadic function's body starts, before its `STATE`, with `STORE_V` of each of
// the 24 parameter slots after its named ones to the element of its `__va_list`
#[test]
fn a_generated_variadic_body_starts_with_its_va_list() {
    let source = "void() n; void(float a, ...) t = [1, n] { };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let generated = index.code(t).statements();
    let stores: Vec<_> = generated
        .iter()
        .take_while(|s| s.op == Op::StoreV)
        .map(|s| (s.a, s.b))
        .collect();
    assert_eq!(stores.len(), 24);
    assert_eq!(
        stores.first(),
        Some(&(Some(Name::Parameter(1)), Some(Name::VaList(0))))
    );
    assert_eq!(
        stores.last(),
        Some(&(Some(Name::Parameter(24)), Some(Name::VaList(69))))
    );
    assert_eq!(generated[24].op, Op::State);
}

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

// FTE-18.7: a parameter after the arguments that takes its default is stored its default
// before the call, which counts it
#[test]
fn a_generated_call_stores_its_defaults() {
    let source = "float(float a, string b = \"x\") f; void() t = { f(1); };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let statements: Vec<_> = index
        .code(t)
        .statements()
        .iter()
        .map(|s| (s.op, s.a, s.b))
        .collect();
    assert_eq!(
        statements[1],
        (Op::StoreF, Some(Name::Default(1)), Some(Name::Parameter(1)))
    );
    assert_eq!(statements[2].0, Op::Call2);
}

// FTEF-30.21: under `ifvector` a vector's test is `NOT_V` then the other jump: `if (v)`'s
// `IFNOT` an `IF` of `!v`, and `if (!v)`'s `IF` an `IFNOT` of it
#[test]
fn a_generated_vector_test_flips_its_jump() {
    let source = "#pragma flag enable ifvector\nvector v; float k; \
        void() t = { if (v) k = 1; if (!v) k = 2; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let ops: Vec<_> = index.code(t).statements().iter().map(|s| s.op).collect();
    assert_eq!(
        ops,
        [
            Op::NotV,
            Op::IfI,
            Op::StoreF,
            Op::NotV,
            Op::IfnotI,
            Op::StoreF,
            Op::Done
        ]
    );
}

// FTE-6.4, FTEF-29.5: a postfix on a field stores the stepped value through the field's
// `ADDRESS` by `STOREP_F`, as an assignment does
#[test]
fn a_generated_postfix_on_a_field_stores_through_its_address() {
    let source = "entity self; .float f; void() t = { self.f--; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let statements: Vec<_> = index
        .code(t)
        .statements()
        .iter()
        .map(|s| (s.op, s.a, s.b))
        .collect();
    let made = |at| Some(Name::Made(at));
    assert_eq!(statements[2].0, Op::Address);
    assert_eq!(statements[3], (Op::StorepF, made(1), made(2)));
}

// FTEF-6, FTEF-19.78: a member of a struct array's element at an index no constant is read
// at the element's index plus the member's word, by `OP_ADD_F` of a float index
#[test]
fn a_generated_struct_element_member_adds_its_word_to_the_index() {
    let source = "struct { float a; float b; } arr[4]; float i, k; void() t = { k = arr[i].b; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let generated = index.code(t).statements();
    let one = Some(Name::Immediate(Immediate {
        kind: ImmediateKind::Float,
        words: [1.0_f32.to_bits(), 0, 0],
    }));
    let add = generated.iter().position(|s| s.op == Op::AddF).unwrap();
    assert_eq!(generated[add].b, one);
    assert_eq!(generated[add.wrapping_add(1)].op, Op::Call1);
}

// spec QC-27.19: each generated statement is recorded at the source statement the compiler was
// reading, the body's `DONE` at the last one, and a state header before any at none (the
// function's name)
#[test]
fn a_generated_body_records_each_statements_origin() {
    let source = "float k; void() n; void() t = [1, n] { k = 1;\n  k = k * 2; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let body = &index.code(t);
    let first = source.find("k = 1").unwrap();
    let second = source.find("k = k * 2").unwrap();
    let origins: Vec<_> = (0_u32..)
        .take(body.statements().len())
        .map(|i| body.origin(StatementIndex::new(i)))
        .collect();
    assert_eq!(origins, [None, Some(first), Some(second), Some(second)]);
}

// FTE-18.10: a bare `return` of a function that returns a value returns the `ret*` local,
// which the body returns once more before its `DONE`; the body's locals are listed where they
// are declared, and each statement says which operands it uses and how many words it makes
#[test]
fn a_generated_body_lists_its_locals_and_returns_its_ret_local() {
    let source =
        "float k; float() t = { local float a; a = k * 2; if (a) return; local vector v; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let body = &index.code(def("t"));
    let generated = body.statements();
    let ops: Vec<_> = generated.iter().map(|s| (s.op, s.a)).collect();
    let ret = Some(Name::RetLocal);
    assert_eq!(
        &ops[2..],
        [(Op::Return, ret), (Op::Return, ret), (Op::Done, None)]
    );
    let locals: Vec<_> = index.locals(body).iter().map(|&(at, _)| at).collect();
    assert_eq!(locals, [0, 3]);
    assert_eq!(generated[0].uses(), [true, true, true]);
    assert_eq!(
        generated[0].made_words(StatementIndex::new(0)),
        None,
        "the product folds into a"
    );
    assert_eq!(generated[1].uses(), [true, true, false]);
    assert_eq!(generated[2].uses(), [false; 3]);
}

// FTEF-34.16, FTEF-30.3: a ternary's test of `!x` drops the `NOT` and jumps by `IF`, as a
// statement's test does
#[test]
fn a_generated_ternary_test_drops_a_not() {
    let source = "float a, b, k; void() t = { k = (!a) ? b : 2; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let ops: Vec<_> = index.code(t).statements().iter().map(|s| s.op).collect();
    assert_eq!(
        ops,
        [
            Op::IfI,
            Op::StoreF,
            Op::Goto,
            Op::StoreF,
            Op::StoreF,
            Op::Done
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

// FTE-18.13: an assignment of a call's value whose value is read is still the call's value
// in the return global, which a jump copies before it tests the copy
#[test]
fn a_generated_assignment_of_a_call_stays_its_value() {
    let source = "string() f; string s; void() t = { while ((s = f())) s = \"\"; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let statements: Vec<_> = index
        .code(t)
        .statements()
        .iter()
        .map(|s| (s.op, s.a, s.b))
        .collect();
    assert_eq!(
        statements[2],
        (Op::StoreF, Some(Name::Return), Some(Name::Made(2)))
    );
    assert_eq!(statements[3].0, Op::IfnotI);
    assert_eq!(statements[3].1, Some(Name::Made(2)));
}

// FTEF-26.12: an operand the model knows only as opaque decides no folding, and its statement
// is generated: a store of a global array's element at a constant index
#[test]
fn a_generated_store_of_an_opaque_value_is_a_statement() {
    let source = "string face; string fb[2] = {\"a\", \"b\"}; void() t = { face = fb[1]; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let generated = index.code(def("t")).statements();
    assert_eq!(generated[0].op, Op::StoreS);
    assert_eq!(generated[0].a, Some(Name::Def(def("fb"), 1)));
}

// FTEF-31.4, FTEF-31.3: `&e.f` is `ADDRESS` of the entity and the field, into which a store
// to a pointer folds, and `*p = v` is `STOREP_*` of the value through the pointer
#[test]
fn a_generated_body_takes_a_fields_address_and_stores_through_it() {
    let source = "entity world; .float sounds; float *cd; float k; \
        void() t = { cd = &world.sounds; *cd = k; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let statements: Vec<_> = index
        .code(def("t"))
        .statements()
        .iter()
        .map(|s| (s.op, s.a, s.b, s.c))
        .collect();
    let named = |name| Some(Name::Def(def(name), 0));
    assert_eq!(
        statements[..2],
        [
            (Op::Address, named("world"), named("sounds"), named("cd")),
            (Op::StorepF, named("k"), named("cd"), None),
        ]
    );
}

// FTEF-29.13: a compound assignment's and a postfix's store to a definition, a constant-index
// element's too, folds into the statement that made the value
#[test]
fn a_generated_update_folds_into_its_definition() {
    let source = "float k; float arr[3]; void() t = { k += 2; k++; arr[1]--; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let statements: Vec<_> = index
        .code(def("t"))
        .statements()
        .iter()
        .map(|s| (s.op, s.c))
        .collect();
    let k = Some(Name::Def(def("k"), 0));
    assert_eq!(
        statements,
        [
            (Op::AddF, k),
            (Op::AddF, k),
            (Op::AddF, Some(Name::Def(def("arr"), 1))),
            (Op::Done, None),
        ]
    );
}

// FTEF-34.4, FTEF-29.13: a local a `for`'s initialiser clause declares is stored its value
// before the loop's test
#[test]
fn a_generated_for_stores_the_local_its_clause_declares() {
    let source = "float k; void() t = { for (float i = 0; i < k; i++) k = 1; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let body = &index.code(def("t"));
    let first = &body.statements()[0];
    assert_eq!(first.op, Op::StoreF);
    let i = index.locals(body).first().map(|&(_, id)| Name::Def(id, 0));
    assert_eq!(first.b, i);
    assert_eq!(body.statements()[1].op, Op::LtF);
}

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

// FTE-19.8, FTEF-27.27: an int converted to a float by the program's itof is the helper's
// call of the value, which the assignment then stores from the return global
#[test]
fn a_generated_conversion_calls_its_helper() {
    let source = "float(__int i) itof = #0; float b; void(__int x) t = { b = x; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let statements: Vec<_> = index
        .code(def("t"))
        .statements()
        .iter()
        .map(|s| (s.op, s.a, s.b))
        .collect();
    assert_eq!(
        statements[..3],
        [
            (
                Op::StoreF,
                Some(Name::Def(def("x"), 0)),
                Some(Name::Parameter(0))
            ),
            (Op::Call1, Some(Name::Def(def("itof"), 0)), None),
            (Op::StoreF, Some(Name::Return), Some(Name::Def(def("b"), 0))),
        ]
    );
}

// FTEF-15.11: a `__wrap` body's `prior` is the function it wraps, called with the wrapper's
// own type
#[test]
fn a_generated_wrap_calls_its_prior() {
    let source = "void(string m) objerror = #11; \
        __wrap void(string msg) objerror = { prior(msg); };";
    let index = Module::fteqcc(source);
    let objerror = index.id("objerror");
    let statements: Vec<_> = index
        .code(objerror)
        .statements()
        .iter()
        .map(|s| (s.op, s.a))
        .collect();
    assert_eq!(statements[1], (Op::Call1, Some(Name::Prior)));
}

// spec FTE-15.8: an integer constant initialised by a number holds the integer, so read as a
// float it folds to the number, not to its float's bits read as an integer
#[test]
fn an_integer_constant_folds_to_its_number() {
    let source = "const __uint32 U = 3; const int I = -2; float g; void() t = { g = U; g = I; };";
    let index = Module::fteqcc(source);
    let t = index.id("t");
    let float = |value: f32| {
        Some(Name::Immediate(Immediate {
            kind: ImmediateKind::Float,
            words: [value.to_bits(), 0, 0],
        }))
    };
    let stored: Vec<_> = index.code(t).statements()[..2]
        .iter()
        .map(|s| s.a)
        .collect();
    assert_eq!(stored, [float(3.0), float(-2.0)]);
}

// FTE-19.4, FTEF-29.13: `++x` folds its store into the step. FTEF-3.6: an integer literal
// such as `0i` is named by its own constant, which the one table of constants shares with a
// float of its bits
#[test]
fn a_generated_prefix_folds_and_an_integer_literal_names_its_constant() {
    let source = "float a; var void() g; void() t = { ++a; g = 0i; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let generated = index.code(def("t")).statements();
    assert_eq!(
        (generated[0].op, generated[0].c),
        (Op::AddF, Some(Name::Def(def("a"), 0)))
    );
    let zero = Name::Immediate(Immediate {
        kind: ImmediateKind::Integer,
        words: [0, 0, 0],
    });
    assert_eq!(generated[1].a, Some(zero));
}

// FTEF-30.3: `c ? a : b` tests `c` by an `IFNOT` to the last arm, past the first arm's store and
// the `GOTO` to the end; both arms store to the first arm's temporary, the ternary's value
#[test]
fn a_generated_body_names_a_ternary() {
    let source = "float a, b, k; void() t = { k = a ? b : a * b; };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let named = |name| Some(Name::Def(def(name), 0));
    let statements: Vec<_> = index
        .code(def("t"))
        .statements()
        .iter()
        .map(|s| (s.op, s.a, s.b, s.c))
        .collect();
    let made = Some(Name::Made(1));
    assert_eq!(
        statements,
        [
            (Op::IfnotI, named("a"), Some(Name::Jump(3)), None),
            (Op::StoreF, named("b"), made, None),
            (Op::Goto, Some(Name::Jump(4)), None, None),
            (Op::MulF, named("a"), named("b"), made),
            (Op::StoreF, made, named("k"), None),
            (Op::Done, None, None, None),
        ]
    );
}

// QC-13.6, FTEF-29.13: the generated body names STATE's think function, a local's initialiser
// store the local, a string literal argument its bytes, and `random`'s call its builtin, its scaling
// `low + (high - low) * value` reading the return global, the store folding into its last step
#[test]
fn a_generated_body_names_states_locals_strings_and_random() {
    let source = "float() random; void(string s) print; void() n; float h; \
        void() t = [1, n] { float l = 0; print(\"\\xff\"); l = random(2, h); };";
    let index = Module::fteqcc(source);
    let def = |name: &str| index.id(name);
    let body = &index.code(def("t"));
    let generated = body.statements();
    let named = |name| Some(Name::Def(def(name), 0));
    let at = |op| generated.iter().position(|s| s.op == op).unwrap();
    let state = &generated[at(Op::State)];
    assert_eq!(state.b, named("n"));
    let local = &generated[at(Op::StoreF)];
    assert_eq!(local.b, named("l"));
    let string = &generated[at(Op::Call1).wrapping_sub(1)];
    let Some(Name::String(index)) = string.a else {
        panic!("the string is unnamed: {string:?}");
    };
    assert_eq!(body.string(index), Some(&b"\xff"[..]));
    assert_eq!(
        body.string(StringIndex::new(index.get().wrapping_add(9))),
        None
    );
    let call = at(Op::Call0);
    assert_eq!(generated[call].a, named("random"));
    let made = |offset: usize| {
        u32::try_from(call.wrapping_add(offset))
            .ok()
            .map(Name::Made)
    };
    let scaling: Vec<_> = generated[call.wrapping_add(1)..call.wrapping_add(4)]
        .iter()
        .map(|s| (s.op, s.a, s.c))
        .collect();
    assert_eq!(
        scaling,
        [
            (Op::SubF, named("h"), made(1)),
            (Op::MulF, Some(Name::Return), made(2)),
            (Op::AddF, made(2), named("l")),
        ]
    );
}

// spec FTE-3.6: the effects of a dropped branch, a `for` loop's bounds among its statements'
// own, are all made before the statement after it, in the order of the statements they came
// before
#[test]
fn a_dropped_branchs_effects_keep_their_order() {
    let index = Module::fteqcc(
        "float arr[4]; float d, g;\n\
         void() t = { if (0) { for (d = 0; d < 3; d++) { g = g * 2 + d; } arr[d & 3] = d; } \
         g = 1; };\n",
    );
    let t = index.code(index.id("t"));
    let effects = t.effects();
    assert!(
        effects.windows(2).all(|w| w[0].0 <= w[1].0),
        "in position order: {effects:?}"
    );
    let at = |found: &dyn Fn(&Effect) -> bool| effects.iter().position(|(_, e)| found(e)).unwrap();
    let begin = at(&|e| *e == Effect::ForBegin);
    let end = at(&|e| *e == Effect::ForEnd);
    let temp = at(&|e| matches!(e, Effect::Temp(_)));
    let setter = at(&|e| matches!(e, Effect::Make(Name::ArraySet(_))));
    assert!(begin < temp && temp < end && end < setter, "{effects:?}");
    assert_eq!(
        t.statements().first().map(|s| s.op),
        Some(Op::StoreF),
        "the branch is dropped"
    );
}

// spec FTE-3.6: a `case` label at or before the statement a dropped `if` rewinds to is kept,
// whether its first statement is the `if` (DIFF-14.10) or a comparison before it
#[test]
fn a_dropped_ifs_case_keeps_its_label() {
    let index = Module::fteqcc(
        "float d, g; vector a, b;\n\
         void() t = { switch (d) { case 1: g = 1; break; case 2: if (0) { g = 3; } g = 2; \
         break; } };\n\
         void() u = { switch (d) { case 1: g = 1; break; case 2: if ((a == b) && 0) { g = 3; } \
         g = 2; break; } };\n",
    );
    for name in ["t", "u"] {
        let tests = index
            .code(index.id(name))
            .statements()
            .iter()
            .filter(|s| s.op == Op::EqF)
            .count();
        assert_eq!(tests, 2, "{name}: a test for each case");
    }
}

// spec FTEF-34.16: an `IFNOT` of a `NOT` drops the `NOT`, whose temporary is still taken
#[test]
fn a_dropped_not_still_takes_its_temporary() {
    let index = Module::fteqcc("float d, g;\nvoid() t = { if (!d) g = 1; };\n");
    let t = index.code(index.id("t"));
    assert_eq!(t.statements().first().map(|s| s.op), Some(Op::IfI));
    assert!(
        t.effects().contains(&(0, Effect::Temp(1))),
        "{:?}",
        t.effects()
    );
}

// spec FTEF-27.12: `1i * f` is emulated as the float multiply, which gives `f` back: an
// element the setter stores is stored from the `?:` value itself
#[test]
fn an_emulation_that_gives_its_operand_back_is_that_value() {
    let index = Module::fteqcc(
        "enum { EN_A };\nfloat arr[4]; float d, g;\n\
         void() t = { arr[d & 3] = ((495 || EN_A) * (g ? 3 : d)); };\n",
    );
    let t = index.code(index.id("t"));
    let generated = t.statements();
    let arm = generated
        .iter()
        .find(|s| s.op == Op::StoreF && matches!(s.b, Some(Name::Made(_))))
        .and_then(|s| s.b);
    let stored = generated
        .iter()
        .find(|s| s.b == Some(Name::Parameter(1)))
        .and_then(|s| s.a);
    assert!(arm.is_some());
    assert_eq!(stored, arm, "{generated:?}");
}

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
