// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-24 Operators and their priorities: the tests that pin `docs/spec/dialect-gmqcc.md`,
//! section GMQ-24.

use qc_progs::opcode::Opcode;

use crate::tests::{body, global, gmq_std_progs};

// spec GMQ-24.4: a field read from a call's value is called: `fe().th();` calls `fe`, reads `th`
// of the entity it returns and calls that
#[test]
fn a_field_of_a_call_s_value_is_called() {
    let out = gmq_std_progs(
        "entity world;\n.void() th;\nentity() fe = { return world; };\n\
         void() main = { fe().th(); };\n",
    );
    let main = body(&out, "main");
    let ops: Vec<u32> = main.iter().map(|s| s.op).collect();
    let call = Opcode::Call0 as u32;
    assert_eq!(ops.iter().filter(|&&op| op == call).count(), 2, "{main:?}");
    assert!(
        main.iter()
            .any(|s| s.op == call && s.a == global(&out, "fe"))
    );
    assert!(ops.contains(&(Opcode::LoadFnc as u32)), "{main:?}");
}
