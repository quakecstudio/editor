// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-19 `goto` and labels: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-19.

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

// spec GMQ-19.3: a computed `goto`'s labels must be read before it, and its condition's names
// are values
#[test]
fn a_computed_goto_names_labels_read_before_it() {
    let before = "float x;\nvoid f() { :a; :b; goto (x == 1) ? a : (b); }\n";
    assert_eq!(errors(before), []);
    let later = "float x;\nvoid f() { goto (x) ? later : later; :later; }\n";
    assert_eq!(
        errors(later),
        [
            (Code::E0301, "unexpected identifier: later".to_owned()),
            (Code::E0308, "invalid goto expression".to_owned()),
        ]
    );
}

// spec GMQ-19.3: a target neither a label nor a ternary of them is "invalid goto expression"
#[test]
fn a_computed_goto_of_a_value_is_invalid() {
    let value = "float x;\nvoid f() { :l; goto (x + 1); }\n";
    assert_eq!(
        errors(value),
        [(Code::E0308, "invalid goto expression".to_owned())]
    );
}
