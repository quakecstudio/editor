// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-34 Statements: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-34.

use qc_progs::Op;
use qc_progs::opcode::Opcode::{Done, Goto, If, IfNot, NotF, NotS, Return, StoreF, StoreS, StoreV};

use crate::ir::{Effect, Name};
use crate::tests;
use crate::tests::fixtures::body_statements::Module;
use crate::tests::fixtures::fteqcc::{global_words, names_of, numbers, opcodes, ops};
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::{body, compile_fteqcc, fte_progs, global, st, string, words};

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

// spec FTEF-34.16: an IFNOT of the temporary a NOT_F, NOT_FNC or NOT_ENT just made is one IF of
// its operand in `if`, `while` and `c ? a : b`; a NOT_S and the kept condition of `c ?: b` are not
#[test]
fn an_ifnot_of_a_not_is_shortened_to_an_if() {
    let p = fte_progs(concat!(
        "float f, n; entity e; string s;\n",
        "void() t = { if (!f) n = 1; while (!e) n = 2; if (!s) n = 3; n = !f ? 4 : 5; ",
        "n = !f ?: 6; };\n",
    ));
    let (f, e) = (global(&p, "f"), global(&p, "e"));
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[
            If, StoreF, If, StoreF, Goto, NotS, IfNot, StoreF, If, StoreF, Goto, StoreF, StoreF,
            NotF, IfNot, StoreF, Goto, StoreF, StoreF, Done
        ])
    );
    assert_eq!(t[0], st(If, f, 2, 0));
    assert_eq!(t[2], st(If, e, 3, 0));
    assert_eq!(t[8], st(If, f, 3, 0));
    assert_eq!(t[14], st(IfNot, t[13].c, 3, 0));
}

// spec FTEF-34.16: the NOT of `if (c ? a : !x)` writes the `?:`'s temporary, referenced by both
// arms, so the IFNOT keeps it
#[test]
fn an_ifnot_of_a_ternarys_not_keeps_the_not() {
    let p = fte_progs("float c, a, x, n;\nvoid() t = { if (c ? a : !x) n = 1; };\n");
    let x = global(&p, "x");
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[IfNot, StoreF, Goto, NotF, IfNot, StoreF, Done])
    );
    assert_eq!(t[3], st(NotF, x, 0, t[1].b));
    assert_eq!(t[4], st(IfNot, t[1].b, 2, 0));
}

// spec FTEF-34.16: id's qcc has no `shortenifs`; `if (!f)` stays NOT_F and IFNOT
#[test]
fn qcc_keeps_the_not_of_a_condition() {
    let p = tests::progs("float f, n;\nvoid() t = { if (!f) n = 1; };\n");
    let t = body(&p, "t");
    assert_eq!(opcodes(&t), ops(&[NotF, IfNot, StoreF, Done]));
}

// spec FTEF-34.9: a global's initialiser that is an expression is the value it folds to
#[test]
fn a_global_initialiser_is_its_folded_value() {
    let p = fte_progs("const float a = 2 * 3 + 1;\n");
    assert_eq!(global_words(&p, "a", 1), [7.0_f32.to_bits()]);
}

// spec FTEF-34.15: a constant whose initialiser folded is that value where it is named, so a
// later constant made from it folds too
#[test]
fn a_folded_constant_folds_where_it_is_named() {
    let p = fte_progs(
        "static const float A = 8;\nstatic const float P = 1<<A;\nstatic const float R = P - 1;\n\
         float(float x) g = { return x & R; };\n",
    );
    let value =
        |name: &str| f32::from_bits(p.globals[usize::try_from(global(&p, name)).unwrap()].bits());
    assert_eq!(value("P"), 256.0);
    assert_eq!(value("R"), 255.0);
}

// spec FTEF-34.18, FTE-24.3: under a target with `OP_SWITCH_F`, a switch is `SWITCH_F` of its
// value with its jump to the case table, each case `CASE` of its value and a range `CASERANGE` of
// its bounds, each with its jump, a jump back written as its unsigned low 16 bits
#[test]
fn an_fte_switch_is_written_with_its_operands() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nfloat g;\nvoid(float i) f = {\n\tswitch (i) {\n\tcase 0: g = 1; \
         break;\n\tcase 2 .. 4: g = 2; break;\n\tdefault: g = 3;\n\t}\n};\n",
    )
    .unwrap();
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let statements = &compiled.progs.statements;
    let find = |op| statements.iter().find(|s| s.op == number(op)).unwrap();
    let switch = find(qc_progs::Op::SwitchF);
    assert_ne!(switch.a, 0);
    assert_ne!(switch.b, 0);
    let case = find(qc_progs::Op::Case);
    assert_ne!(case.a, 0);
    assert_ne!(case.b, 0);
    let range = find(qc_progs::Op::Caserange);
    assert_ne!(range.a, 0);
    assert_ne!(range.b, 0);
    assert_ne!(range.c, 0);
}

