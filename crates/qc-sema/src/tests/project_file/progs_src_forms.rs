// SPDX-License-Identifier: GPL-3.0-or-later

//! PRJ-4 The two forms of progs.src: the tests that pin `docs/spec/project-file.md`, section PRJ-4.

use std::path::{Path, PathBuf};

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_project::{
    FileGraph, FileRules, Form, GraphFile, MemoryLoader, MissingSource, ModuleRules, Via,
    build_graph,
};
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::FileId;
use crate::tests::fixtures::expansion::expansion_module;

// spec PRJ-4.10: under FTEQCC the module's source is read past a `#!` first line, so
// the `\` that ends it joins nothing to the `#define` after it; a compiled file reads the line
#[test]
fn the_source_passes_over_a_script_line() {
    let seen = |root: &str, source: bool| {
        let files = [
            ("progs.src", root),
            ("a.qc", "#ifdef FLAG\nfloat seen;\n#endif\n"),
        ];
        let (mut db, mut input) = expansion_module(&files, &["progs.src", "a.qc"], Dialect::Fteqcc);
        input.root = source.then(|| FileId::new(0));
        let analysis = db.analyze_module(&input);
        analysis.index.defs.iter().any(|d| d.name == "seen")
    };
    let root = "#!/usr/bin/fteqcc \\\n#define FLAG\n";
    assert!(seen(root, true));
    assert!(!seen(root, false));
    assert!(seen("#define FLAG\n", false));
}

// spec PRJ-4.13: under GMQCC a source-form module source is compiled as any file is, before any file
// it lists; under FTEQCC the same graph has it as the module's source
#[test]
fn a_gmqcc_source_form_root_is_compiled() {
    let file = |path: &str, via| GraphFile {
        path: PathBuf::from(path),
        name: Some(path.to_owned()),
        via,
        parent: None,
    };
    let graph = FileGraph {
        form: Some(Form::Source),
        files: vec![
            file("progs.inc", Via::Root),
            GraphFile {
                parent: Some(qc_project::GraphIndex::new(0)),
                ..file("defs.qh", Via::Include)
            },
            file("listed.qc", Via::IncludeList),
        ],
        ..FileGraph::default()
    };
    let module = |dialect| qc_project::Module {
        name: "progs".to_owned(),
        kind: qc_project::ModuleKind::Ssqc,
        src: PathBuf::from("progs.inc"),
        dialect,
        target: qc_project::Target::Quake,
        output: PathBuf::from("progs.dat"),
        game: None,
        defines: Vec::new(),
        include_dirs: Vec::new(),
        fixed: Vec::new(),
        options: Vec::new(),
        graph: graph.clone(),
        settings_files: Vec::new(),
    };
    let gmqcc = ModuleInput::from_module(&module(qc_project::Dialect::Gmqcc));
    assert_eq!(gmqcc.root, None);
    assert_eq!(gmqcc.compiled, [FileId::new(0), FileId::new(2)]);
    let fteqcc = ModuleInput::from_module(&module(qc_project::Dialect::Fteqcc));
    assert_eq!(fteqcc.root, Some(FileId::new(0)));
    assert_eq!(fteqcc.compiled, gmqcc.compiled);
}

