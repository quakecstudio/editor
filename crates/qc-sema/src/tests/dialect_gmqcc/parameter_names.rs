// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-23 Parameter names: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-23.

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::tests::fixtures::expansion::{analysis_codes, expansion_module};

// spec GMQ-23.1: under GMQCC a parameter that repeats an earlier one's name is no error, and a
// use of the name is the first parameter; FTEQCC reports "Duplicate definition"
#[test]
fn a_repeated_parameter_name_is_the_first_parameter_under_gmqcc() {
    let found = |text: &str, dialect: Dialect| {
        let (mut db, mut input) = expansion_module(&[("a.qc", text)], &["a.qc"], dialect);
        if dialect == Dialect::Gmqcc {
            input.command_line = CommandLine::new(&["-std=gmqcc"]);
        }
        analysis_codes(&db.analyze_module(&input))
    };
    let text = ".float nextthink;\nfloat r;\n\
                void f(entity u, float u, vector v, vector v) { r = u.nextthink + v_x; }\n";
    let gmqcc = found(text, Dialect::Gmqcc);
    assert!(
        gmqcc
            .iter()
            .all(|c| c.severity() != qc_diag::Severity::Error),
        "{gmqcc:?}"
    );
    assert!(found(text, Dialect::Fteqcc).contains(&Code::E0215));
}

// spec GMQ-23.2: under GMQCC a repeated vector parameter's components are locals, which a use
// finds before a parameter, the newest of a name; the parameter itself is still the first
#[test]
fn a_repeated_vector_parameters_components_are_the_last_under_gmqcc() {
    let text = "float r;\nvoid f(vector v, vector v) { r = v_y; r = v * v; }\n";
    let (mut db, mut input) = expansion_module(&[("a.qc", text)], &["a.qc"], Dialect::Gmqcc);
    input.command_line = CommandLine::new(&["-std=gmqcc"]);
    let analysis = db.analyze_module(&input);
    let first = text.find("vector v").unwrap();
    let second = text.rfind("vector v").unwrap();
    let defined_at = |used: usize| {
        let index = &analysis.index;
        let found = index
            .refs()
            .iter()
            .find(|r| r.location.span.start == used)
            .unwrap();
        index.defs()[found.def.index()].location.span.start
    };
    assert_eq!(
        defined_at(text.find("v_y").unwrap()),
        second.saturating_add(7)
    );
    assert_eq!(
        defined_at(text.find("v * v").unwrap()),
        first.saturating_add(7)
    );
}