// spec FTEF-34.9: an item of a global's aggregate initialiser that is an expression is folded at
// global scope, a vector array's `[0/256, 72/128]` its three floats
#[test]
fn an_aggregate_item_expression_is_folded() {
    let compiled = compile_fteqcc(
        "#pragma target fte\nvector g[2] = { [0/256, 72/128], [24/256, 1] };\nvoid() t = {};\n",
    )
    .unwrap();
    let p = &compiled.progs;
    let at = global(p, "g");
    let float = |i: i32| f32::from_bits(p.globals[usize::try_from(at + i).unwrap()].bits());
    assert_eq!([float(0), float(1), float(2)], [0.0, 0.5625, 0.0]);
    assert_eq!([float(3), float(4), float(5)], [0.093_75, 1.0, 0.0]);
}

// spec FTEF-34.19: an integer constant whose initialiser folded is its value wherever it is
// named, another constant's initialiser among them
#[test]
fn a_folded_integer_constant_is_its_value() {
    let source = "#pragma target fte\nint i;\nconst int A = 0x02000000i;\nconst int B = 1i;\n\
                  const int D = A | B;\nconst int E = D | 0x10i;\n\
                  void() f = { i = D | A; i = E | 4i; };\n";
    let progs = fte_progs(source);
    let t = body(&progs, "f");
    assert_eq!(names_of(source), ["STORE_I", "STORE_I"]);
    assert_eq!(words(&progs, t[0].a, 1), [0x0200_0001]);
    assert_eq!(words(&progs, t[1].a, 1), [0x0200_0015]);
}

// spec FTEF-34.20: a `const` local's constant value is its initial data, with no statement to
// store it; a value that is no constant is stored as the function runs
#[test]
fn a_constant_locals_constant_value_is_its_initial_data() {
    let head = "float x;\nvector v;\nstring s;\n";
    let progs = fte_progs(&format!(
        "{head}void() f = {{ const float a = 2; const float b = 2 * 3; \
         const vector c = [1, 2, 3]; const string d = \"abc\"; x = a; x = b; v = c; s = d; }};\n"
    ));
    let t = body(&progs, "f");
    assert_eq!(opcodes(&t), ops(&[StoreF, StoreF, StoreV, StoreS, Done]));
    assert_eq!(words(&progs, t[0].a, 1), [2.0_f32.to_bits()]);
    assert_eq!(words(&progs, t[1].a, 1), [6.0_f32.to_bits()]);
    assert_eq!(
        words(&progs, t[2].a, 3),
        [1.0_f32, 2.0, 3.0].map(f32::to_bits)
    );
    assert_eq!(
        string(&progs, i32::try_from(words(&progs, t[3].a, 1)[0]).unwrap()),
        "abc"
    );
    let stored = fte_progs(&format!(
        "{head}void() f = {{ const float a = x; x = a; }};\n"
    ));
    assert_eq!(opcodes(&body(&stored, "f")), ops(&[StoreF, StoreF, Done]));
}

