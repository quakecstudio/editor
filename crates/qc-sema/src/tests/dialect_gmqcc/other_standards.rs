// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-32 GMQCC's other standards: the tests that pin `docs/spec/dialect-gmqcc.md`, section
//! GMQ-32.

use qc_diag::Severity;
use qc_syntax::Dialect;

use crate::tests::fixtures::expansion::expansion_module;

/// The errors `text` has as `a.qc` under `dialect`.
fn errors(text: &str, dialect: Dialect) -> Vec<String> {
    let (mut db, input) = expansion_module(&[("a.qc", text)], &["a.qc"], dialect);
    let analysis = db.analyze_module(&input);
    analysis
        .diagnostics()
        .filter(|d| d.diagnostic.code.severity() == Severity::Error)
        .map(|d| d.diagnostic.message.clone())
        .collect()
}

// spec GMQ-32.2: what FTEQCC refuses is refused under its dialect, though GMQCC's own accepts it
#[test]
fn fteqcc_refuses_what_gmqcc_s_dialect_accepts() {
    let text = "enum { __ = (__ - 1), A };\n";
    assert_eq!(errors(text, Dialect::Gmqcc), Vec::<String>::new());
    assert!(
        errors(text, Dialect::Fteqcc).contains(&"Unknown value \"__\".".to_owned()),
        "{:?}",
        errors(text, Dialect::Fteqcc)
    );
}

// spec GMQ-32.2: id's qcc refuses `...` in a builtin's parameters, which GMQCC's `-std=qcc` takes
#[test]
fn id_s_qcc_refuses_variadic_parameters() {
    let text = "void (string str, ...) print = #1;\n";
    assert_eq!(errors(text, Dialect::Gmqcc), Vec::<String>::new());
    assert!(
        errors(text, Dialect::Vanilla).contains(&"\"...\" is not a type".to_owned()),
        "{:?}",
        errors(text, Dialect::Vanilla)
    );
}
