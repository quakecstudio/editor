// SPDX-License-Identifier: GPL-3.0-or-later

//! FTE-22 Name resolution: the tests that pin `docs/spec/dialect-fteqcc-rerelease.md`, section FTE-22.

use qc_progs::opcode::Opcode::StoreF;

use crate::tests::{body, fte_progs, global, immediate, st};

// spec FTE-22.3: a name used before its definition is read resolves to that definition
#[test]
fn a_name_used_before_its_definition_is_made_there() {
    let p = fte_progs("#pragma autoproto\nvoid() t = { later = 1; };\nfloat later;\n");
    assert_eq!(
        body(&p, "t")[0],
        st(StoreF, immediate(&p, 1.0), global(&p, "later"), 0)
    );
}

// spec FTE-22.7: with autoprototyping, a definition used before it is read is made in the first
// pass, in its definition's place among the others
#[test]
fn autoprototyping_makes_definitions_in_their_written_order() {
    let p =
        fte_progs("#pragma autoproto\nvoid() t = { later = 1; };\nfloat first;\nfloat later;\n");
    assert!(global(&p, "first") < global(&p, "later"));
}
