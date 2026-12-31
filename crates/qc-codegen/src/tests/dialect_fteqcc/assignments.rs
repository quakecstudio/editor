// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-29 Assignments: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-29.

use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{AddF, BitAnd, Call2, DivF, Done, MulF, StoreF};
use qc_progs::{Op, Statement};

use crate::ir::Name;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{names_of, numbers, opcodes, ops, ops_of};
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{
    body, compile_fteqcc, fte_progs, global, immediate, immediate_int, st, string, words,
};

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

// spec FTEF-29.16: a null stored to a vector field or global is the three-word constant
// '0 0 0', not the null's own word with the two after it
#[test]
fn a_null_stored_to_a_vector_is_the_zero_vector() {
    let p = fte_progs(
        "float FALSE = 0; float TRUE = 1; vector v; .vector vel; entity e;\n\
         void() t = { v = 0; e.vel = FALSE; e.vel = e.vel = 0; };\n",
    );
    let t = body(&p, "t");
    let zero = |a: i32| {
        let words: Vec<u32> = (0..3)
            .map(|i| p.globals[usize::try_from(a + i).unwrap()].bits())
            .collect();
        assert_eq!(words, [0, 0, 0], "a three-word zero at {a}");
        assert_ne!(a, global(&p, "FALSE"), "not the null's own word");
        let def = p
            .global_defs
            .iter()
            .find(|d| i32::try_from(d.ofs) == Ok(a))
            .unwrap();
        assert_eq!(def.def_type().number(), 3, "a vector definition at {a}");
    };
    assert_eq!(t[0].op, u32::from(Opcode::StoreV.number()));
    assert_eq!(t[0].b, global(&p, "v"));
    zero(t[0].a);
    assert_eq!(t[1].op, u32::from(Opcode::Address.number()));
    assert_eq!(t[2].op, u32::from(Opcode::StorepV.number()));
    zero(t[2].a);
    // The chained store's inner value is the vector stored, so the outer store reads it too.
    assert_eq!(t[4].op, u32::from(Opcode::StorepV.number()));
    assert_eq!(t[6].op, u32::from(Opcode::StorepV.number()));
    zero(t[4].a);
    zero(t[6].a);
}

// spec FTEF-29.13: a postfix whose value is read copies the old value to a temporary first
// spec FTEF-27.9: on a target without `OP_STORE_P` the copy of a pointer is `OP_STORE_F`, and
// the step adds to the copy, as FTEQCC writes it
#[test]
fn a_pointers_postfix_copies_by_its_replaced_store() {
    let p = compile_fteqcc(
        "#pragma target qss\nfloat *p; float *q;\nvoid(float *x) g = #2;\n\
         void() t1 = { g(p++); };\nvoid() t2 = { q = p--; };\n",
    )
    .unwrap()
    .progs;
    let g = |name| global(&p, name);
    let op = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    for (function, step) in [("t1", 4), ("t2", -4)] {
        let t = body(&p, function);
        let copy = t[0].b;
        assert_eq!((t[0].op, t[0].a), (op(qc_progs::Op::StoreF), g("p")));
        assert_eq!(
            (t[1].op, t[1].a, t[1].b, t[1].c),
            (
                op(qc_progs::Op::AddI),
                copy,
                immediate_int(&p, step),
                g("p")
            )
        );
    }
    let t2 = body(&p, "t2");
    assert_eq!(
        (t2[2].op, t2[2].a, t2[2].b),
        (op(qc_progs::Op::StoreF), t2[0].b, g("q"))
    );
}

// spec FTEF-29.2: a null stored to a function, a global's or an entity's field, is stored by
// the target's type, its word 0
#[test]
fn a_null_is_stored_by_the_targets_type() {
    let p = fte_progs(
        "entity self;\n.void() touch;\nvar void() g;\nvoid() t = { g = __NULL__; self.touch = __NULL__; };\n",
    );
    let t = body(&p, "t");
    let null = t[0].a;
    assert_eq!(words(&p, null, 1), [0]);
    assert_eq!(t[0], st(Opcode::StoreFnc, null, global(&p, "g"), 0));
    assert_eq!(t[1].op, u32::from(Opcode::Address.number()));
    assert_eq!(t[2], st(Opcode::StorepFnc, null, t[1].c, 0));
}