// spec FTEF-34.1: under FTEQCC an empty body and a bare `return` from a function of no value
// lower to their statements; a body with a construct not covered yet is refused.
// spec FTEF-32.27: each argument is stored to its slot by its size, then the call.
// spec FTEF-34.2: `if` is the jump the check chose, and a `GOTO` past `else`.
// spec FTEF-26.2: an operand a constant leaves unchanged is the operator's value.
// spec FTEF-29.13: a store folds into the statement that made its value; a field's is through
// its address.
// spec FTEF-34.16: an `IFNOT` of a `NOT`'s temporary drops the `NOT` and is an `IF` of its
// operand.
// spec FTE-18.13: a call's value still live is copied out of `RETURN` before a later call.
// spec FTEF-21.28: a null is returned as the float 0.
// spec FTEF-27.26: `random()` with no target opcode is a call of the function.
// spec FTEF-34.3: `while`, `do` and `for` loop by their jumps; `break` and `continue` are
// `GOTO`s; `for`'s step is read before its body and its statements moved after it.
// spec FTE-6.4: a compound store to a field reads its right side, then the field.
// spec FTEF-30.4: `-e` is `0 - e` of its type, the zero made where it is.
// spec FTE-18.10: a bare `return` from a function of a value returns its `ret*` local.
// spec FTEF-24.2: a field of a field's entity, and a function read from a field, are loaded.
// spec FTEF-27.6: `&&` and `||` of other types than floats are `OP_AND_F` and `OP_OR_F` on a
// target that has no other.
// spec FTEF-27.21: a local initialised to a null is stored from the integer 0.
// spec FTEF-32.31: optional parameters left out and variadic arguments are passed as given.
// spec FTE-18.7: a parameter after the arguments is given its default: the definition's when
// called by name, else its type's.
// spec FTEF-30.3: `?:` stores each arm to one temporary, the first by its size.
// spec FTEF-26.4: an update by a constant that leaves its target unchanged stores it back.
// spec FTEF-27.9: a bit clear on a target with no store of its own is `a - (a & b)`.
#[test]
fn fteqcc_bodies_lower() {
    let report = fteqcc_report(
        b"float g; entity e; .float fl;\nvoid(float a, vector b) f = #1;\nvoid() empty = {};\n\
          void() rest = { if (g < 2) e.fl = g * 1; else g = e.fl + g; f(g - 1, '0 0 0'); g++; g--; g += 2; e.fl |= g; g &~= 4; e.fl &~= g; };\n\
          float(float x) r = #2;\nfloat() random = #7;\n\
          float() values = { local float a = r(1) + r(2); if (!r(a)) return 0; f(e.fl, '1 1 1'); \
          if (r(1)) a = random(); g = a = r(2); a = (a < 1) + g; \
          while (a < 3) { if (g) break; if (!e) continue; a = a + 1; } \
          do a = a - 1; while (!r(a)); return a + 1; };\n\
          void() bare = { return; };\nvoid(float a, float b = 3, vector c = '1 2 3') fd = #4;\n\
          .void(float a, float b = 2) td; void() calls = { f(g, '1 2 3'); f(1, '0 0 0'); fd(g); \
          fd(g, 1); e.td(1); };\n\
          void() other = { local _Bool b = g; };\n\
          void() arms = { g = g ? 1 : 2; g = g ? r(1) : r(2); g = r(g ? e.fl : g * 2); \
          f((e.fl), '0 0 0'); e.fl |= 0; g += 0; };\n\
          .entity own; .void() th; .void(float a) th2; void() n = {}; entity() spawn = #14;\n\
          vector v; float(float x) more = { g = 2 * 3 + g; g = -g; v = -v; e.th(); \
          e.own.th2(g); e.own.fl = g; e.own.fl = r(1); spawn().fl = r(3); f(g); e.th = n; \
          e.th2 = n; g == 1; if (e.th == n) return; while (1) { if (g) break; } \
          do { if (g) break; } while (1); while (0) g = 1; do g = 2; while (0); return -1; };\n\
          void(string s, optional float a, ...) va = #3; float FALSE = 0;\n\
          void() logic = { local float b = FALSE; local vector z = '0 0 0'; \
          if (g && e.th) b = 1; if (e || g) b = 2; va(\"a\"); va(\"a\", 1, e, z); \
          va(\"b\", (e.fl)); for (g = 0; g < 3; g++) e.fl = g; \
          for (float i = r(1), j = 0; !r(i); i += r(2), j++) { if (i) continue; if (j) break; } \
          for (;;) { if (g) break; } };\n"
    );
    assert_eq!((report.lowered, report.incomplete), (10, 0), "{report:?}");
    assert!(report.gaps.is_empty(), "{report:?}");
}

