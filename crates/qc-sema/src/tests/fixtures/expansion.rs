// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! A module read through the preprocessor (`Db::analyze_module`, P2-32): each file is parsed
//! and resolved from its expansion, and every location is a span of a source file.

use std::collections::HashMap;
use std::path::PathBuf;

use qc_diag::Code;
use qc_syntax::Dialect;

use crate::db::{Db, ModuleAnalysis};
use crate::expand::{Files, ModuleInput, preprocess};
use crate::symbol::FileId;

/// A module of named files: every file is put in a database under its name, and the ones
/// named in `compiled` are compiled in that order. Returns the database and the input.
pub(in crate::tests) fn expansion_module(
    files: &[(&str, &str)],
    compiled: &[&str],
    dialect: Dialect,
) -> (Db, ModuleInput) {
    let mut db = Db::new();
    db.set_dialect(dialect);
    let mut input = ModuleInput::default();
    for (index, (name, text)) in files.iter().enumerate() {
        db.set_file(
            FileId::new(index),
            PathBuf::from(name),
            text.as_bytes().to_vec(),
        );
    }
    for name in compiled {
        let index = files.iter().position(|(n, _)| n == name).unwrap();
        input.compiled.push(FileId::new(index));
    }
    (db, input)
}

/// The codes of every diagnostic of an analysis.
pub(in crate::tests) fn analysis_codes(analysis: &ModuleAnalysis) -> Vec<Code> {
    analysis.diagnostics().map(|d| d.diagnostic.code).collect()
}

pub(in crate::tests) const DEFS: &str =
    "float coop;\nfloat x;\n#define INHIBIT_COOP if (coop) return;\n";

/// The text the parser reads for the one-file module `text`: its tokens rendered after
/// preprocessing in `dialect`.
pub(in crate::tests) fn rendered(text: &str, dialect: Dialect) -> String {
    let path = PathBuf::from("a.qc");
    let files = Files {
        texts: HashMap::from([(path.clone(), text.as_bytes())]),
        ids: HashMap::from([(path.clone(), FileId::new(0))]),
        paths: HashMap::from([(FileId::new(0), path)]),
    };
    let input = ModuleInput {
        compiled: vec![FileId::new(0)],
        ..ModuleInput::default()
    };
    let out = preprocess(&files, &input, dialect, false);
    String::from_utf8(out.files[0].text.clone()).unwrap()
}
