// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-3 switch, case and default: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-3.

use qc_progs::Op;
use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{Done, EqF, Goto, If, IfNot, Return, StoreF};

use crate::ir::{Effect, Name};
use crate::tests::fixtures::body_statements::Module;
use crate::tests::{body, fte_progs, global, immediate, st};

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

// spec FTE-3.4: a switch jumps to its tests after the body, each case an EQ_F and IF back to
// its label, then a GOTO to `default`; `break` goes past the switch
#[test]
fn a_switch_tests_its_cases_after_its_body() {
    let p = fte_progs(
        "float a, b;\nvoid() t = { switch (a) { case 1: b = 1; break; default: b = 2; } };\n",
    );
    let (a, b) = (global(&p, "a"), global(&p, "b"));
    let (one, two) = (immediate(&p, 1.0), immediate(&p, 2.0));
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Goto, 5, 0, 0),
            st(StoreF, one, b, 0),
            st(Goto, 6, 0, 0),
            st(StoreF, two, b, 0),
            st(Goto, 4, 0, 0),
            st(EqF, a, one, t[5].c),
            st(If, t[5].c, -5, 0),
            st(Goto, -4, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-3.5: a call's value switched on is copied out of the return global before the jump to
// the tests, so a call in the body does not change what the cases test
#[test]
fn a_switch_holds_a_calls_value() {
    let p = fte_progs(
        "float() f = #1;\nvoid() g = #2;\nvoid() t = { switch (f()) { case 1: g(); break; } };\n",
    );
    let one = immediate(&p, 1.0);
    let t = body(&p, "t");
    assert_eq!(t[0].op, u32::from(Opcode::Call0.number()));
    assert_eq!(t[1], st(StoreF, 1, t[1].b, 0));
    assert_eq!(t[2].op, u32::from(Goto.number()));
    let test = t.iter().find(|s| s.op == u32::from(EqF.number())).unwrap();
    assert_eq!((test.a, test.b), (t[1].b, one));
}

// spec FTE-3.6: the branch a constant condition drops is compiled and its statements taken out
// again, so the accessor function its array store made stays, and a `break` in it is forgotten
#[test]
fn a_dropped_branch_keeps_the_accessor_it_made_and_loses_its_jumps() {
    let p = fte_progs(
        "void(string e) error = #10;\nfloat arr[4]; float d;\nvoid() t = { \
         while (d) { if (1) { d = 1; } else { arr[d] = 2; break; } } };\n",
    );
    let (d, set) = (global(&p, "d"), global(&p, "ArraySet*arr"));
    assert!(set > 0);
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(IfNot, d, 3, 0),
            st(StoreF, immediate(&p, 1.0), d, 0),
            st(Goto, -2, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-3.6: a `break` before a dropped branch stays, one in the dropped branch and a
// `continue` after it are forgotten, and a `case` label a dropped branch recorded is forgotten
// too, so the switch's test jumps to the kept body
#[test]
fn a_dropped_branchs_jumps_and_labels_are_forgotten_and_earlier_ones_kept() {
    let p = fte_progs(
        "float d;\nvoid() t = { while (d) { if (d) break; if (1) { d = 1; } else { break; \
         continue; } d = 2; } };\nvoid() u = { switch (d) { case 1: if (1) { d = 3; } else { \
         case 2: d = 4; } d = 5; } };\n",
    );
    let d = global(&p, "d");
    assert_eq!(
        body(&p, "t"),
        [
            st(IfNot, d, 6, 0),
            st(IfNot, d, 2, 0),
            st(Goto, 4, 0, 0),
            st(StoreF, immediate(&p, 1.0), d, 0),
            st(StoreF, immediate(&p, 2.0), d, 0),
            st(Goto, -5, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
    let u = body(&p, "u");
    let hit = u[4].c;
    assert_eq!(
        u,
        [
            st(Goto, 4, 0, 0),
            st(StoreF, immediate(&p, 3.0), d, 0),
            st(StoreF, immediate(&p, 5.0), d, 0),
            st(Goto, 3, 0, 0),
            st(EqF, d, immediate(&p, 1.0), hit),
            st(If, hit, -4, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-3.6: a constant condition makes no test: `while (1)` is its body and a GOTO back,
// `while (0)` a GOTO past the loop, `do ... while (1)` a GOTO back and `do ... while (0)`
// nothing, and `if` keeps the branch a constant selects with no jump
#[test]
fn a_constant_condition_makes_no_test() {
    let p = fte_progs(
        "float x;\n\
         void() t = { while (1) { x = 1; } };\n\
         void() u = { while (0) { x = 1; } x = 2; };\n\
         void() v = { do { x = 3; } while (1); do { x = 4; } while (0); x = 5; };\n\
         void() w = { if (1) x = 6; else x = 7; if (0) x = 8; else x = 9; };\n",
    );
    let x = global(&p, "x");
    let store = |f: f32| st(StoreF, immediate(&p, f), x, 0);
    assert_eq!(
        body(&p, "t"),
        [store(1.0), st(Goto, -1, 0, 0), st(Done, 0, 0, 0)]
    );
    assert_eq!(
        body(&p, "u"),
        [
            st(Goto, 3, 0, 0),
            store(1.0),
            st(Goto, -2, 0, 0),
            store(2.0),
            st(Done, 0, 0, 0)
        ]
    );
    assert_eq!(
        body(&p, "v"),
        [
            store(3.0),
            st(Goto, -1, 0, 0),
            store(4.0),
            store(5.0),
            st(Done, 0, 0, 0)
        ]
    );
    assert_eq!(body(&p, "w"), [store(6.0), store(9.0), st(Done, 0, 0, 0)]);
}

// spec FTE-3.6: `if` of a constant of any other type keeps a branch by the constant's word,
// a string immediate, the empty one too, and an initialised global string among them
#[test]
fn an_if_on_a_string_constant_keeps_a_branch() {
    let p = fte_progs(
        "float x; string S = \"a\"; entity E;\n\
         void() t = { if (\"a\") x = 1; else x = 2; if (S) x = 3; else x = 4; };\n\
         void() u = { if (\"\") x = 5; else x = 6; if (E) x = 7; else x = 8; };\n",
    );
    let x = global(&p, "x");
    let store = |f: f32| st(StoreF, immediate(&p, f), x, 0);
    assert_eq!(body(&p, "t"), [store(1.0), store(3.0), st(Done, 0, 0, 0)]);
    assert_eq!(
        body(&p, "u"),
        [
            store(5.0),
            st(IfNot, global(&p, "E"), 3, 0),
            store(7.0),
            st(Goto, 2, 0, 0),
            store(8.0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-3.7: no GOTO past a switch's tests after a body ending in a RETURN that no jump
// targets past, one after a body ending in a `break` another `break` jumps past, and one
// after an empty body
#[test]
fn a_switch_body_ending_in_a_jump_has_no_goto_past_the_tests() {
    let p = fte_progs(
        "float x;\n\
         float() t = { switch (x) { case 1: return 1; case 2: return 2; } return 0; };\n\
         void() u = { switch (x) { case 1: if (x) break; x = 1; break; case 2: x = 2; } x = 3; };\n\
         void() v = { switch (x) { } x = 4; };\n",
    );
    let x = global(&p, "x");
    let (one, two) = (immediate(&p, 1.0), immediate(&p, 2.0));
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Goto, 3, 0, 0),
            st(Return, one, 0, 0),
            st(Return, two, 0, 0),
            st(EqF, x, one, t[3].c),
            st(If, t[3].c, -3, 0),
            st(EqF, x, two, t[5].c),
            st(If, t[5].c, -4, 0),
            st(Return, immediate(&p, 0.0), 0, 0),
            st(Done, 0, 0, 0)
        ]
    );
    let u = body(&p, "u");
    assert_eq!(
        u,
        [
            st(Goto, 7, 0, 0),
            st(IfNot, x, 2, 0),
            st(Goto, 9, 0, 0),
            st(StoreF, one, x, 0),
            st(Goto, 7, 0, 0),
            st(StoreF, two, x, 0),
            st(Goto, 5, 0, 0),
            st(EqF, x, one, u[7].c),
            st(If, u[7].c, -7, 0),
            st(EqF, x, two, u[9].c),
            st(If, u[9].c, -5, 0),
            st(StoreF, immediate(&p, 3.0), x, 0),
            st(Done, 0, 0, 0)
        ]
    );
    assert_eq!(
        body(&p, "v"),
        [
            st(Goto, 2, 0, 0),
            st(Goto, 1, 0, 0),
            st(StoreF, immediate(&p, 4.0), x, 0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-3.8: `case 0:` tests the switched value itself with IFNOT, and the GOTO after the
// tests is made only for a `default`
#[test]
fn a_null_case_is_ifnot_and_only_a_default_gets_a_goto() {
    let p = fte_progs(
        "float x;\n\
         void() t = { switch (x) { case 0: x = 1; break; case 2: x = 2; } x = 3; };\n\
         void() u = { switch (x) { case 1: x = 1; break; default: x = 5; } x = 3; };\n",
    );
    let x = global(&p, "x");
    let store = |f: f32| st(StoreF, immediate(&p, f), x, 0);
    let t = body(&p, "t");
    assert_eq!(
        t,
        [
            st(Goto, 5, 0, 0),
            store(1.0),
            st(Goto, 6, 0, 0),
            store(2.0),
            st(Goto, 4, 0, 0),
            st(IfNot, x, -4, 0),
            st(EqF, x, immediate(&p, 2.0), t[6].c),
            st(If, t[6].c, -4, 0),
            store(3.0),
            st(Done, 0, 0, 0)
        ]
    );
    let u = body(&p, "u");
    assert_eq!(
        u,
        [
            st(Goto, 5, 0, 0),
            store(1.0),
            st(Goto, 6, 0, 0),
            store(5.0),
            st(Goto, 4, 0, 0),
            st(EqF, x, immediate(&p, 1.0), u[5].c),
            st(If, u[5].c, -5, 0),
            st(Goto, -4, 0, 0),
            store(3.0),
            st(Done, 0, 0, 0)
        ]
    );
}

// spec FTE-3.7: a body ending in `break` followed by an empty `case` label gets the `GOTO` past
// the tests, which the label then targets
#[test]
fn a_case_label_at_the_end_of_a_switch_body_keeps_the_goto_past_the_tests() {
    let p = fte_progs("float d;\nvoid() u = { switch (d) { case 2: d = 1; break; case 3: } };\n");
    let d = global(&p, "d");
    let u = body(&p, "u");
    let (a, b) = (u[4].c, u[6].c);
    assert_eq!(
        u,
        [
            st(Goto, 4, 0, 0),
            st(StoreF, immediate(&p, 1.0), d, 0),
            st(Goto, 6, 0, 0),
            st(Goto, 5, 0, 0),
            st(EqF, d, immediate(&p, 2.0), a),
            st(If, a, -4, 0),
            st(EqF, d, immediate(&p, 3.0), b),
            st(If, b, -4, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTE-3.6, FTEF-31.9: a constant vector's component is a constant, so an `if` of it keeps
// only the branch it selects, as the pinned FTEQCC compiles `if (('0 0.245 3').x)` and
// `if (('0 0.245 3').y)` (2026-11-04)
#[test]
fn an_if_of_a_constant_vectors_component_keeps_one_branch() {
    let p = fte_progs(
        "float gf0;\nvoid() t = { if (('0 0.245 3').x) { gf0 = 7; } else { gf0 = 1; } };\n\
         void() u = { if (('0 0.245 3').y) { gf0 = 8; } else { gf0 = 2; } };\n",
    );
    let gf0 = global(&p, "gf0");
    assert_eq!(
        body(&p, "t"),
        [st(StoreF, immediate(&p, 1.0), gf0, 0), st(Done, 0, 0, 0)]
    );
    assert_eq!(
        body(&p, "u"),
        [st(StoreF, immediate(&p, 8.0), gf0, 0), st(Done, 0, 0, 0)]
    );
}

// spec FTE-3.6: a `case` whose first statement is an `if` a constant condition drops keeps its
// label, which is before the dropped statements: only a label among them is forgotten
#[test]
fn a_case_before_a_dropped_branch_keeps_its_label() {
    let p = fte_progs(
        "float d, g; vector a, b;\n\
         void() t = { switch (d) { case 1: g = 1; break; case 2: if ((a == b) && 0) { g = 3; } \
         g = 2; break; } };\n",
    );
    let t = body(&p, "t");
    let tests = t
        .iter()
        .filter(|s| s.op == u32::from(EqF.number()) && s.a == global(&p, "d"))
        .count();
    assert_eq!(tests, 2, "a test for each case: {t:?}");
}
