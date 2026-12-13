// SPDX-License-Identifier: GPL-3.0-or-later

//! PRJ-4 The two forms of progs.src: the tests that pin `docs/spec/project-file.md`, section PRJ-4.

use std::path::PathBuf;

use qc_preproc::CommandLine;
use qc_project::{FileGraph, Form, GraphFile, Via};
use qc_syntax::Dialect;

use crate::expand::ModuleInput;
use crate::symbol::FileId;
use crate::tests::fixtures::expansion::expansion_module;

// spec PRJ-4.10: under FTEQCC the prelude, the module's source, is read past a `#!` first line, so
// the `\` that ends it joins nothing to the `#define` after it; a compiled file reads the line
#[test]
fn the_prelude_passes_over_a_script_line() {
    let seen = |root: &str, prelude: bool| {
        let files = [
            ("progs.src", root),
            ("a.qc", "#ifdef FLAG\nfloat seen;\n#endif\n"),
        ];
        let compiled: &[&str] = if prelude {
            &["a.qc"]
        } else {
            &["progs.src", "a.qc"]
        };
        let (mut db, mut input) = expansion_module(&files, compiled, Dialect::Fteqcc);
        if prelude {
            input.prelude.push(FileId::new(0));
        }
        let analysis = db.analyze_module(&input);
        analysis.index.defs.iter().any(|d| d.name == "seen")
    };
    let root = "#!/usr/bin/fteqcc \\\n#define FLAG\n";
    assert!(seen(root, true));
    assert!(!seen(root, false));
    assert!(seen("#define FLAG\n", false));
}

// spec PRJ-4.13: under GMQCC a source-form module source is the file compiled, before any file it
// lists, and no prelude; under FTEQCC the same graph keeps it as the prelude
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
    assert!(gmqcc.prelude.is_empty());
    assert_eq!(gmqcc.compiled, [FileId::new(0), FileId::new(2)]);
    let fteqcc = ModuleInput::from_module(&module(qc_project::Dialect::Fteqcc));
    assert_eq!(fteqcc.prelude, [FileId::new(0)]);
    assert_eq!(fteqcc.compiled, [FileId::new(2)]);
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
    let (mut db, mut input) = expansion_module(&files, &["progs.inc"], Dialect::Gmqcc);
    input.prelude.clear();
    let analysis = db.analyze_module(&input);
    let names: Vec<_> = analysis
        .index
        .defs
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(names, ["in_root", "in_include"]);
}