// spec FTEF-34.2: a constant condition is no test: the branch it never takes is generated
// and dropped, what it made kept; `if !(c)` of a float or a string tests `!c`, a constant's
// folded; any other's is `if not`.
// spec FTE-3.6: a string constant holds, a float is compared as one.
// spec FTEF-30.21: a vector under `ifvector` is tested by its `NOT_V`.
#[test]
fn conditions_lower() {
    let report = fteqcc_report(
        b"float g; entity e; .float fl; .string s; vector v; float TRUE = 1, FALSE = 0;
          float(float x) r = #1; vector() vr = #2;
          void() k = { if (1) g = 1; if (0) g = 2; if (TRUE) g = 3; else g = 4;           if (FALSE) g = 5; else g = 6; if not (0) g = 7; if (\"\") g = 8;           if !(0) g = 9; else g = 10; if !(3) g = 11;           if (0) { while (g) { if (g) break; g = r(g); } } else g = r(1);           while (g) { if (0) break; if (0) continue; if (1) continue; g = '1 2 3' * v; }           if (0) for (g = 0; g < 3; g++) g = r(2); };
          void() b = { if !(e.fl) g = 1; if !(e.s) g = 2; else g = 3; if !(r(1)) g = 4;           if !(e) g = 5; if !(g == 1) g = 6; if not (g) g = 7; if !(\"a\") g = 8; };
          void() vec = { if (v) g = 1; if !(v) g = 2; if (vr()) g = 3; while (v) g = 4;           if (r(1)) g = r(2); };
",
    );
    assert_eq!((report.lowered, report.incomplete), (3, 0), "{report:?}");
    assert!(report.gaps.is_empty(), "{report:?}");
}

// spec FTEF-34.5: a switch jumps to its table after the body, `OP_SWITCH_*` where the target
// has it, else a `GOTO` and each case compared; a `GOTO` past the table unless the body ends
// by jumping away and nothing lands after it.
// spec FTEF-34.18: `OP_CASE` names its value and `OP_CASERANGE` its bounds.
// spec FTE-3.7: a case at the end of the body lands there.
// spec FTEF-16.16: a case at any depth is the innermost switch's.
// spec FTE-3.6: a case a dropped branch recorded is forgotten.
#[test]
fn switches_lower_on_every_target() {
    for pragma in ["", "#pragma target fte"] {
        let source = format!(
            "{pragma}\nfloat g; entity e, world; string s; float(float x) r = #1;\n\
             void() a = {{ switch (g) {{ case 1: g = 2; break; case 0: g = 3; \
             case 4 .. 6: default: g = 4; }} }};\n\
             void() b = {{ switch (r(1)) {{ case 1: g = 2; break; case 4 .. 6: return; }} }};\n\
             void() c = {{ switch (s) {{ case \"a\": g = 1; break; case \"\": g = 2; \
             default: return; }} s = \"b\"; }};\n\
             void() d = {{ while (g) {{ switch (g) {{ case 1: continue; case 2: break; }} \
             g = 3; }} }};\n\
             void() f = {{ switch (g) {{ case 1: if (0) {{ case 2: g = 1; }} g = 2; }} }};\n\
             void() h = {{ switch (g) {{ case 1: if (g) return; }} }};\n\
             void() i = {{ switch (g) {{ case 1: return; case 2: return; }} }};\n\
             void() j = {{ switch (e) {{ case world: g = 1; return; default: }} }};\n\
             void() k = {{ switch (g) {{ case 1: g = 1; }} switch (g) {{ }} }};\n\
             void() m = {{ switch (r) {{ case r: g = 1; }} }};\n"
        );
        let report = fteqcc_report(source.as_bytes());
        assert_eq!(report.lowered, 10, "{pragma}: {report:?}");
    }
}

// spec FTEF-34.5: with no `OP_SWITCH_*` for its type, a switch of an integer compares each case by
// `OP_EQ_I` and each range by `OP_GE_I`, `OP_LE_I` and `OP_AND_I`; of a `__uint` by `OP_GE_U` and
// `OP_LE_U`, written as `OP_LE_U` of the operands swapped where the target lacks `OP_GE_U`; of a
// pointer by `OP_EQ_P`, `OP_EQ_E` where the target lacks it, as the pinned FTEQCC writes them
#[test]
fn switches_of_integers_and_pointers_compare_by_their_type() {
    let p = fte_progs(
        "#pragma target fte\nfloat g; int iv; __uint uv; float *fp, *fq;\n\
         void() a = { switch (iv) { case 1: g = 2; break; case 4 .. 6: g = 4; } };\n\
         void() b = { switch (uv) { case 4 .. 6: g = 4; } };\n\
         void() c = { switch (fp) { case fq: g = 2; break; } };\n",
    );
    let ops = |name: &str| -> Vec<u32> { body(&p, name).iter().map(|s| s.op).collect() };
    let op = |op: Op| u32::try_from(op.number()).unwrap();
    assert_eq!(
        ops("a"),
        [
            op(Op::Goto),
            op(Op::StoreF),
            op(Op::Goto),
            op(Op::StoreF),
            op(Op::Goto),
            op(Op::EqI),
            op(Op::IfI),
            op(Op::GeI),
            op(Op::LeI),
            op(Op::AndI),
            op(Op::IfI),
            op(Op::Done),
        ]
    );
    assert_eq!(
        ops("b"),
        [
            op(Op::Goto),
            op(Op::StoreF),
            op(Op::Goto),
            op(Op::LeU),
            op(Op::LeU),
            op(Op::AndI),
            op(Op::IfI),
            op(Op::Done),
        ]
    );
    assert_eq!(
        ops("c"),
        [
            op(Op::Goto),
            op(Op::StoreF),
            op(Op::Goto),
            op(Op::EqE),
            op(Op::IfI),
            op(Op::Done),
        ]
    );
}

// spec FTEF-34.1: `return e;` of another basic type than the function's is cast to it first; from
// a `void` function, or of the same basic type, it is returned as it is.
// spec FTEF-21.28: a null is returned as the zero vector from a function of a vector, written
// out or through a typedef, as the pinned FTEQCC writes it
#[test]
fn a_null_returned_through_a_typedef_of_vector_is_the_zero_vector() {
    let p = fte_progs(
        "typedef vector vec_t;\nvec_t() f = { return 0; };\nvector() v = { return 0; };\n",
    );
    let zero = tests::immediate_vector(&p, [0.0; 3]);
    for name in ["f", "v"] {
        assert_eq!(
            body(&p, name),
            [st(Return, zero, 0, 0), st(Done, 0, 0, 0)],
            "{name}"
        );
    }
}

// spec FTEF-21.28: a null is returned as the zero of a vector or a float.
#[test]
fn returns_of_other_types_lower() {
    let source = "float f; int i; typedef struct { int ix, iy; } s_t; s_t st;\n\
         float() t1 = { return 1i; }; float() t2 = { return i; }; int() t3 = { return f; };\n\
         float() t4 = { return f > 2; }; void() t5 = { return f; };\n\
         entity() t6 = { return 0; }; float() t7 = { return st.iy; };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 7, "{pragma}: {report:?}");
        assert!(report.gaps.is_empty(), "{pragma}: {report:?}");
    }
}

// spec FTEF-34.5: a case of another type than the switch's is converted to it where the table reads
// it, a constant made there, in an `OP_CASE`, an `OP_CASERANGE` or a comparison.
#[test]
fn converted_cases_lower() {
    let source = "enum : int { A, B, C }; entity self; .float state; float g;\n\
         void() t1 = { switch(self.state) { case A: g = 1; break; case C: g = 2; break; } };\n\
         void() t2 = { switch(self.state) { case B: g = 1; break; default: g = 3; } };\n\
         void() t3 = { switch(self.state) { case A..C: g = 1; } }; int iv, jv;\n\
         void() t4 = { switch(g) { case iv: g = 1; break; } };\n\
         void() t5 = { switch(g) { case iv..jv: g = 1; break; } };\n";
    for pragma in ["#pragma target standard", "#pragma target fte"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 5, "{pragma}: {report:?}");
        assert!(report.gaps.is_empty(), "{pragma}: {report:?}");
    }
}

// spec FTEF-34.21: `thinktime e : t;` is `OP_THINKTIME` where the target has it, and else the
// address of `e.nextthink`, `time + t` and the store through the address
#[test]
fn thinktime_sets_the_next_think() {
    let defs =
        "#pragma keyword enable thinktime\nentity self; .float nextthink; float time; float k;\n";
    let hexen2 = fte_progs(&format!(
        "#pragma target hexen2\n{defs}void() f = {{ thinktime self : k; }};\n"
    ));
    let (self_, k) = (global(&hexen2, "self"), global(&hexen2, "k"));
    let thinktime = qc_progs::Statement {
        op: u32::try_from(Op::Thinktime.number()).unwrap(),
        a: self_,
        b: k,
        c: 0,
    };
    assert_eq!(body(&hexen2, "f"), [thinktime, st(Done, 0, 0, 0)]);
    let id = fte_progs(&format!("{defs}void() f = {{ thinktime self : k; }};\n"));
    let statements = body(&id, "f");
    let used: Vec<u32> = statements.iter().map(|s| s.op).collect();
    assert_eq!(
        used,
        numbers([Op::Address, Op::AddF, Op::StorepF, Op::Done])
    );
    let (nextthink, time) = (global(&id, "nextthink"), global(&id, "time"));
    assert_eq!(
        (statements[0].a, statements[0].b),
        (global(&id, "self"), nextthink)
    );
    assert_eq!((statements[1].a, statements[1].b), (time, global(&id, "k")));
    assert_eq!(
        (statements[2].a, statements[2].b),
        (statements[1].c, statements[0].c)
    );
}
