// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-25 Exponentiation's code: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-25.

use qc_diag::{Code, Severity};
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::tests::fixtures::expansion::expansion_module;

fn errors(text: &str) -> Vec<(Code, String)> {
    let (mut db, mut input) = expansion_module(&[("a.qc", text)], &["a.qc"], Dialect::Gmqcc);
    input.command_line = CommandLine::new(&["-std=gmqcc"]);
    let analysis = db.analyze_module(&input);
    analysis
        .diagnostics()
        .filter(|d| d.diagnostic.code.severity() == Severity::Error)
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
}

// spec GMQ-25.1: both operands of `**` are floats, or it is "invalid types used in exponentiation"
#[test]
fn exponentiation_takes_floats() {
    let floats = "float sqrt(float x) = #13;\nfloat x;\nvoid f() { x = x ** 2; };\n";
    assert_eq!(errors(floats), []);
    let typedef =
        "float sqrt(float x) = #13;\ntypedef float real;\nreal x;\nvoid f() { x = x ** 2; };\n";
    assert_eq!(errors(typedef), []);
    let vector = "vector v;\nfloat x;\nvoid f() { x = v ** 2; };\n";
    assert_eq!(
        errors(vector),
        [(
            Code::E0302,
            "invalid types used in exponentiation: vector and float".to_owned()
        )]
    );
    let right = "vector v;\nfloat x;\nvoid f() { x = x ** v; };\n";
    assert_eq!(
        errors(right),
        [(
            Code::E0302,
            "invalid types used in exponentiation: float and vector".to_owned()
        )]
    );
}