// spec FTEF-29.14: `arr[d]++` reads the element by the getter, adds 1 to its value and stores
// the sum by the setter, the getter's record before the setter's
#[test]
fn an_element_incremented_by_a_value_index_is_read_then_stored() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat arr[4]; float d;\nvoid() t = { arr[d]++; };\n",
    );
    let (d, get, set) = (
        global(&p, "d"),
        global(&p, "ArrayGet*arr"),
        global(&p, "ArraySet*arr"),
    );
    let t = body(&p, "t");
    let sum = t[2].c;
    assert_eq!(
        t,
        [
            st(StoreF, d, 4, 0),
            st(Opcode::Call1, get, 0, 0),
            st(AddF, 1, immediate(&p, 1.0), sum),
            st(StoreF, d, 4, 0),
            st(StoreF, sum, 7, 0),
            st(Call2, set, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
    let names: Vec<String> = p.functions.iter().map(|f| string(&p, f.s_name)).collect();
    let getter = names.iter().position(|n| n == "ArrayGet*arr").unwrap();
    assert_eq!(names[getter + 1], "ArraySet*arr");
}

// spec FTEF-29.14: `arr[i] += e` with an index that is a temporary evaluates `e` first, then
// reads the element by the getter with the index stored to the parameter (not folded into the
// statement that made it, since the setter stores it again), adds and stores by the setter
#[test]
fn an_element_at_a_computed_index_is_read_after_the_value_and_the_index_stored_twice() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat arr[4]; float d, e;\nvoid() t = { arr[d & 3] += e * 2; };\n",
    );
    let (d, e, get, set) = (
        global(&p, "d"),
        global(&p, "e"),
        global(&p, "ArrayGet*arr"),
        global(&p, "ArraySet*arr"),
    );
    let t = body(&p, "t");
    let (index, product, sum) = (t[0].c, t[1].c, t[4].c);
    assert_eq!(
        t,
        [
            st(BitAnd, d, immediate(&p, 3.0), index),
            st(MulF, e, immediate(&p, 2.0), product),
            st(StoreF, index, 4, 0),
            st(Opcode::Call1, get, 0, 0),
            st(AddF, 1, product, sum),
            st(StoreF, index, 4, 0),
            st(StoreF, sum, 7, 0),
            st(Call2, set, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-29.14: `varr[i] += v` of a vector array reads the element by the getter with the
// index divided by 3 and stores the sum by the setter with the index divided again
#[test]
fn a_vector_element_compound_assignment_divides_its_index_for_both_calls() {
    let p = fte_progs(
        "void(string e) error = #10;\nvector varr[2]; float d; vector v;\nvoid() t = { \
         varr[d & 1] += v; };\n",
    );
    let (d, v, get, set) = (
        global(&p, "d"),
        global(&p, "v"),
        global(&p, "ArrayGet*varr"),
        global(&p, "ArraySet*varr"),
    );
    let t = body(&p, "t");
    let (index, words, sum) = (t[0].c, t[1].c, t[4].c);
    assert_eq!(
        t,
        [
            st(BitAnd, d, immediate(&p, 1.0), index),
            st(MulF, index, immediate(&p, 3.0), words),
            st(DivF, words, immediate(&p, 3.0), 4),
            st(Opcode::Call1, get, 0, 0),
            st(Opcode::AddV, 1, v, sum),
            st(DivF, words, immediate(&p, 3.0), 4),
            st(Opcode::StoreV, sum, 7, 0),
            st(Call2, set, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-29.14: `x = arr[d]++` copies the getter's value to a temporary before the sum is
// stored, and `x` takes the copy
#[test]
fn an_incremented_elements_old_value_is_its_value() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat arr[4]; float d, x;\nvoid() t = { x = arr[d]++; };\n",
    );
    let t = body(&p, "t");
    let old = t[2].b;
    assert_eq!(t[2], st(StoreF, 1, old, 0));
    assert_eq!(t[3], st(AddF, old, immediate(&p, 1.0), t[3].c));
    assert_eq!(t[7], st(StoreF, old, global(&p, "x"), 0));
}

// spec FTEF-29.13: a local's initialiser that an operator made is folded into the operator, as
// any store to a definition is
#[test]
fn a_local_initialiser_folds_into_its_operator() {
    let p = fte_progs("float a, b;\nvoid() t = { float q = a * b; a = q; };\n");
    let (a, b, q) = (global(&p, "a"), global(&p, "b"), global(&p, "q"));
    assert_eq!(
        body(&p, "t"),
        [st(MulF, a, b, q), st(StoreF, q, a, 0), st(Done, 0, 0, 0)]
    );
}

// spec FTEF-29.17: a field's compound assignment on a target with the in-place opcode is the
// field's address, then that opcode through it
#[test]
fn a_field_compound_assignment_updates_in_place() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nentity self;\n.float health;\nvoid t(void) { self.health += 1; };\n",
    )
    .unwrap();
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let statements = body(&compiled.progs, "t");
    let address = &statements[0];
    let update = &statements[1];
    assert_eq!(
        (address.op, address.a, address.b),
        (
            number(Op::Address),
            global(&compiled.progs, "self"),
            global(&compiled.progs, "health")
        )
    );
    assert_eq!((update.op, update.b), (number(Op::AddstorepF), address.c));
}

// spec FTEF-29.18: `|=` and `&~=` of a float field in place have no result, and the
// assignment's value is the value given, as the pinned FTEQCC's program has it
#[test]
fn a_bit_update_in_place_has_no_result() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\nentity self;\n.float flags;\nfloat g;\nfloat x;\n\
         void end_sys_fields;\n\
         void t(void) {\n\tx = (self.flags |= g);\n\tself.flags &~= 2;\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let (this, flags) = (global(&p, "self"), global(&p, "flags"));
    let (g, x) = (global(&p, "g"), global(&p, "x"));
    let statements = body(&p, "t");
    let temp = statements[0].c;
    let two = statements[4].a;
    assert_eq!(
        statements,
        [
            Statement {
                op: number(Op::Address),
                a: this,
                b: flags,
                c: temp
            },
            Statement {
                op: number(Op::BitsetstorepF),
                a: g,
                b: temp,
                c: 0
            },
            Statement {
                op: number(Op::StoreF),
                a: g,
                b: x,
                c: 0
            },
            Statement {
                op: number(Op::Address),
                a: this,
                b: flags,
                c: temp
            },
            Statement {
                op: number(Op::BitclrstorepF),
                a: two,
                b: temp,
                c: 0
            },
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-29.20: on a target with `OP_STOREF_*` a store to an entity's field is one
// statement of the entity, the field and the value, as the pinned FTEQCC writes it
#[test]
fn a_field_store_is_one_statement_where_the_target_has_it() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\nentity self;\n.float health;\n.vector origin;\n\
         .string classname;\n.entity enemy;\n.int n;\nvoid end_sys_fields;\n\
         vector gv;\nint r;\n\
         void t(entity e, entity o) {\n\te.health = 5;\n\te.origin = gv;\n\
         \te.classname = \"x\";\n\te.enemy = o;\n\tr = e.n++;\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let statements = body(&p, "t");
    let (e, o) = (statements[0].a, statements[3].c);
    let stored: Vec<(u32, i32, i32)> = statements.iter().map(|s| (s.op, s.a, s.b)).collect();
    assert_eq!(
        stored.get(..4),
        Some(
            &[
                (number(Op::StorefF), e, global(&p, "health")),
                (number(Op::StorefV), e, global(&p, "origin")),
                (number(Op::StorefS), e, global(&p, "classname")),
                (number(Op::StorefI), e, global(&p, "enemy")),
            ][..]
        )
    );
    assert_eq!(statements[1].c, global(&p, "gv"));
    assert_ne!(e, o);
    // The postfix: the load's temporary is the value, and the sum is stored to the field.
    let (old, sum) = (statements[4].c, statements[5].c);
    assert_eq!(
        (statements[4].op, statements[4].a, statements[4].b),
        (number(Op::LoadI), e, global(&p, "n"))
    );
    assert_eq!((statements[5].op, statements[5].a), (number(Op::AddI), old));
    assert_eq!(
        statements[6],
        Statement {
            op: number(Op::StorefI),
            a: e,
            b: global(&p, "n"),
            c: sum
        }
    );
    assert_eq!(
        statements[7],
        Statement {
            op: number(Op::StoreI),
            a: old,
            b: global(&p, "r"),
            c: 0
        }
    );
}

// spec FTEF-29.20: a 64-bit field is stored by `OP_STOREF_I64`, a constant from an immediate
// of two words, as the pinned FTEQCC writes it
#[test]
fn a_wide_field_store_is_one_statement() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\nentity self;\n.__uint64 big;\n.__double d;\n\
         void end_sys_fields;\n__uint64 g;\n\
         void t(entity e) {\n\te.big = g;\n\te.d = 2;\n\tg = e.big;\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let statements = body(&p, "t");
    let e = statements[0].a;
    assert_eq!(
        statements[0],
        Statement {
            op: number(Op::StorefI64),
            a: e,
            b: global(&p, "big"),
            c: global(&p, "g")
        }
    );
    assert_eq!(
        (statements[1].op, statements[1].a, statements[1].b),
        (number(Op::StorefI64), e, global(&p, "d"))
    );
    // 2.0 as a double, the low word first.
    assert_eq!(words(&p, statements[1].c, 2), [0, 0x4000_0000]);
    assert_eq!(
        statements[2],
        Statement {
            op: number(Op::LoadI64),
            a: e,
            b: global(&p, "big"),
            c: global(&p, "g")
        }
    );
}

// spec FTEF-29.18: the value of a float bit update in place is the value given, stored by a
// statement of its own, not folded into the one that made it
// spec FTEF-29.20: a field of an accessor type is stored through its address, and an
// `enum class` field by `OP_STOREF_I`
// spec FTEF-10.15: a definition of an accessor over an `int` is `ev_accessor`
#[test]
fn field_stores_follow_the_type_s_own_kind() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\nentity self;\n.float flags;\nvoid end_sys_fields;\n\
         accessor handle : int { };\nhandle gh;\n.handle hf;\n\
         enum class kind : int { KA, KB };\n.kind ke;\nfloat a;\nfloat b;\nfloat x;\n\
         void t(entity e) {\n\tx = (self.flags |= a + b);\n\te.hf = gh;\n\
         \te.ke = kind::KB;\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let made = |op: Op, a: i32, b: i32, c: i32| Statement {
        op: number(op),
        a,
        b,
        c,
    };
    let statements = body(&p, "t");
    let (sum, address) = (statements[0].c, statements[1].c);
    let (e, through, item) = (statements[4].a, statements[4].c, statements[6].c);
    assert_eq!(
        statements,
        [
            made(Op::AddF, global(&p, "a"), global(&p, "b"), sum),
            made(
                Op::Address,
                global(&p, "self"),
                global(&p, "flags"),
                address
            ),
            made(Op::BitsetstorepF, sum, address, 0),
            made(Op::StoreF, sum, global(&p, "x"), 0),
            made(Op::Address, e, global(&p, "hf"), through),
            made(Op::StorepI, global(&p, "gh"), through, 0),
            made(Op::StorefI, e, global(&p, "ke"), item),
            st(Done, 0, 0, 0),
        ]
    );
    let gh = p
        .global_defs
        .iter()
        .find(|def| string(&p, def.s_name) == "gh")
        .unwrap();
    assert_eq!(gh.type_bits, 0x8010);
}

// spec FTEF-29.21: a number stored to a truth value is compared with zero by the cast and
// again by the store, a truth value among them; a constant is folded, and a truth value read
// is stored as its parent
#[test]
fn a_store_to_a_truth_value_compares_twice() {
    use qc_progs::Op::{ConvFtoi, NeF, NeI, StoreI};
    assert_eq!(
        ops_of(
            "#pragma target fte\nint a;\nfloat x;\n_Bool b;\n_Bool c;\n\
             void() f = { b = a; b = x; b = c; b = 1i; b = 0; a = b; };\n"
        ),
        numbers([
            NeI, NeI, NeF, ConvFtoi, NeI, NeI, NeI, StoreI, StoreI, StoreI
        ])
    );
    let standard =
        compile_fteqcc("float x;\n__bfloat t;\n__bfloat u;\nvoid() f = { t = x; t = u; };\n")
            .unwrap()
            .progs;
    let statements = body(&standard, "f");
    let ne = numbers([NeF])[0];
    assert!(statements[..4].iter().all(|s| s.op == ne), "{statements:?}");
    let t = global(&standard, "t");
    assert_eq!((statements[1].a, statements[1].c), (statements[0].c, t));
    assert_eq!((statements[3].a, statements[3].c), (statements[2].c, t));
}

// spec FTEF-29.21: a truth type named by a typedef is the truth type, so a store to it compares
// as a store to `_Bool` does
#[test]
fn a_typedef_of_a_truth_type_is_stored_as_the_truth_type() {
    let body = "void() f = { b = a; b = x; if (b) x = 1; };\n";
    let named = ops_of(&format!(
        "#pragma target fte\ntypedef _Bool flag;\nflag b;\nint a;\nfloat x;\n{body}"
    ));
    let plain = ops_of(&format!(
        "#pragma target fte\n_Bool b;\nint a;\nfloat x;\n{body}"
    ));
    assert_eq!(named, plain);
    assert_eq!(
        names_of(&format!(
            "#pragma target fte\n_Bool b;\nint a;\nfloat x;\n{body}"
        ))[0],
        "NE_I"
    );
}

// spec FTEF-29.24: a compound assignment through a pointer is the in-place opcode through the
// pointer, or through `OP_ADD_PIW` at an index other than 0; a store of its value folds into
// none of them, a field's among them
#[test]
fn a_compound_assignment_through_a_pointer_updates_in_place() {
    let head = "#pragma target fte\nentity e;\n.float health;\nfloat x, d;\nint i;\nvector v;\n\
                typedef struct { float t; float amp; vector pos; int n; } seat_t;\n\
                seat_t *p;\nfloat *fp;\n";
    let of = |body: &str| names_of(&format!("{head}void() f = {{ {body} }};\n"));
    assert_eq!(of("p->t -= d;"), ["SUBSTOREP_F"]);
    assert_eq!(of("p->amp *= 2;"), ["ADD_PIW", "MULSTOREP_F"]);
    assert_eq!(of("p->pos += v;"), ["ADD_PIW", "ADDSTOREP_V"]);
    assert_eq!(of("*fp += 1;"), ["ADDSTOREP_F"]);
    assert_eq!(of("fp[i] -= x;"), ["ADD_PIW", "SUBSTOREP_F"]);
    assert_eq!(of("x = (p->t -= 1);"), ["SUBSTOREP_F", "STORE_F"]);
    assert_eq!(
        of("x = (e.health += 1);"),
        ["FLDADDRESS", "ADDSTOREP_F", "STORE_F"]
    );
    // An integer's has no in-place opcode on this target.
    assert_eq!(
        of("i = (p->n += 2i);"),
        ["LOADP_I", "ADD_I", "STOREP_I", "STORE_I"]
    );
    let progs = fte_progs(&format!("{head}void() f = {{ p->t -= d; }};\n"));
    let t = body(&progs, "f");
    assert_eq!((t[0].a, t[0].b), (global(&progs, "d"), global(&progs, "p")));
}

// spec FTEF-29.23: the value of an assignment folded into an element is that element, which a
// second assignment stores from
#[test]
fn a_chained_assignment_through_an_element_stores_the_element() {
    let progs = fte_progs(
        "#pragma target fte\nfloat x, y;\nvector v;\nfloat arr[4];\n\
         void() f = { v[0] = v[1] = 16 * x; y = arr[2] = 2 * x; };\n",
    );
    let t = body(&progs, "f");
    assert_eq!(opcodes(&t), ops(&[MulF, StoreF, MulF, StoreF, Done]));
    let (v, arr) = (global(&progs, "v"), global(&progs, "arr"));
    assert_eq!((t[0].c, t[1].a, t[1].b), (v + 1, v + 1, v));
    assert_eq!(
        (t[2].c, t[3].a, t[3].b),
        (arr + 2, arr + 2, global(&progs, "y"))
    );
}

// spec FTEF-29.21: a pointer or a field passed for a parameter of another pointer or field type,
// a `__variant *` among them, is stored to its slot as it is.
// spec FTE-18.9: an argument or a default for a variant parameter, or a field of one, is stored by
// three words, whatever its type.
#[test]
fn reference_arguments_of_other_types_lower() {
    let source = "typedef struct { float a, b; } st; st *sp; int *ip; .float fl2; .vector vf;\n\
         .__variant xv; float f;\n\
         void(void *p) mf = #1; void(.__variant f) fv = #2; void(__variant *p) pv = #3;\n\
         void(float n, .__variant b = fl2) cd = #4; void(__variant x) va = #5;\n\
         void() t1 = { mf(sp); }; void() t2 = { mf(ip); }; void() t3 = { fv(fl2); };\n\
         void() t4 = { fv(vf); }; void() t5 = { pv(ip); }; void() t6 = { pv(sp); };\n\
         void() t7 = { fv(xv); }; void() t8 = { cd(1); }; void() t9 = { va(f); };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 9, "{pragma}: {report:?}");
    }
}

// spec FTEF-29.20: on a target with `OP_STOREF_*` a field is stored, and updated, by that one
// statement of the entity, the field and the value; on one without, through its address.
#[test]
fn field_stores_by_storef_lower() {
    let source = "entity self; float x; .void() think; .float hp; .vector o; .string n;\n\
         void() f = {};\n\
         void(entity e) t = { e.think = f; e.hp = x; e.o = '1 2 3'; e.n = \"a\"; \
         x = (e.hp = 3); e.hp++; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 2, "{pragma}: {report:?}");
    }
}

// spec FTEF-29.13: a postfix step whose value is read copies a definition's old value to a
// temporary first and steps the copy into the definition; a field's old value is its load.
#[test]
fn read_steps_lower() {
    let source = "float g; float f; int i; int k; entity e; .float fl; float va[3]; \
         float(float x) r = #9; string s; string s2;\n\
         void() t1 = { f = g++; f = e.fl++; f = va[1]++; r(g++); f = g++ + g++; f = e.fl--; };\n\
         void() t2 = { s2 = s++; };\n\
         void() t3 = { k = i--; };\n\
         float *p; float *q; void() t4 = { q = p++; p--; };\n";
    // An integer's copy is by `OP_STORE_I` on the fte target; the standard target has no
    // `OP_ADD_I`.
    for (pragma, lowered) in [("#pragma target fte", 4), ("#pragma target standard", 1)] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, lowered, "{pragma}: {report:?}");
    }
}

// spec FTEF-29.2: a compound assignment emits the operator the check chose on the target's
// value and the value converted to its right operand, converts the result to the target's
// type and stores it back; FTEF-29.17: an entity's field is updated in place through
// `OP_ADDRESS` where the target has the opcode; FTEF-27.9: a bit clear is `a - (a & b)` on a
// target with no opcode of its own.
#[test]
fn compound_assignments_lower() {
    let source = "entity e; .entity owner; .float fl; .vector fv; float f; int k; float va[3]; \
         vector v; entity(float x) r = #9;\n\
         void() t1 = { e.fl += f; e.fl *= f; e.fl |= f; e.fl &~= f; };\n\
         void() t2 = { e.owner.fl += f; e.owner.fl += e.fl; e.owner.fv += e.fv; };\n\
         void() t3 = { e.owner.fl++; r(2).fl += 1; };\n\
         void() t4 = { k += 1; k += f; f += k; k |= 4; f -= k; k -= 1; k *= 2; k /= 2; };\n\
         void() t5 = { va[1] -= 2; f += 0; v *= 2; v += v; };\n\
         void() t6 = { f &~= 3; };\n\
         void() t7 = { f ^= 3; };\n\
         float(float x) rf = #10; typedef struct { float a, b; } st; st sa[2]; st s;\n\
         void() t8 = { r(2).fl += rf(1); }; void() t9 = { e.fv[1] += 2; };\n\
         void() t10 = { sa[1].b += 2; s.b += 2; v += '0 0 0'; };\n";
    for pragma in ["#pragma target fte", "#pragma target standard"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 10, "{pragma}: {report:?}");
    }
}

// spec FTEF-29.5: a definition's integer, unsigned or string `++` and `--` add 1 and -1 of
// its type by the opcode the check chose, made in the definition.
#[test]
fn integer_steps_lower() {
    let source = "int i; __uint u; string s; float f;\n\
         void() t = { i++; i--; u++; u--; s++; f++; };\n";
    for pragma in [
        "#pragma target fte",
        "#pragma target fte_5529",
        "#pragma target dp",
    ] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 1, "{pragma}: {report:?}");
    }
    // A field's or an element's integer step is not covered yet.
    let source = "#pragma target fte\n.int fi; entity e; int ia[2];\n\
         void() t = { e.fi++; };\nvoid() u = { ia[1]++; };\n";
    fteqcc_report(source.as_bytes());
}

