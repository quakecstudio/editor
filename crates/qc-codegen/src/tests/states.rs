// SPDX-License-Identifier: GPL-3.0-or-later

//! FTEQCC's state functions: `[frame, next]` headers, frame cycles and `#pragma framerate`
//! (FTEF-14.88, FTEF-18.41 to FTEF-18.43). Each expected body is the pinned FTEQCC's (`fteqcc
//! -Tid`) for the same source, statement for statement and jump for jump; only the numbers of
//! the temporaries differ, and the tests read those from the statements that make them.

use qc_progs::{ProgsFile, Statement};

use super::fteqcc::names_in;
use super::{body, compile_fteqcc, fte_progs, global, immediate};

/// The globals and fields a state function reads.
const ENTITY: &str = "entity self; float time; .float frame, nextthink, weaponframe;\n\
                      .void() think; float f;\nvoid() a = {};\n";

fn states(source: &str) -> ProgsFile {
    fte_progs(&format!("{ENTITY}{source}"))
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

// spec FTEF-14.88: under `#pragma framerate 20` a state sets `frame`, `think` and `nextthink =
// time + 0.05` itself; at 10, Quake's own rate, it is `OP_STATE` again
#[test]
fn a_frame_rate_other_than_the_engines_writes_the_state_out() {
    let p = states(
        "#pragma framerate 20\nvoid() g = [2, a] {};\nvoid() h = [++ 1 .. 5] {};\n\
         #pragma framerate 10\nvoid() i = [2, a] {};\n",
    );
    assert_eq!(
        names_in(&p, "g"),
        [
            "FLDADDRESS",
            "STOREP_F",
            "FLDADDRESS",
            "STOREP_FNC",
            "ADD_F",
            "FLDADDRESS",
            "STOREP_F"
        ]
    );
    let g = body(&p, "g");
    assert_eq!((g[0].a, g[0].b), (global(&p, "self"), global(&p, "frame")));
    assert_eq!((g[1].a, g[1].b), (immediate(&p, 2.0), g[0].c));
    assert_eq!((g[3].a, g[3].b), (global(&p, "a"), g[2].c));
    assert_eq!((g[4].a, g[4].b), (global(&p, "time"), immediate(&p, 0.05)));
    assert_eq!(
        (g[5].b, g[6].a, g[6].b),
        (global(&p, "nextthink"), g[4].c, g[5].c)
    );
    let h = names_in(&p, "h");
    assert_eq!(h.len(), 18);
    assert_eq!(
        &h[11..],
        [
            "FLDADDRESS",
            "STOREP_F",
            "FLDADDRESS",
            "STOREP_FNC",
            "ADD_F",
            "FLDADDRESS",
            "STOREP_F"
        ]
    );
    assert_eq!(names_in(&p, "i"), ["STATE"]);
}

// spec FTEF-14.88: on a Hexen II target the engine's rate is 20, so 20 keeps `OP_STATE` and 10
// writes the state out at 0.1
#[test]
fn hexen2s_engine_rate_is_20() {
    let p = states(
        "#pragma target h2\n#pragma framerate 20\nvoid() g = [2, a] {};\n\
         #pragma framerate 10\nvoid() i = [2, a] {};\n",
    );
    assert_eq!(names_in(&p, "g"), ["STATE"]);
    let i = body(&p, "i");
    assert_eq!(names_in(&p, "i").len(), 7);
    assert_eq!(i[4].b, immediate(&p, 0.1));
}

// spec FTEF-18.42: a cycle in a module with no `self` cannot be emulated, and the function is
// not compiled
#[test]
fn a_cycle_without_self_is_not_compiled() {
    let source = ".float frame;\nvoid() c = [++ 1 .. 5] {};\n";
    assert!(compile_fteqcc(source).is_err());
}
