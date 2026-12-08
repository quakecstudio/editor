// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-12 Scopes and name lookup: the tests that pin `docs/spec/language.md`, section QC-12.

use crate::tests::compile_source;

// spec QC-12.3, QCD-7.3: a warning is reported with the program, which still compiles.
#[test]
fn warnings_come_with_the_program() {
    let compiled = compile_source("float x;\nvoid() f = { local float x; x = 1; };\n").unwrap();
    let codes: Vec<qc_diag::Code> = compiled
        .warnings
        .iter()
        .map(|w| w.diagnostic.code)
        .collect();
    assert_eq!(codes, [qc_diag::Code::W0201]);
}