// spec PRJ-4.14: a GMQCC module is read with `-std=gmqcc`, so `[[accumulate]]` parses and a
// function may be defined again; an FTEQCC module gets no command line
#[test]
fn a_gmqcc_module_reads_gmqcc_code() {
    let spec = |dialect| qc_project::Module {
        name: "progs".to_owned(),
        kind: qc_project::ModuleKind::Ssqc,
        src: PathBuf::from("progs.src"),
        dialect,
        target: qc_project::Target::Quake,
        output: PathBuf::from("progs.dat"),
        game: None,
        defines: Vec::new(),
        include_dirs: Vec::new(),
        fixed: Vec::new(),
        options: Vec::new(),
        graph: FileGraph::default(),
        settings_files: Vec::new(),
    };
    let gmqcc = ModuleInput::from_module(&spec(qc_project::Dialect::Gmqcc));
    assert_eq!(gmqcc.command_line, CommandLine::new(&["-std=gmqcc"]));
    let fteqcc = ModuleInput::from_module(&spec(qc_project::Dialect::Fteqcc));
    assert_eq!(fteqcc.command_line, CommandLine::default());
    let text = "void print(string s) = #1;\n[[accumulate]] void f() { print(\"a\"); };\n[[accumulate]] void f() { print(\"b\"); };\n";
    let (mut db, mut input) = expansion_module(&[("a.qc", text)], &["a.qc"], Dialect::Gmqcc);
    input.command_line = gmqcc.command_line;
    let analysis = db.analyze_module(&input);
    let errors: Vec<_> = analysis
        .diagnostics()
        .filter(|d| d.diagnostic.code.severity() == qc_diag::Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}

// spec PRJ-4.13: a GMQCC module whose source is QuakeC including its files defines what they
// define, the source's own definitions first
#[test]
fn a_gmqcc_source_form_module_defines_its_includes() {
    let files = [
        ("progs.inc", "float in_root;\n#include \"defs.qh\"\n"),
        ("defs.qh", "float in_include;\n"),
    ];
    let (mut db, input) = expansion_module(&files, &["progs.inc"], Dialect::Gmqcc);
    let analysis = db.analyze_module(&input);
    let names: Vec<_> = analysis
        .index
        .defs
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(names, ["in_root", "in_include"]);
}

/// The names `files` define, in their order, and the codes of their problems, the first being an
/// FTEQCC module's source, read through its file graph.
fn defined(files: &[(&str, &str)]) -> (Vec<String>, Vec<Code>) {
    let mut loader = MemoryLoader::new();
    for (path, text) in files {
        loader.insert(*path, text.as_bytes());
    }
    let rules = ModuleRules {
        files: FileRules::Host,
        fixed: &[],
        missing: MissingSource::Nothing,
    };
    let source = PathBuf::from(files[0].0);
    let graph = build_graph(&mut loader, &source, &[], &[], Dialect::Fteqcc, rules);
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    for (index, file) in graph.files.iter().enumerate() {
        let (_, text) = files
            .iter()
            .find(|(path, _)| Path::new(path) == file.path)
            .unwrap();
        db.set_file(
            FileId::new(index),
            file.path.clone(),
            text.as_bytes().to_vec(),
        );
    }
    let analysis = db.analyze_module(&ModuleInput::from_graph(&graph));
    let names = analysis.index.defs.iter().map(|d| d.name.clone()).collect();
    let codes = analysis.diagnostics().map(|d| d.diagnostic.code).collect();
    (names, codes)
}

// spec PRJ-6.9: the files of a list are compiled where it stands when code follows it, in the
// lists of listed files too, each beside its own file; the code after may use what they define
#[test]
fn listed_files_are_compiled_where_the_list_stands() {
    let root = "#define A\nfloat x;\n#includelist\nsub/a.qc\nb.qc\n#endlist\nfloat z = nested;\n";
    let files = [
        ("progs.src", root),
        (
            "sub/a.qc",
            "#include \"a.qh\"\n#includelist\nc.qc\n#endlist\nfloat y;\n",
        ),
        ("sub/a.qh", "float in_header;\n"),
        ("sub/c.qc", "const float nested = 3;\n"),
        ("b.qc", "float b;\n"),
    ];
    let (names, codes) = defined(&files);
    assert_eq!(names, ["x", "in_header", "nested", "y", "b", "z"]);
    assert_eq!(codes, []);
}

// spec PRJ-6.9: a list read in place passes over a file marked by `#pragma once` and one that
// cannot be opened, and reads the ones after it
#[test]
fn a_list_in_place_passes_over_files() {
    let list = "#includelist\nonce.qc\nonce.qc\nb.qc\n#endlist\nfloat z;\n";
    let files = [
        ("progs.src", list),
        ("once.qc", "#pragma once\nfloat o;\n"),
        ("b.qc", "float b;\n"),
    ];
    assert_eq!(defined(&files).0, ["o", "b", "z"]);
    let missing = "#includelist\nmissing.qc\nb.qc\n#endlist\nfloat z;\n";
    let files = [("progs.src", missing), ("b.qc", "float b;\n")];
    assert_eq!(
        defined(&files),
        (vec!["b".to_owned(), "z".to_owned()], vec![])
    );
}
