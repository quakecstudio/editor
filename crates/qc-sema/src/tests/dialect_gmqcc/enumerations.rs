// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-31 Enumerations: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-31.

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

// spec GMQ-31.1: a value may name its own item, and an empty enum and a `,` before the `}` are
// accepted
#[test]
fn an_enum_s_value_may_name_its_item() {
    assert_eq!(errors("enum { __ = (__ - 1), A, };\nenum { };\n"), []);
}

// spec GMQ-31.1: an enum has no name, and a value is a constant
#[test]
fn a_named_enum_or_a_variable_value_is_refused() {
    assert_eq!(
        errors("enum E { A };\n"),
        [(
            Code::E0204,
            "expected `{` or `:` after `enum` keyword".to_owned()
        )]
    );
    assert_eq!(
        errors("float f;\nenum { A = f };\n"),
        [(
            Code::E0228,
            "constant value or expression expected".to_owned()
        )]
    );
}

// spec GMQ-31.2: after `:` only `flag` and `reverse` are read, and either makes floats
#[test]
fn an_enum_s_attribute_is_flag_or_reverse() {
    assert_eq!(errors("enum : flag { A };\nenum : reverse { B };\n"), []);
    assert_eq!(
        errors("enum : int { A };\n"),
        [(
            Code::E0204,
            "invalid attribute `int` for enumeration".to_owned()
        )]
    );
}

// spec GMQ-31.3: a name already a global is refused with where it was declared
#[test]
fn a_name_already_declared_is_refused() {
    assert_eq!(
        errors("float A;\nenum { A };\n"),
        [(
            Code::E0251,
            "value `A` has already been declared here: a.qc:1".to_owned()
        )]
    );
}