// spec FTEF-29.26: a target in parentheses is stored and updated as the target they hold
#[test]
fn a_target_in_parentheses_is_the_target_it_holds() {
    let ops_in = |text: &str| {
        let compiled = compile_fteqcc(text).unwrap();
        body(&compiled.progs, "f")
            .iter()
            .map(|s| s.op)
            .collect::<Vec<_>>()
    };
    let op = |o: Opcode| o as u32;
    let stores = ops_in(
        "entity e; .float fl; float x;\nvoid() f = { (e.fl) = x; ((e).fl) = 2; (x) = 3; };\n",
    );
    let (address, storep) = (op(Opcode::Address), op(Opcode::StorepF));
    assert_eq!(
        stores,
        [address, storep, address, storep, op(StoreF), op(Done)]
    );
    let update = ops_in("entity e; .float fl; float x;\nvoid() f = { (e.fl) += x; };\n");
    assert_eq!(
        update,
        [op(Opcode::LoadF), op(AddF), address, storep, op(Done)]
    );
}

// spec DIFF-14.13: on a Hexen II target a float's bit clear that is not a field clears the
// definition in place with `BITCLRSTORE_F`, the mask first, and its value is the definition,
// stored back to itself and then wherever the assignment's value goes
#[test]
fn a_hexen2_bit_clear_has_the_cleared_definition_for_its_value() {
    let out = fte_progs(
        "#pragma target hexen2\nfloat flags; float r;\n\
         void() f = { flags (-) 4; };\nvoid() h = { r = (flags (-) 4); };\n",
    );
    let (flags, r, four) = (
        global(&out, "flags"),
        global(&out, "r"),
        immediate(&out, 4.0),
    );
    let clear = Statement {
        op: u32::try_from(Op::BitclrstoreF.number()).unwrap(),
        a: four,
        b: flags,
        c: flags,
    };
    let done = st(Done, 0, 0, 0);
    assert_eq!(body(&out, "f"), [clear, st(StoreF, flags, flags, 0), done]);
    assert_eq!(
        body(&out, "h"),
        [
            clear,
            st(StoreF, flags, flags, 0),
            st(StoreF, flags, r, 0),
            done
        ]
    );
}

