// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-23 progs.src: the tests that pin `docs/spec/language.md`, section QC-23.

use std::path::PathBuf;

use qc_diag::Code;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::FileId;
use crate::tests::fixtures::expansion::analysis_codes;
use crate::tests::module_index_of;

// spec QC-23.5: a compiled file the database has no path for, or whose path does not open,
// is "Error opening PATH" (QCD-5.2) and the module still resolves the rest.
#[test]
fn a_compiled_file_that_cannot_be_read_is_an_error() {
    let mut db = Db::new();
    db.set_file(
        FileId::new(0),
        PathBuf::from("a.qc"),
        b"float a;\n".to_vec(),
    );
    db.set_file(
        FileId::new(1),
        PathBuf::from("b.qc"),
        b"float b;\n".to_vec(),
    );
    // File 2 has no path, so it cannot be read.
    let input = ModuleInput {
        prelude: Vec::new(),
        compiled: vec![FileId::new(0), FileId::new(2), FileId::new(1)],
        ..ModuleInput::default()
    };
    assert_eq!(
        db.file_path(FileId::new(1)),
        Some(PathBuf::from("b.qc").as_path())
    );
    assert_eq!(db.file_path(FileId::new(2)), None);
    let analysis = db.analyze_module(&input);
    assert_eq!(analysis_codes(&analysis), [Code::E0402]);
    assert_eq!(analysis.syntax[0].file, FileId::new(2));
    let names: Vec<_> = analysis
        .index
        .defs
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(names, ["a", "b"]);
}

// spec QC-23.3: files compile in order as one program; a later file sees an earlier file's
// definitions.
#[test]
fn later_file_sees_earlier_file_definitions() {
    let defs = "float shared;";
    let user = "void() f = { shared = 1; };";
    let index = module_index_of(&[defs, user]);
    assert!(index.diagnostics.is_empty());
}

// spec QC-23.3: the reverse order fails, since the user file is compiled first.
#[test]
fn earlier_file_cannot_see_later_file_definitions() {
    let defs = "float shared;";
    let user = "void() f = { shared = 1; };";
    let index = module_index_of(&[user, defs]);
    assert!(
        index
            .diagnostics
            .iter()
            .any(|d| d.diagnostic.code == Code::E0301)
    );
}
