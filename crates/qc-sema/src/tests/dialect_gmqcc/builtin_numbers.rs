// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-15 Builtin numbers: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-15.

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

fn error(message: &str) -> Vec<(Code, String)> {
    vec![(Code::E0209, message.to_owned())]
}

// spec GMQ-15.1: a builtin's number may be any constant expression, a constant's name included
#[test]
fn a_builtin_number_is_a_constant_expression() {
    let text = "const float N = 3;\nvoid a() = #2-1;\nvoid b() = #N * 2;\nvoid c() = #0;\n";
    assert_eq!(errors(text), []);
}

// spec GMQ-15.2: a float is truncated to an integer before its fraction is looked at, so no
// fraction is an error
#[test]
fn a_fractional_builtin_number_is_truncated() {
    assert_eq!(errors("void a() = #2.5 + 0;\n"), []);
}

// spec GMQ-15.2: a number below 0 is "builtin number must be an integer greater than zero"
#[test]
fn a_negative_builtin_number_is_an_error() {
    assert_eq!(
        errors("void a() = #1 - 2;\n"),
        error("builtin number must be an integer greater than zero")
    );
}

// spec GMQ-15.2: a number that is neither an integer nor a float is "builtin number must be an
// integer constant"
#[test]
fn a_vector_builtin_number_is_an_error() {
    assert_eq!(
        errors("void a() = #'1 2 3' * 1;\n"),
        error("builtin number must be an integer constant")
    );
}

// spec GMQ-15.2: a number that is no constant is "builtin number must be a compile time constant"
#[test]
fn a_variable_builtin_number_is_an_error() {
    assert_eq!(
        errors("float v;\nvoid a() = #v + 1;\n"),
        error("builtin number must be a compile time constant")
    );
}
