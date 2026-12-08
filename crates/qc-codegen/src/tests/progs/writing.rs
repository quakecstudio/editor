// SPDX-License-Identifier: GPL-3.0-or-later

//! PROGS-22 Writing a progs.dat: the tests that pin `docs/spec/progs.md`, section PROGS-22.

use std::fmt::Write as _;

use crate::tests::{compile_source, global};

// spec PROGS-22.4: a vanilla program whose statement names a global past 32767 is refused,
// where one at 32767 is written; the vanilla profile never wraps an operand as FTEQCC's does
// (FTE-24.2).
// spec QCD-6.12: the statement is E0512 at the source statement it came from
#[test]
fn a_vanilla_operand_past_32767_is_refused() {
    let program = |count: i32| {
        let mut source = String::new();
        for n in 1..=count {
            _ = writeln!(source, "float g{n};");
        }
        _ = writeln!(source, "void() f = {{ g{count} = g{count}; }};");
        compile_source(&source)
    };
    let last = 32_767 - 27;
    let compiled = program(last).unwrap();
    assert_eq!(global(&compiled.progs, &format!("g{last}")), 32_767);
    assert!(qc_progs::write(&compiled.progs).is_ok());
    let source_of = |count: i32| {
        let mut source = String::new();
        for n in 1..=count {
            _ = writeln!(source, "float g{n};");
        }
        source
    };
    let Err(crate::CompileError::Diagnostics(found)) = program(last + 1) else {
        panic!("E0512 expected");
    };
    let [refused] = found.as_slice() else {
        panic!("one diagnostic: {found:?}");
    };
    assert_eq!(refused.diagnostic.code, qc_diag::Code::E0512);
    assert!(
        refused.diagnostic.message.contains("operand 32768"),
        "{}",
        refused.diagnostic.message
    );
    // The statement `g = g;` in `f`, after the declarations.
    assert_eq!(
        refused.diagnostic.span.start,
        source_of(last + 1).len() + "void() f = { ".len()
    );
}
