// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-27 The file GMQCC writes: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-27.

use crate::tests::{body, global, gmq_progs};

// spec GMQ-27.1: GMQCC writes version 6, a global past 32767 as its operand's low 16 bits
#[test]
fn a_global_past_32767_is_its_low_bits() {
    let p = gmq_progs("float big[40000];\nfloat x;\nvoid t() { x = 1; }\n");
    assert_eq!(p.format, qc_progs::Format::V6);
    let x = global(&p, "x");
    assert!(x > 0x8000);
    let store = body(&p, "t")[0];
    assert_eq!(store.b, x.wrapping_sub(0x1_0000));
    assert!(qc_progs::write(&p).is_ok());
}
