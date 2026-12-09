// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-30 Terms: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-30.

use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{AddF, DivF, Done, Goto, IfNot, StoreF, StoreS, StoreV};
use qc_progs::{Op, Statement};

use crate::ir::Name;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{INDEXED_HEADER, names_in, names_of, opcodes, ops};
use crate::tests::fixtures::lowering::fteqcc_report;
use qc_sema::Dialect;

use crate::tests::{
    body, compile_fteqcc, compile_with, fte_progs, global, immediate, immediate_string,
    immediate_vector, st, words,
};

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

// spec FTEF-30.7: a vector constructor of constants is the vector immediate, two null components
// the unit vector times the third by MUL_VF, and otherwise each component stored by STORE_F, a
// missing component the float 0
#[test]
fn a_vector_constructor_builds_its_vector() {
    let p = fte_progs(
        "float a, b; vector v;\nvoid() t = { v = [1, 2]; v = [0, a]; v = [a, b, 3]; };\n",
    );
    let g = |name| global(&p, name);
    let t = body(&p, "t");
    assert_eq!(
        t[0],
        st(StoreV, immediate_vector(&p, [1.0, 2.0, 0.0]), g("v"), 0)
    );
    assert_eq!(
        t[1],
        st(
            Opcode::MulVf,
            immediate_vector(&p, [0.0, 1.0, 0.0]),
            g("a"),
            g("v")
        )
    );
    let temp = t[2].b;
    assert_eq!(t[2], st(StoreF, g("a"), temp, 0));
    assert_eq!(t[3], st(StoreF, g("b"), temp + 1, 0));
    assert_eq!(t[4], st(StoreF, immediate(&p, 3.0), temp + 2, 0));
    assert_eq!(t[5], st(StoreV, temp, g("v"), 0));
}

// spec FTEF-30.13: a call's value in a vector constructor is copied out of the return global
// when a later component makes a call
#[test]
fn a_vector_constructor_holds_a_call_before_another() {
    let p = fte_progs("float() f = #1;\nvector v;\nvoid() t = { v = [f(), f()]; };\n");
    let t = body(&p, "t");
    assert_eq!(t[0].op, u32::from(Opcode::Call0.number()));
    assert_eq!(t[1], st(StoreF, 1, t[1].b, 0));
    assert_eq!(t[2].op, u32::from(Opcode::Call0.number()));
    assert_eq!(t[3].a, t[1].b);
    assert_eq!(t[4].a, 1);
}

// spec FTEF-30.6: a cast between two types of one basic type takes no statement, the value read
// as the cast's type
#[test]
fn a_cast_within_a_basic_type_is_the_value() {
    let p = fte_progs(
        "var void(float a) g;\nvoid(float a, float b) h = {};\nvoid() t = { g = (void(float a)) h; };\n",
    );
    let t = body(&p, "t");
    assert_eq!(
        t[0],
        st(Opcode::StoreFnc, global(&p, "h"), global(&p, "g"), 0)
    );
    assert_eq!(t[1].op, u32::from(Done.number()));
}

