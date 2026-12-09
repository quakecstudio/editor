// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-28 The length operator: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-28.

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

// spec GMQ-28.1: `_length` takes a constant string, a literal or a `const string`, and an
// initialised string that is no constant is no valid constant expression
#[test]
fn the_length_of_a_string_needs_a_constant() {
    let constant =
        "const string a = \"hi\";\nfloat x;\nvoid f() { x = _length a; x = _length(\"b\"); };\n";
    assert_eq!(errors(constant), []);
    let variable = "string s = \"x\";\nfloat x;\nvoid f() { x = _length s; };\n";
    assert_eq!(
        errors(variable),
        [(
            Code::E0334,
            "operand of length operator not a valid constant expression".to_owned()
        )]
    );
}

// spec GMQ-28.1: an operand neither a string nor an array is "invalid type for length operator"
#[test]
fn the_length_of_a_float_is_an_error() {
    let float = "float v;\nfloat x;\nvoid f() { x = _length v; };\n";
    assert_eq!(
        errors(float),
        [(
            Code::E0334,
            "invalid type for length operator: float".to_owned()
        )]
    );
}
