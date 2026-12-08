// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Property tests (TEST-4) for the invariants the crate README states: every definition,
//! reference, redeclaration and diagnostic is at a span of its source file, under both
//! profiles and through the preprocessor or not; and re-resolving after an edit gives what
//! resolving the edited files from scratch gives.

use std::path::PathBuf;

use proptest::prelude::*;
use qc_syntax::Dialect;

use crate::db::{Db, ModuleAnalysis};
use crate::expand::ModuleInput;
use crate::resolve::ModuleIndex;
use crate::symbol::{FileId, Location};

/// A fragment of QuakeC source, so token soup has the shape of declarations, bodies, macros
/// and the full dialect's forms.
pub(in crate::tests) fn fragment() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("float".to_owned()),
        Just("void".to_owned()),
        Just("vector".to_owned()),
        Just("entity".to_owned()),
        Just("string".to_owned()),
        Just("local".to_owned()),
        Just("if".to_owned()),
        Just("else".to_owned()),
        Just("while".to_owned()),
        Just("return".to_owned()),
        Just("class".to_owned()),
        Just("accessor".to_owned()),
        Just("get".to_owned()),
        Just("virtual:".to_owned()),
        Just("enum".to_owned()),
        Just("typedef".to_owned()),
        Just("super::".to_owned()),
        Just("this".to_owned()),
        Just("::".to_owned()),
        Just("->".to_owned()),
        "[a-c]{1,2}",
        "-?[0-9]{1,2}(\\.[0-9])?",
        Just("#0:a".to_owned()),
        Just("\"s\"".to_owned()),
        Just("$frame a b\n".to_owned()),
        Just("$a".to_owned()),
        Just("\n#define a b\n".to_owned()),
        Just("\n#define m(x) x x\n".to_owned()),
        Just("\n#ifdef a\n".to_owned()),
        Just("\n#endif\n".to_owned()),
        Just("\n#include \"f1.qc\"\n".to_owned()),
        Just("\n#pragma noref 1\n".to_owned()),
        "[-+*/&|!=<>;,.(){}\\[\\]#:?]{1,2}",
        Just("\n".to_owned()),
    ]
}

/// One to three files of token soup.
pub(in crate::tests) fn files() -> impl Strategy<Value = Vec<String>> {
    proptest::collection::vec(
        proptest::collection::vec(fragment(), 0..40).prop_map(|parts| parts.join(" ")),
        1..=3,
    )
}

pub(in crate::tests) fn dialect() -> impl Strategy<Value = Dialect> {
    prop_oneof![Just(Dialect::Vanilla), Just(Dialect::Fteqcc)]
}

/// A database holding `files` as `f0.qc`, `f1.qc`, ... in `dialect`.
pub(in crate::tests) fn db_of(files: &[String], dialect: Dialect) -> Db {
    let mut db = Db::new();
    db.set_dialect(dialect);
    for (index, text) in files.iter().enumerate() {
        db.set_file(
            FileId::new(index),
            PathBuf::from(format!("f{index}.qc")),
            text.as_bytes().to_vec(),
        );
    }
    db
}

pub(in crate::tests) fn ids(files: &[String]) -> Vec<FileId> {
    (0..files.len()).map(FileId::new).collect()
}

pub(in crate::tests) fn input(files: &[String]) -> ModuleInput {
    ModuleInput {
        compiled: ids(files),
        ..ModuleInput::default()
    }
}

/// Whether `at` is a span inside the bytes of its file.
pub(in crate::tests) fn inside(files: &[String], at: Location) -> bool {
    files
        .get(at.file.index())
        .is_some_and(|text| at.span.start <= at.span.end && at.span.end <= text.len())
}

/// Every location of an index, and of the diagnostics of an analysis, is inside its file.
pub(in crate::tests) fn index_inside(
    files: &[String],
    index: &ModuleIndex,
) -> Result<(), TestCaseError> {
    for def in &index.defs {
        prop_assert!(inside(files, def.location), "{def:?}");
    }
    for reference in index.refs.iter().chain(&index.redeclarations) {
        prop_assert!(inside(files, reference.location), "{reference:?}");
    }
    for d in &index.diagnostics {
        let at = Location {
            file: d.file,
            span: d.diagnostic.span,
        };
        prop_assert!(inside(files, at), "{d:?}");
    }
    Ok(())
}

pub(in crate::tests) fn analysis_inside(
    files: &[String],
    analysis: &ModuleAnalysis,
) -> Result<(), TestCaseError> {
    index_inside(files, &analysis.index)?;
    for d in &analysis.syntax {
        let at = Location {
            file: d.file,
            span: d.diagnostic.span,
        };
        prop_assert!(inside(files, at), "{d:?}");
    }
    Ok(())
}
