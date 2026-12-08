// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-2 for loops: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-2.

use qc_progs::opcode::Opcode::{AddF, Done, Goto, If, IfNot, Lt, StoreF};

use crate::lower;
use crate::tests::fixtures::fteqcc::{opcodes, ops};
use crate::tests::fixtures::lowering::index;
use crate::tests::{body, fte_progs, st};

// spec FTE-2.1: a `for` loop's declaration, its condition tested by IFNOT past the loop, its
// step, and GOTO back to the condition; the step `i++`, whose value is not read, is one ADD_F
// (FTEF-29.13), as the pinned FTEQCC writes it
#[test]
fn a_for_loop_tests_its_condition() {
    let p = fte_progs("float n;\nvoid() t = { for (float i = 0; i < 3; i++) n = i; };\n");
    let t = body(&p, "t");
    assert_eq!(
        opcodes(&t),
        ops(&[StoreF, Lt, IfNot, StoreF, AddF, Goto, Done])
    );
    assert_eq!(t[2].b, 4);
    assert_eq!(t[5].a, -4);
    assert_eq!((t[4].a, t[4].c), (t[0].b, t[0].b), "i is stepped in place");
}

// spec FTE-2.4: `break` is a GOTO past the loop and `continue` a GOTO to its step
#[test]
fn break_and_continue_leave_and_restart_a_loop() {
    let p = fte_progs(
        "float n;\nvoid() t = { for (;;) { break; } };\nvoid() u = { for (;; n++) { continue; } };\n",
    );
    assert_eq!(
        body(&p, "t"),
        [st(Goto, 2, 0, 0), st(Goto, -1, 0, 0), st(Done, 0, 0, 0)]
    );
    // FTEF-29.13: the step `n++` is one ADD_F, as the pinned FTEQCC writes it.
    let u = body(&p, "u");
    assert_eq!(opcodes(&u), ops(&[Goto, AddF, Goto, Done]));
    assert_eq!((u[0].a, u[2].a), (1, -2));
}

// spec FTE-2.4: `continue` in a switch in a loop goes to the loop, not the switch
#[test]
fn continue_in_a_switch_belongs_to_the_loop() {
    let p = fte_progs("float a;\nvoid() t = { while (a) { switch (a) { case 1: continue; } } };\n");
    let t = body(&p, "t");
    // IFNOT a, the switch's GOTO to its tests, then the `continue`'s GOTO to the loop's top.
    assert_eq!(t[2], st(Goto, -2, 0, 0));
}

// spec FTE-2.4: `continue` in a switch in a `do` loop goes to the loop's condition
#[test]
fn continue_in_a_switch_in_a_do_loop_belongs_to_the_loop() {
    let p =
        fte_progs("float a;\nvoid() t = { do { switch (a) { case 1: continue; } } while (a); };\n");
    let t = body(&p, "t");
    let condition = t
        .iter()
        .rposition(|s| s.op == u32::from(If.number()))
        .unwrap();
    // The `continue` after the switch's GOTO to its tests jumps to the condition.
    assert_eq!(t[1], st(Goto, i32::try_from(condition).unwrap() - 1, 0, 0));
}

// spec FTE-2.1: `for` is FTEQCC's, which `qcc` reports and has no statements of.
#[test]
fn a_construct_qcc_has_no_statements_of_is_unwritable() {
    let index = index("float g;\nvoid() t = { for (g = 0; g < 2; g = g + 1) g = 1; };\n");
    let typed = index
        .definitions()
        .find_map(|(id, _)| index.body(id))
        .unwrap();
    assert_eq!(
        lower::vanilla(typed.tree(), lower::Recovery::Refuse),
        Err(crate::Internal::Unwritable)
    );
}