// spec FTEF-30.16: a `?:`'s first arm is stored to the temporary by its size and its last by
// its type, an arm the statement before made written by that statement
#[test]
fn a_ternarys_arms_are_stored_by_size_then_by_type() {
    let p = fte_progs(
        "float c, a; string s, q, r; vector v, w;\n\
         void() t = { s = c ? q : \"x\"; v = c ? w : v; a = c ? a / 2 : a; s = c ? r : q; };\n",
    );
    let (c, a, s, q, r) = (
        global(&p, "c"),
        global(&p, "a"),
        global(&p, "s"),
        global(&p, "q"),
        global(&p, "r"),
    );
    let (v, w) = (global(&p, "v"), global(&p, "w"));
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(IfNot, c, 3, 0),
            st(StoreF, q, t[1].b, 0),
            st(Goto, 2, 0, 0),
            st(StoreS, immediate_string(&p, "x"), t[1].b, 0),
            st(StoreS, t[1].b, s, 0),
            st(IfNot, c, 3, 0),
            st(StoreV, w, t[6].b, 0),
            st(Goto, 2, 0, 0),
            st(StoreV, v, t[6].b, 0),
            st(StoreV, t[6].b, v, 0),
            st(IfNot, c, 3, 0),
            st(DivF, a, immediate(&p, 2.0), t[11].c),
            st(Goto, 2, 0, 0),
            st(StoreF, a, t[11].c, 0),
            st(StoreF, t[11].c, a, 0),
            st(IfNot, c, 3, 0),
            st(StoreF, r, t[16].b, 0),
            st(Goto, 2, 0, 0),
            st(StoreS, q, t[16].b, 0),
            st(StoreS, t[16].b, s, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTEF-30.17: an arm that is an int, such as a folded `&&` of two constants, is made a
// float on the vanilla opcodes, a constant one the float immediate
#[test]
fn an_int_arm_of_a_ternary_is_made_a_float() {
    let p = fte_progs(
        "float gf0; float pf1;\nconst float K0 = 1; const float K2 = 6;\nvoid() t = { \
         pf1 = (gf0 ? gf0 : (K0 && K2)); pf1 = (gf0 ? (1 && 6) : (0 || 0)); };\n",
    );
    let (gf0, pf1, k0) = (global(&p, "gf0"), global(&p, "pf1"), global(&p, "K0"));
    let t = body(&p, "t");
    let (a, b, zero) = (t[1].b, t[6].b, t[8].a);
    assert_eq!(p.globals[usize::try_from(zero).unwrap()].bits(), 0);
    assert_eq!(
        t,
        [
            st(IfNot, gf0, 3, 0),
            st(StoreF, gf0, a, 0),
            st(Goto, 2, 0, 0),
            st(StoreF, k0, a, 0),
            st(StoreF, a, pf1, 0),
            st(IfNot, gf0, 3, 0),
            st(StoreF, k0, b, 0),
            st(Goto, 2, 0, 0),
            st(StoreF, zero, b, 0),
            st(StoreF, b, pf1, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-30.3: a `?:`'s temporary is written by both arms, so no store folds into its
// last arm's statement; a later statement that reuses the temporary is folded into as any
#[test]
fn a_store_folds_into_a_statement_that_reuses_a_ternarys_temporary() {
    let p = fte_progs(
        "float x; vector gv2;\nvoid() t = { local float n; n = 0; x = n ? 1 : 2; \
         while (n < 1 && gv2.y) { n = n + 1; } };\n",
    );
    let t = body(&p, "t");
    let adds: Vec<&Statement> = t
        .iter()
        .filter(|s| s.op == u32::from(AddF.number()))
        .collect();
    assert_eq!(adds.len(), 1, "{t:?}");
    assert_eq!(adds[0].a, adds[0].c, "ADD_F n 1 n, the store folded");
    assert_eq!(
        t.iter()
            .filter(|s| s.op == u32::from(StoreF.number()))
            .count(),
        4,
        "n = 0, the two arms and x: {t:?}"
    );
}

// spec FTEF-30.4: `-e` is `0 - e` with the zero an immediate made first, so a negated constant
// folds to its value after the zero's immediate (`QCC_MakeFloatConst(0)`)
#[test]
fn a_negated_constant_folds_after_its_zero() {
    let p = fte_progs("const float K = 3; float x; void() t = { x = -K; };\n");
    let f = body(&p, "t");
    assert_eq!(opcodes(&f), ops(&[StoreF, Done]));
    assert_eq!(words(&p, f[0].a, 1), [(-3.0_f32).to_bits()]);
    assert_eq!(
        immediate(&p, 0.0),
        f[0].a - 1,
        "the zero is made just before the value"
    );
}

// spec FTEF-30.18: a ternary of a float arm and an integer arm converts the integer last arm
// before its store, and makes an integer first arm's store `OP_STORE_IF`
#[test]
fn a_ternary_of_mixed_arms_converts_the_integer_arm() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nfloat x;\nvoid t1(void) { int r = 1; x = (r == -1) ? 2.5f : r; };\n\
         void t2(void) { int r = 1; x = (r == -1) ? r : 2.5f; };\n",
    )
    .unwrap();
    let number = |op: Op| u32::try_from(op.number()).unwrap();
    let has = |name: &str, op: Op| {
        body(&compiled.progs, name)
            .iter()
            .any(|s| s.op == number(op))
    };
    assert!(has("t1", Op::ConvItof));
    assert!(!has("t1", Op::StoreIf));
    assert!(has("t2", Op::StoreIf));
    assert!(!has("t2", Op::ConvItof));
    // A truth arm is `ev_boolean`, so FTEQCC neither converts nor rewrites the store; the body
    // is not followed.
    for arms in ["(a < b) : r", "r : (a < b)"] {
        let text = format!(
            "#pragma target fte_5768\nfloat x;\nfloat a;\nfloat b;\n\
             void t(void) {{ int r = 1; x = (r == -1) ? {arms}; }};\n"
        );
        assert!(compile_fteqcc(&text).is_err(), "{arms}");
    }
}

// spec FTEF-30.3: a null arm takes the other arm's type when they are of one size: the first arm
// is stored by its size, the last by the type the two then have (FTEQCC f937b9d8 gives these
// statements)
#[test]
fn a_null_arm_takes_the_other_arms_type() {
    let compiled = compile_fteqcc(
        "string s;\nstring() t1 = { return s ? s : nil; };\n\
         string() t2 = { return s ? nil : s; };\n",
    )
    .unwrap();
    let ops = |name: &str| {
        body(&compiled.progs, name)
            .iter()
            .map(|s| s.op)
            .collect::<Vec<_>>()
    };
    let op = |o: Opcode| o as u32;
    let arms = |first: Opcode, last: Opcode| {
        [
            op(IfNot),
            op(first),
            op(Goto),
            op(last),
            op(Opcode::Return),
            op(Done),
        ]
    };
    assert_eq!(ops("t1"), arms(StoreF, StoreS));
    assert_eq!(ops("t2"), arms(StoreF, StoreS));
}

// spec FTEF-30.7: a vector of integer components stores each to its word of the temporary with
// `OP_STORE_IF`, then the vector
#[test]
fn a_vector_of_integer_components_stores_each_by_store_if() {
    use qc_progs::Op;
    let compiled = compile_fteqcc(
        "#pragma target fte_5768\nvector v;\nvoid t(void) { int a = 1; int b = 2; v = [a, b]; };\n",
    )
    .unwrap();
    let store_if = u32::try_from(Op::StoreIf.number()).unwrap();
    let stores: Vec<_> = body(&compiled.progs, "t")
        .into_iter()
        .filter(|s| s.op == store_if)
        .collect();
    assert_eq!(stores.len(), 2);
    assert_eq!(stores[1].b, stores[0].b + 1);
    assert_eq!(stores[0].a, global(&compiled.progs, "a"));
}

// spec FTEF-30.19: where the target has `OP_IFNOT_F` a float's condition jumps by it and by
// `OP_IF_F`, a `NOT_F` it shortens an `OP_IF_F`; a truth value's, a string's and an entity's
// jump as integers
#[test]
fn a_float_condition_jumps_by_the_float_jumps_where_the_target_has_them() {
    let fte = "#pragma target fte\nfloat c, x;\nstring s;\nentity e;\n";
    let of = |body: &str| names_of(&format!("{fte}void() f = {{ {body} }};\n"));
    assert_eq!(of("if (c) x = 1;"), ["IFNOT_F", "STORE_F"]);
    assert_eq!(of("if (!c) x = 1;"), ["IF_F", "STORE_F"]);
    assert_eq!(of("do { x = 1; } while (c);"), ["STORE_F", "IF_F"]);
    assert_eq!(of("do { x = 1; } while (!c);"), ["STORE_F", "NOT_F", "IF"]);
    assert_eq!(of("if (c == 2) x = 1;"), ["EQ_F", "IFNOT", "STORE_F"]);
    assert_eq!(of("if (c && x) x = 1;"), ["AND_F", "IFNOT", "STORE_F"]);
    assert_eq!(of("if (s) x = 1;"), ["IFNOT", "STORE_F"]);
    assert_eq!(of("if (!e) x = 1;"), ["IF", "STORE_F"]);
    assert_eq!(of("if (c & 1) x = 1;"), ["BITAND", "IFNOT_F", "STORE_F"]);
    // The standard target has neither jump.
    let id = names_of("float c, x;\nvoid() f = { if (c) x = 1; if (!c) x = 2; };\n");
    assert_eq!(id, ["IFNOT", "STORE_F", "IF", "STORE_F"]);
}

// spec FTEF-30.19, FTEF-21.27: under `iffloat` and `ifstring` a target without the float's and
// the string's jumps compares the value with 0 by `OP_NE_F` or `OP_NE_S` and jumps on that as an
// integer; a `NOT_F` the float's jump shortened is compared too, a `NOT_S` kept
#[test]
fn a_jump_the_target_lacks_is_a_comparison_with_zero() {
    let flags =
        "#pragma flag enable iffloat\n#pragma flag enable ifstring\nfloat c, x;\nstring s;\n";
    let of = |body: &str| names_of(&format!("{flags}void() f = {{ {body} }};\n"));
    assert_eq!(of("if (c) x = 1;"), ["NE_F", "IFNOT", "STORE_F"]);
    assert_eq!(of("if (!c) x = 1;"), ["IF", "STORE_F"]);
    assert_eq!(of("do { x = 1; } while (c);"), ["STORE_F", "NE_F", "IF"]);
    assert_eq!(of("if (s) x = 1;"), ["NE_S", "IFNOT", "STORE_F"]);
    assert_eq!(of("if (!s) x = 1;"), ["NOT_S", "IFNOT", "STORE_F"]);
    // The comparison is with the float 0, the string's too.
    let progs = fte_progs(&format!(
        "{flags}void() f = {{ if (s) x = 1; if (c) x = 2; }};\n"
    ));
    let t = body(&progs, "f");
    assert_eq!(t[0].b, t[3].b);
    // With the target's jumps a string's is `OP_IFNOT_S` and its `NOT_S` is kept.
    let fte = "#pragma target fte\n#pragma flag enable ifstring\nfloat x;\nstring s;\n";
    let of = |body: &str| names_of(&format!("{fte}void() f = {{ {body} }};\n"));
    assert_eq!(of("if (s) x = 1;"), ["IFNOTS", "STORE_F"]);
    assert_eq!(of("if (!s) x = 1;"), ["NOT_S", "IFNOT", "STORE_F"]);
}

// spec FTEF-30.20: the last arm of `?:` is stored by its type as an assignment is, a type
// copied by its size by its pieces: a `__variant`'s by `OP_STORE_V`, a struct's of two words by
// `OP_STORE_I64` where the target has it
#[test]
fn the_last_arm_of_a_ternary_is_stored_as_an_assignment_is() {
    let variant = names_of("__variant v1, v2, r;\nfloat c;\nvoid() f = { r = c ? v1 : v2; };\n");
    assert_eq!(variant, ["IFNOT", "STORE_V", "GOTO", "STORE_V", "STORE_V"]);
    let two = names_of(
        "#pragma target fte\ntypedef struct { float a; float b; } two;\ntwo v1, v2, r;\n\
         float c;\nvoid() f = { r = c ? v1 : v2; };\n",
    );
    assert_eq!(
        two,
        ["IFNOT_F", "STORE_I64", "GOTO", "STORE_I64", "STORE_I64"]
    );
    let progs = fte_progs(
        "#pragma target fte\ntypedef struct { float a; float b; } two;\ntwo v1, v2, r;\n\
         float c;\nvoid() f = { r = c ? v1 : v2; };\n",
    );
    let t = body(&progs, "f");
    assert_eq!(
        (t[1].a, t[3].a),
        (global(&progs, "v1"), global(&progs, "v2"))
    );
    assert_eq!(t[1].b, t[3].b);
    assert_eq!((t[4].a, t[4].b), (t[1].b, global(&progs, "r")));
}

// spec FTEF-30.11: the operand of `sizeof` generates no statement
#[test]
fn a_sizeof_operand_generates_no_statement() {
    let source = "#pragma target fte\nint i;\ntypedef struct { int id; float cost; } nb_t;\n\
                  typedef struct { vector o; nb_t *list; } node_t;\nnode_t *n1;\n\
                  void() f = { i = sizeof(*n1->list); };\n";
    assert_eq!(names_of(source), ["STORE_I"]);
    let progs = fte_progs(source);
    assert_eq!(words(&progs, body(&progs, "f")[0].a, 1), [8]);
}

// spec FTEF-30.19: a constant condition whose comparison with 0 folds is no statement, so the
// statement before it keeps its own operand
#[test]
fn a_folded_condition_leaves_the_statement_before_it() {
    let p = fte_progs(
        "#pragma flag enable iffloat\nfloat x; float y; float a; float b;\n\
         void() f = { y = 2; x = 1 ? a : b; };\n",
    );
    assert_eq!(
        body(&p, "f")[0],
        st(StoreF, immediate(&p, 2.0), global(&p, "y"), 0)
    );
}

// spec FTEF-30.11: `sizeof` of an operand that calls drops the call, and a later call copies
// no value of it out of the return global
#[test]
fn sizeof_of_a_call_leaves_no_call_to_copy() {
    let p = fte_progs(&format!(
        "{INDEXED_HEADER}void() f = {{ x = sizeof(pick()) + other(); }};\n"
    ));
    assert_eq!(names_in(&p, "f"), ["CALL0", "ADD_F"]);
}

// spec FTEF-30.7: a vector constructor fills what it leaves out with 0; three constants are a
// vector constant; two null components the third times its axis; else each component is
// stored to its word of a vector temporary.
// spec FTE-18.12: the first word's store folds into the statement that made its value when
// that is the last one, and an argument's store into the temporary taken last, which the
// vector's word stores do not change.
#[test]
fn vectors_lower() {
    let report = fteqcc_report(
        b"float g, h; entity e; .float fl; vector v; float(float x) r = #1; float K = 2;\n\
          void(vector a, vector b) f = #2;\n\
          void() t = { v = [g, 1, 2]; v = [0, 0, g]; v = [e.fl, g, 0]; v = [1, 2, 3]; v = [g]; \
          v = [r(1), r(2), 3]; v = v + [g, 0, 1]; v = [g * 2, r(1), K]; v = [K, 0]; \
          v = [0, r(1), 0]; v = [0, g, 0]; f(v + v, [h, 1]); f(v + v, [h * 2, 1]); \
          f([g * 2, 1], v); f([g, 1], v); f(v * 2, '1 1 1'); };\n\
          int i; void() u = { v = [i, g, 0]; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
    // An integer component is converted first, which is not covered.
    assert_eq!(
        report.gaps.values().map(Vec::len).sum::<usize>(),
        1,
        "{report:?}"
    );
}

// spec FTEF-30.21: `!` of an integer, an unsigned integer or a pointer is `OP_NOT_I` into a
// temporary, as a value or a condition, on a target that has it.
// spec FTEF-27.17: a target without it emulates it as `OP_EQ_FNC` of the int 0.
#[test]
fn integer_nots_lower() {
    let source = "float g; int i; int *p; unsigned int u;\n\
         void() t1 = { g = !i; }; void() t2 = { if (!i) g = 1; }; void() t3 = { g = !p; };\n\
         void() t4 = { g = !u; };\n";
    for pragma in ["#pragma target fte", "#pragma target standard"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 4, "{pragma}: {report:?}");
    }
}

// spec FTEF-30.11: `_length(e)` is the integer constant of a defined array's length, a
// constant string's bytes and a vector's 3
#[test]
fn length_is_an_integer_immediate() {
    let p = fte_progs(
        "float arr[4]; const string s = \"abc\"; vector v; __int n;\n\
         void() f = { n = _length(arr); n = _length(s); n = _length(v); };\n",
    );
    let n = global(&p, "n");
    let stored: Vec<u32> = body(&p, "f")
        .iter()
        .filter(|s| s.b == n)
        .map(|s| words(&p, s.a, 1)[0])
        .collect();
    assert_eq!(stored, [4, 3, 3]);
}

// spec FTEF-30.22: under `-Ftrue-empty-strings` (`brokenifstring`) a string's `!` and `~` are
// `NOT_ENT` and its truth `NE_E`, which test its word, so an empty string is true; without it
// they are `NOT_S` and `NE_S`
#[test]
fn true_empty_strings_test_a_strings_word() {
    use qc_progs::opcode::Opcode::{NeE, NeS, NotEnt, NotS};
    let source =
        "string s;\nfloat a, b;\n__bfloat c;\nvoid() f = { a = !s; b = ~s; c = (__bfloat)s; };\n";
    let ops = |args: &[&str]| {
        let p = compile_with(Dialect::Fteqcc, &[("t.qc", source)], args)
            .unwrap()
            .progs;
        let wanted = [NotS, NotEnt, NeS, NeE];
        body(&p, "f")
            .iter()
            .filter_map(|s| wanted.into_iter().find(|op| u32::from(op.number()) == s.op))
            .collect::<Vec<_>>()
    };
    assert_eq!(ops(&["-Ftrue-empty-strings"]), [NotEnt, NotEnt, NeE]);
    assert_eq!(ops(&[]), [NotS, NotS, NeS]);
}
