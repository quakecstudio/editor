// SPDX-License-Identifier: GPL-3.0-or-later

//! GMQ-22 Arrays of fields: the tests that pin `docs/spec/dialect-gmqcc.md`, section GMQ-22.

use qc_diag::{Code, Span};
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::tests::fixtures::expansion::{analysis_codes, expansion_module};
use crate::ty::{SimpleType, Type};

// spec GMQ-22.3: under GMQCC an element of an array of fields picked inside `e.( )` is the field
// its index names, at a constant index or another, as under FTEQCC
#[test]
fn a_gmqcc_field_array_element_is_picked_inside_e_parens() {
    let found = |text: &str, dialect: Dialect| {
        let (mut db, mut input) = expansion_module(&[("a.qc", text)], &["a.qc"], dialect);
        if dialect == Dialect::Gmqcc {
            input.command_line = CommandLine::new(&["-std=gmqcc"]);
        }
        analysis_codes(&db.analyze_module(&input))
    };
    let text = "entity self;\n.float _scores[4];\nfloat id;\n\
                void t() { float s = self.(_scores[id]); float u = self.(_scores[2]); }\n";
    assert!(!found(text, Dialect::Gmqcc).contains(&Code::E0331));
    // The pinned FTEQCC compiles the same source on the id target.
    assert!(!found(text, Dialect::Fteqcc).contains(&Code::E0331));
    // Only an element is picked: the array named alone is still its head.
    let bare = "entity self;\n.float _scores[4];\nvoid t() { float s = self.(_scores); }\n";
    assert!(found(bare, Dialect::Gmqcc).contains(&Code::E0331));
}

// spec GMQ-22.2: under GMQCC a constant index past an array of fields' end, picked inside
// `e.( )`, is reported as any array's is; the element's type is the field's
#[test]
fn a_gmqcc_field_array_element_past_the_end_is_reported() {
    let text = "entity self;\n.float _scores[4];\nvoid t() { float s = self.(_scores[9]); }\n";
    let (mut db, mut input) = expansion_module(&[("a.qc", text)], &["a.qc"], Dialect::Gmqcc);
    input.command_line = CommandLine::new(&["-std=gmqcc"]);
    let analysis = db.analyze_module(&input);
    assert!(analysis_codes(&analysis).contains(&Code::W0249));
    let index = &analysis.index;
    let t = index
        .definitions()
        .find(|(_, d)| d.name == "t")
        .map(|(id, _)| id)
        .unwrap();
    let start = text.find("_scores[9]").unwrap();
    let span = Span::new(start, start + "_scores[9]".len());
    assert_eq!(
        index.body(t).unwrap().tree().type_at(span),
        Some(&Type::Field(Type::Simple(SimpleType::Float).into()))
    );
}