/// The low and high words of the double 0.5.
const HALF: [u32; 2] = [0, 0x3fe0_0000];

// spec FTEF-29.28: a float stored to a double is converted first, whatever holds the double, and
// the value of the assignment is the value stored
#[test]
fn a_float_is_made_a_double_before_it_is_stored() {
    use qc_progs::Op;
    let p = fte_progs(
        "#pragma target fte\nentity self;\n.__double fd;\nvoid end_sys_fields;\n\
         struct st { float a; __double m; };\nst s;\n__double g;\n__double h;\n__double k[4];\n\
         __double *p;\nfloat x;\n\
         void t() {\n\tg = 0.5;\n\ts.m = 0.5;\n\tk[1] = 0.5;\n\t*p = 0.5;\n\tself.fd = 0.5;\n\
         \th = g = 0.5;\n\tg = x;\n\tk[x] = 0.5;\n}\n",
    );
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let statements = body(&p, "t");
    let g = global(&p, "g");
    for (at, op) in [Op::StoreI64, Op::StoreI64, Op::StoreI64, Op::StorepI64]
        .into_iter()
        .enumerate()
    {
        assert_eq!(statements[at].op, number(op), "statement {at}");
        assert_eq!(words(&p, statements[at].a, 2), HALF, "statement {at}");
    }
    assert_eq!(statements[4].op, number(Op::StorefI64));
    assert_eq!(words(&p, statements[4].c, 2), HALF);
    assert_eq!(
        (
            statements[5].a,
            statements[5].b,
            statements[6].a,
            statements[6].b
        ),
        (statements[0].a, g, statements[0].a, global(&p, "h"))
    );
    assert_eq!(
        (statements[7].op, statements[7].a, statements[7].c),
        (number(Op::ConvFd), global(&p, "x"), g)
    );
    let element = statements[8..]
        .iter()
        .find(|statement| statement.op == number(Op::StorepI64))
        .unwrap();
    assert_eq!(words(&p, element.a, 2), HALF);
}

