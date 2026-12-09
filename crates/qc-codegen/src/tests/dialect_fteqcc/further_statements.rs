// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEF-18 Further statements, terms and frame macros: the tests that pin `docs/spec/dialect-fteqcc.md`, section FTEF-18.

use qc_progs::Statement;
use qc_progs::opcode::Opcode;
use qc_progs::opcode::Opcode::{Done, StoreF};

use crate::tests::fixtures::fteqcc::{names_in, numbers};
use crate::tests::fixtures::lowering::fteqcc_report;
use crate::tests::fixtures::states::states;
use crate::tests::{body, compile_fteqcc, fte_progs, function, global, immediate, st, string};

// spec FTEF-18.5: `a = b, c;` stores `b` and then reads `c`, whose value is discarded
#[test]
fn a_sequence_runs_each_expression_in_turn() {
    let p = fte_progs("float a, b, c;\nfloat() f = #1;\nvoid() t = { a = b, f(); };\n");
    let t = body(&p, "t");
    assert_eq!(t[0], st(StoreF, global(&p, "b"), global(&p, "a"), 0));
    assert_eq!(t[1], st(Opcode::Call0, global(&p, "f"), 0, 0));
}

// spec FTEF-18.2, FTEF-18.39: a function defined in another's body takes the record after the
// outer function's, with no name; its statements follow the outer function's DONE, and the local
// is stored with its number when the outer function runs, its own word left 0
#[test]
fn a_nested_function_follows_its_outer_function() {
    let p = fte_progs("void() a = #1;\nvoid() t = { void() g = { a(); }; g(); };\n");
    let outer = p
        .functions
        .iter()
        .position(|f| string(&p, f.s_name) == "t")
        .unwrap();
    let inner = outer + 1;
    let record = &p.functions[inner];
    assert_eq!(string(&p, record.s_name), "");
    let t = body(&p, "t");
    let g = t[0].b;
    let number = u32::try_from(inner).unwrap();
    assert_eq!(p.globals[usize::try_from(t[0].a).unwrap()].bits(), number);
    assert_eq!(p.globals[usize::try_from(g).unwrap()].bits(), 0);
    assert_eq!(
        t,
        [
            st(Opcode::StoreFnc, t[0].a, g, 0),
            st(Opcode::Call0, g, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
    let first = usize::try_from(record.first_statement).unwrap();
    assert_eq!(
        first,
        usize::try_from(function(&p, "t").first_statement).unwrap() + 3
    );
    assert_eq!(
        p.statements[first..first + 2],
        [st(Opcode::Call0, global(&p, "a"), 0, 0), st(Done, 0, 0, 0)]
    );
}

// spec FTEF-18.39: nested functions take their records in the order FTEQCC reads them, a
// nested function's own after it and before its outer function's next one
#[test]
fn nested_functions_are_numbered_in_reading_order() {
    let p = fte_progs(concat!(
        "void() a = #1;\n",
        "void() t = { void() g = { void() h = { a(); }; h(); }; void() k = { a(); }; k(); g(); };\n",
        "void() u = {};\n",
    ));
    let names: Vec<String> = p.functions.iter().map(|f| string(&p, f.s_name)).collect();
    let outer = names.iter().position(|n| n == "t").unwrap();
    assert_eq!(names[outer + 1..], ["", "", "", "u"]);
    let t = body(&p, "t");
    // `g` is the record after `t`, `k` the one after `g`'s own `h`.
    let constant = |s: &Statement| p.globals[usize::try_from(s.a).unwrap()].bits();
    assert_eq!(constant(&t[0]), u32::try_from(outer + 1).unwrap());
    assert_eq!(constant(&t[1]), u32::try_from(outer + 3).unwrap());
    let firsts: Vec<i32> = p.functions[outer..outer + 5]
        .iter()
        .map(|f| f.first_statement)
        .collect();
    assert!(firsts.windows(2).all(|w| w[0] < w[1]), "{firsts:?}");
}

// spec FTEF-18.39: a static nested function keeps its name, and its local's word holds its number
// with no store
#[test]
fn a_static_nested_function_is_named_and_initialised() {
    let p = fte_progs("void() a = #1;\nvoid() t = { static void() g = { a(); }; g(); };\n");
    let outer = p
        .functions
        .iter()
        .position(|f| string(&p, f.s_name) == "t")
        .unwrap();
    assert_eq!(string(&p, p.functions[outer + 1].s_name), "g");
    let t = body(&p, "t");
    assert_eq!(t[0].op, u32::from(Opcode::Call0.number()));
    assert_eq!(
        p.globals[usize::try_from(t[0].a).unwrap()].bits(),
        u32::try_from(outer + 1).unwrap()
    );
}

// spec FTEF-18.39: a nested function that only `#pragma defaultstatic` makes static is written
// as one written `static` is (FTEF-21.14: `isstatic=defaultstatic`)
#[test]
fn a_defaultstatic_nested_function_is_written_as_a_static_one() {
    let written = fte_progs("void() a = #1;\nvoid() t = { static void() g = { a(); }; g(); };\n");
    let defaulted = fte_progs(
        "#pragma defaultstatic 1\nvoid() a = #1;\nvoid() t = { void() g = { a(); }; g(); };\n",
    );
    assert_eq!(written.statements, defaulted.statements);
    assert_eq!(written.globals, defaulted.globals);
}

// spec FTEF-18.5, FTE-18.13: `a, b` reads `a`, discards it, and is `b`, so a call's value on
// the left is freed and no later call copies it out of the return global
#[test]
fn a_comma_discards_its_left_call() {
    let p = fte_progs(
        "float() g = #1;\nvoid(float x) h = #2;\nfloat a;\nvoid() t = { h((g(), a)); };\n",
    );
    let (a, g, h) = (global(&p, "a"), global(&p, "g"), global(&p, "h"));
    assert_eq!(
        body(&p, "t"),
        [
            st(Opcode::Call0, g, 0, 0),
            st(StoreF, a, 4, 0),
            st(Opcode::Call1, h, 0, 0),
            st(Done, 0, 0, 0),
        ]
    );
}

// spec FTEF-18.7: `return = e;` stores the value to the `ret*` local, by the store of the
// return type or folded into the statement that made it, and does not return; a bare
// `return;` and the body's end then return the local (FTE-18.10). The opcodes are the pinned
// FTEQCC's for these bodies (`-Tid`), recorded on 2026-11-21
// spec FTEF-34.1: `return = e;` stores a value of another type with no cast
#[test]
fn return_equals_stores_the_value_the_function_returns() {
    use qc_progs::Op::{AddF, MulF, Return, StoreEnt, StoreF, StoreS, StoreV};
    let progs = compile_fteqcc(
        "entity world;\n\
         float(float x) d_pick = { return = 4; return; };\n\
         float() d_str = { local string s; s = \"a\"; return = s; };\n\
         float() d_wide = { local vector v; v = '1 2 3'; return = v; };\n\
         vector() d_narrow = { local float f; f = 2; return = f; };\n\
         float() d_ent = { local entity e; e = world; return = e; return; };\n\
         float(float x) d_end = { return = x + 1; };\n\
         vector() d_vec = { return = '1 2 3'; return; };\n\
         float(float x) d_twice = { return = 1; if (x) return = x * 2; };\n\
         float(float x) d_early = { return = 1; if (x) return 9; };\n\
         struct T3 { float a; float b; float c; };\nT3 gt;\n\
         T3() d_struct = { local T3 t; t = gt; return = t; };\n",
    )
    .unwrap()
    .progs;
    let ops = |name: &str| -> Vec<u32> {
        let mut ops: Vec<u32> = body(&progs, name).iter().map(|s| s.op).collect();
        ops.pop();
        ops
    };
    assert_eq!(ops("d_pick"), numbers([StoreF, Return, Return]));
    assert_eq!(ops("d_end"), numbers([AddF, Return]));
    assert_eq!(ops("d_vec"), numbers([StoreV, Return, Return]));
    // FTEF-34.1: a value of another type is stored with no cast, by the return type's store.
    assert_eq!(ops("d_str"), numbers([StoreS, StoreF, Return]));
    assert_eq!(ops("d_wide"), numbers([StoreV, StoreF, Return]));
    assert_eq!(ops("d_narrow"), numbers([StoreF, StoreV, Return]));
    assert_eq!(ops("d_ent"), numbers([StoreEnt, StoreF, Return, Return]));
    // A struct is stored whole, by its size's store.
    assert_eq!(ops("d_struct"), numbers([StoreV, StoreV, Return]));
    let if_not = u32::from(Opcode::IfNot as u16);
    let [store, mul, ret] = numbers([StoreF, MulF, Return])[..] else {
        panic!("three opcodes");
    };
    assert_eq!(ops("d_twice"), [store, if_not, mul, ret]);
    assert_eq!(ops("d_early"), [store, if_not, ret, ret]);
    // The store's target is what both returns return, and the folded sum's result too.
    let pick = body(&progs, "d_pick");
    assert_eq!((pick[1].a, pick[2].a), (pick[0].b, pick[0].b));
    let end = body(&progs, "d_end");
    assert_eq!(end[1].a, end[0].c);
    // An early `return e;` returns its own value, the end the local.
    let early = body(&progs, "d_early");
    assert_ne!(early[2].a, early[0].b);
    assert_eq!(early[3].a, early[0].b);
}

// spec FTEF-18.31: `until (e) s` repeats `s` while `e` is false, and `do s until (e);` loops
// back while `e` is false; a constant test is no test (FTEF-34.3). FTEQCC's output for this
// body under `#pragma target fte`.
#[test]
fn until_loops_repeat_while_their_test_fails() {
    let p = fte_progs(
        "#pragma target fte\n#pragma keyword enable until\nfloat g;\n\
         void() t = { until (g) g = 1; do g = 2; until (g); until (1) g = 3; \
         until (0) { if (g) break; } do g = 4; until (0); do g = 5; until (1); };\n",
    );
    let number = |op: qc_progs::Op| u32::try_from(op.number()).unwrap();
    let g = global(&p, "g");
    let statements = body(&p, "t");
    let shape: Vec<(u32, i32, i32)> = statements.iter().map(|s| (s.op, s.a, s.b)).collect();
    // A backward jump is its 16-bit word: -2 is 65534.
    let back = |n: i32| 0x1_0000 - n;
    assert_eq!(
        shape,
        [
            (number(qc_progs::Op::IfF), g, 3),
            (number(qc_progs::Op::StoreF), immediate(&p, 1.0), g),
            (number(qc_progs::Op::Goto), back(2), 0),
            (number(qc_progs::Op::StoreF), immediate(&p, 2.0), g),
            (number(qc_progs::Op::IfnotF), g, back(1)),
            (number(qc_progs::Op::Goto), 3, 0),
            (number(qc_progs::Op::StoreF), immediate(&p, 3.0), g),
            (number(qc_progs::Op::Goto), back(2), 0),
            (number(qc_progs::Op::IfnotF), g, 2),
            (number(qc_progs::Op::Goto), 2, 0),
            (number(qc_progs::Op::Goto), back(2), 0),
            (number(qc_progs::Op::StoreF), immediate(&p, 4.0), g),
            (number(qc_progs::Op::Goto), back(1), 0),
            (number(qc_progs::Op::StoreF), immediate(&p, 5.0), g),
            (number(qc_progs::Op::Done), 0, 0),
        ]
    );
}

// spec FTEF-18.43: a frame cycle is the target's `OP_CSTATE`, else the frame moved on within
// its range each way its frames may run, `cycle_wrapped` set when it wraps, then `OP_STATE`.
#[test]
fn frame_cycles_lower_on_every_target() {
    for (pragma, wrapped) in [
        ("", ""),
        ("", "float cycle_wrapped;"),
        ("#pragma target fte", ""),
    ] {
        let source = format!(
            "{pragma}\nentity self; .float frame; .void() think; .float nextthink; float time;\n\
             float g, h; {wrapped}\n\
             void a(void) [++ 1..4] {{ time = 1; }}\nvoid b(void) [-- 4..1] {{ }}\n\
             void c(void) [++ 4..1] {{ }}\nvoid d(void) [++ g..h] {{ }}\n\
             void e(void) [-- 2..2] {{ }}\n"
        );
        let report = fteqcc_report(source.as_bytes());
        assert_eq!(report.lowered, 5, "{pragma} {wrapped}: {report:?}");
    }
}

// spec FTEF-18.2: a nested function's number is stored to its local each time the function
// runs, a `static` local's by no statement.
#[test]
fn nested_functions_lower() {
    let source = "float g;\n\
         void() t = { static void() inner = { g = 2; }; inner(); \
         void(float x) k = { g = x; }; k(3); };\n";
    let report = fteqcc_report(source.as_bytes());
    assert_eq!(report.lowered, 1, "{report:?}");
}

// spec FTEF-18.5: `a, b` discards `a`, freeing a call's value, and is `b`'s value.
#[test]
fn commas_lower() {
    let source = "float g; float(float x) r = #9; void(float x) h = #10;\n\
         void() t1 = { g = (r(1), 2); h((r(1), g)); g = (g = 1, g + 1); g = (g++, g); };\n\
         void() t2 = { g; 2; g == 1; -g; !g; };\n";
    for pragma in ["#pragma target fte", "#pragma target standard"] {
        let report = fteqcc_report(format!("{pragma}\n{source}").as_bytes());
        assert_eq!(report.lowered, 2, "{pragma}: {report:?}");
    }
}

// spec FTEF-18.31: an `until` loop repeats while its test fails, `while` and `do` alike.
#[test]
fn until_loops_lower() {
    let report = fteqcc_report(
        b"#pragma keyword enable until\nfloat g;\n\
          void() t = { until (g) g = 1; do g = 2; until (g); until (1) g = 3; \
          until (0) { if (g) break; } do g = 4; until (0); do g = 5; until (1); };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
}

// spec FTEF-18.3: a state header is `OP_STATE` of its frame and think function, the opcode the
// check emitted it as.
#[test]
fn state_headers_lower() {
    let report = fteqcc_report(
        b"entity self; .float frame; .void() think; .float nextthink; float time;\n\
          void() n; void() t = [1, n] { time = 1; };\n",
    );
    assert_eq!((report.lowered, report.incomplete), (1, 0), "{report:?}");
    assert!(report.gaps.is_empty(), "{report:?}");
}

/// Each jump of `body` with where it lands, as an offset from the jump.
fn jumps(body: &[Statement], names: &[&str]) -> Vec<(usize, i32)> {
    let mut out = Vec::new();
    for (at, (statement, name)) in body.iter().zip(names).enumerate() {
        match *name {
            "IFNOT" | "IF" => out.push((at, statement.b)),
            "GOTO" => out.push((at, statement.a)),
            _ => {}
        }
    }
    out
}

// spec FTEF-18.41: a state header is `OP_STATE` of its frame and next function
#[test]
fn a_literal_header_is_one_state() {
    let p = states("void() g = [1, a] {};\n");
    assert_eq!(names_in(&p, "g"), ["STATE"]);
    let g = body(&p, "g");
    assert_eq!((g[0].a, g[0].b), (immediate(&p, 1.0), global(&p, "a")));
}

// spec FTEF-18.41: a frame that is an expression is generated first, so `[f + 1, a]` is `ADD_F`
// then `STATE`; the statement `__state [frame, next];` generates the same where it stands
#[test]
fn an_expression_frame_is_generated_before_the_state() {
    let p =
        states("void() g = [f + 1, a] {};\nvoid() h = { f = 3; __state [f + 1, a]; f = 4; };\n");
    assert_eq!(names_in(&p, "g"), ["ADD_F", "STATE"]);
    let g = body(&p, "g");
    assert_eq!((g[0].a, g[0].b), (global(&p, "f"), immediate(&p, 1.0)));
    assert_eq!((g[1].a, g[1].b), (g[0].c, global(&p, "a")));
    assert_eq!(names_in(&p, "h"), ["STORE_F", "ADD_F", "STATE", "STORE_F"]);
}

// spec FTEF-18.42: a forwards cycle on a target without `OP_CSTATE` sets a frame outside the
// range to its start, else moves it on by one and back to the start past the end
#[test]
fn a_forwards_cycle_is_emulated() {
    let p = states("void() c = [++ 1 .. 5] {};\n");
    let names = names_in(&p, "c");
    assert_eq!(
        names,
        [
            "LOADF_F", "LT_F", "GT_F", "OR_F", "IFNOT", "STORE_F", "GOTO", "ADD_F", "GT_F",
            "IFNOT", "STORE_F", "STATE"
        ]
    );
    let c = body(&p, "c");
    assert_eq!(jumps(&c, &names), [(4, 3), (6, 5), (9, 2)]);
    let frame = c[0].c;
    assert_eq!((c[0].a, c[0].b), (global(&p, "self"), global(&p, "frame")));
    assert_eq!((c[1].a, c[1].b), (frame, immediate(&p, 1.0)));
    assert_eq!((c[2].a, c[2].b), (frame, immediate(&p, 5.0)));
    assert_eq!((c[5].a, c[5].b), (immediate(&p, 1.0), frame));
    assert_eq!((c[7].a, c[7].b, c[7].c), (frame, immediate(&p, 1.0), frame));
    assert_eq!((c[11].a, c[11].b), (frame, global(&p, "c")));
}

// spec FTEF-18.42: a backwards `(W)` cycle reads `weaponframe`, steps down, and is written as
// `OP_WSTATE`'s stores, `nextthink` at the engine's 0.1
// spec FTEF-14.88: `OP_WSTATE`, which no engine has, sets `weaponframe`, `think` and
// `nextthink = time + 1/rate`
#[test]
fn a_backwards_weapon_cycle_is_emulated() {
    let p = states("void() dd = [-- (W) 5 .. 1] {};\n");
    let names = names_in(&p, "dd");
    assert_eq!(
        names,
        [
            "LOADF_F",
            "GT_F",
            "LT_F",
            "OR_F",
            "IFNOT",
            "STORE_F",
            "GOTO",
            "SUB_F",
            "LT_F",
            "IFNOT",
            "STORE_F",
            "FLDADDRESS",
            "STOREP_F",
            "FLDADDRESS",
            "STOREP_FNC",
            "ADD_F",
            "FLDADDRESS",
            "STOREP_F"
        ]
    );
    let dd = body(&p, "dd");
    assert_eq!(jumps(&dd, &names), [(4, 3), (6, 5), (9, 2)]);
    assert_eq!(dd[0].b, global(&p, "weaponframe"));
    assert_eq!(dd[11].b, global(&p, "weaponframe"));
    assert_eq!(dd[13].b, global(&p, "think"));
    assert_eq!(dd[14].a, global(&p, "dd"));
    assert_eq!(
        (dd[15].a, dd[15].b),
        (global(&p, "time"), immediate(&p, 0.1))
    );
    assert_eq!(dd[16].b, global(&p, "nextthink"));
}

// spec FTEF-18.42: frames that are not both constants test the direction at run time and
// generate both directions
#[test]
fn a_cycle_of_unknown_direction_generates_both() {
    let p = states("void() e = [++ f .. 5] {};\n");
    let names = names_in(&p, "e");
    assert_eq!(
        names,
        [
            "LOADF_F", "GE_F", "IFNOT", "LT_F", "GT_F", "OR_F", "IFNOT", "STORE_F", "GOTO",
            "ADD_F", "GT_F", "IFNOT", "STORE_F", "GOTO", "GT_F", "LT_F", "OR_F", "IFNOT",
            "STORE_F", "GOTO", "SUB_F", "LT_F", "IFNOT", "STORE_F", "STATE"
        ]
    );
    let e = body(&p, "e");
    assert_eq!(
        jumps(&e, &names),
        [
            (2, 12),
            (6, 3),
            (8, 16),
            (11, 2),
            (13, 11),
            (17, 3),
            (19, 5),
            (22, 2)
        ]
    );
    assert_eq!((e[1].a, e[1].b), (immediate(&p, 5.0), global(&p, "f")));
}

// spec FTEF-18.42: with `cycle_wrapped` defined, it is set to 0 after the frame is read and to
// 1 when the frame goes back to the start
#[test]
fn a_cycle_sets_cycle_wrapped_when_it_is_defined() {
    let p = states("float cycle_wrapped;\nvoid() c = [++ 1 .. 5] {};\n");
    let names = names_in(&p, "c");
    assert_eq!(
        names,
        [
            "LOADF_F", "STORE_F", "LT_F", "GT_F", "OR_F", "IFNOT", "STORE_F", "GOTO", "ADD_F",
            "GT_F", "IFNOT", "STORE_F", "STORE_F", "STATE"
        ]
    );
    let c = body(&p, "c");
    let wrapped = global(&p, "cycle_wrapped");
    assert_eq!((c[1].a, c[1].b), (immediate(&p, 0.0), wrapped));
    assert_eq!((c[12].a, c[12].b), (immediate(&p, 1.0), wrapped));
    assert_eq!(jumps(&c, &names), [(5, 3), (7, 6), (10, 3)]);
}

// spec FTEF-18.42: a target with `OP_CSTATE` writes the cycle as that one opcode
#[test]
fn a_cycle_is_cstate_where_the_target_has_it() {
    let p =
        states("#pragma target fte\nvoid() c = [++ 1 .. 5] {};\nvoid() w = [++ (W) 2 .. 3] {};\n");
    assert_eq!(names_in(&p, "c"), ["CSTATE"]);
    let c = body(&p, "c");
    assert_eq!((c[0].a, c[0].b), (immediate(&p, 1.0), immediate(&p, 5.0)));
    assert_eq!(names_in(&p, "w"), ["CWSTATE"]);
}

// spec FTEF-18.42: a cycle in a module with no `self` cannot be emulated, and the function is
// not compiled
#[test]
fn a_cycle_without_self_is_not_compiled() {
    let source = ".float frame;\nvoid() c = [++ 1 .. 5] {};\n";
    assert!(compile_fteqcc(source).is_err());
}

// spec FTEF-18.23: a label stands at the next statement, written `name:` or `:name`; FTEF-34.12:
// a `goto` jumps to it, before or after
#[test]
fn goto_jumps_to_its_label() {
    let out = fte_progs(
        "float x;\nvoid() f = {\n\tgoto b;\n\t:a\n\tx = 1;\n\tb:\n\tx = 2;\n\tgoto a;\n};\n",
    );
    let f = body(&out, "f");
    assert_eq!(f[0], st(Opcode::Goto, 2, 0, 0));
    assert_eq!(f[3], st(Opcode::Goto, -2, 0, 0));
    assert_eq!(f[4], st(Done, 0, 0, 0));
}

// spec FTEF-18.23: of two labels of one name the first is kept
#[test]
fn goto_takes_the_first_label_of_its_name() {
    let out = fte_progs("float x;\nvoid() f = {\n\t:a\n\tx = 1;\n\t:a\n\tx = 2;\n\tgoto a;\n};\n");
    assert_eq!(body(&out, "f")[2], st(Opcode::Goto, -2, 0, 0));
}