// spec FTEF-29.28: a signed 64-bit constant is an unsigned one's words as they are
#[test]
fn a_signed_wide_constant_is_stored_to_an_unsigned() {
    let p = fte_progs("#pragma target fte\n__uint64 g;\nvoid t() {\n\tg = 4294967301ll;\n}\n");
    let statements = body(&p, "t");
    assert_eq!(statements[0].b, global(&p, "g"));
    assert_eq!(words(&p, statements[0].a, 2), [5, 1]);
}

// spec FTEF-29.20: a compound assignment to a 64-bit field stores both of its words
#[test]
fn an_updated_wide_field_is_stored_whole() {
    use qc_progs::Op;
    for ty in ["__int64", "__uint64", "__double"] {
        let p = fte_progs(&format!(
            "#pragma target fte\nentity self;\n.{ty} q;\nvoid end_sys_fields;\n\
             void t() {{\n\tself.q += 3;\n}}\n"
        ));
        let store = body(&p, "t")[2];
        assert_eq!(
            store.op,
            u32::try_from(Op::StorefI64.number()).unwrap(),
            "{ty}"
        );
        assert_eq!(store.b, global(&p, "q"), "{ty}");
    }
}

// spec FTEF-23.12: `<` of unsigned 64-bit values is "less than", not "at most"
// spec DIFF-14.14: ours takes `OP_LT_U64`, as the fixed FTEQCC does
#[test]
fn less_than_of_wide_unsigned_values_is_less_than() {
    let p = fte_progs(
        "#pragma target fte\n__uint64 a;\n__uint64 b;\nint r;\nvoid t() {\n\tr = a < b;\n}\n",
    );
    let less = u32::try_from(qc_progs::Op::LtU64.number()).unwrap();
    assert_eq!(body(&p, "t")[0].op, less);
}
