// SPDX-License-Identifier: GPL-3.0-or-later

//! PRJ-5 Directives the graph follows: the tests that pin `docs/spec/project-file.md`, section PRJ-5.

use std::path::PathBuf;

use qc_project::{FileGraph, Form, GraphFile, Via};
use qc_syntax::Dialect;

use crate::expand::ModuleInput;
use crate::symbol::FileId;
use crate::tests::fixtures::expansion::{analysis_codes, expansion_module};

// spec PRJ-5.3: a graph's files are compiled in order, except an include of another file, which
// the preprocessor reads where it is included, and a source-form root, which is compiled first.
// spec PRJ-5.2: an include of a list-form progs.src, which no file includes, is compiled there
#[test]
fn module_input_from_a_graph() {
    let file = |path: &str, via| GraphFile {
        path: PathBuf::from(path),
        name: Some(path.to_owned()),
        via,
        parent: None,
    };
    let included = |path: &str, parent: usize| GraphFile {
        parent: Some(qc_project::GraphIndex::new(parent)),
        ..file(path, Via::Include)
    };
    let mut graph = FileGraph {
        form: Some(Form::Source),
        files: vec![
            file("progs.src", Via::Root),
            file("a.qc", Via::IncludeList),
            included("a.qh", 1),
            file("b.qc", Via::IncludeList),
        ],
        ..FileGraph::default()
    };
    let input = ModuleInput::from_graph(&graph);
    assert_eq!(input.root, Some(FileId::new(0)));
    assert_eq!(
        input.compiled,
        [FileId::new(0), FileId::new(1), FileId::new(3)]
    );
    graph.form = Some(Form::List);
    graph.files = vec![file("defs.qc", Via::Listed), file("world.qc", Via::Listed)];
    let input = ModuleInput::from_graph(&graph);
    assert_eq!(input.root, None);
    assert_eq!(input.compiled, [FileId::new(0), FileId::new(1)]);
    graph.files = vec![
        file("defs.qc", Via::Listed),
        file("a.qc", Via::Include),
        included("a.qh", 1),
        file("world.qc", Via::Listed),
    ];
    let input = ModuleInput::from_graph(&graph);
    assert_eq!(
        input.compiled,
        [FileId::new(0), FileId::new(1), FileId::new(3)]
    );
    graph.files = vec![file("main.qc", Via::Root)];
    assert_eq!(ModuleInput::from_graph(&graph).compiled, [FileId::new(0)]);
    let module = qc_project::Module {
        name: "progs".to_owned(),
        kind: qc_project::ModuleKind::Ssqc,
        src: PathBuf::from("progs.src"),
        dialect: qc_project::Dialect::Fteqcc,
        target: qc_project::Target::Quake,
        output: PathBuf::from("progs.dat"),
        game: None,
        defines: Vec::new(),
        include_dirs: vec![PathBuf::from("lib")],
        fixed: Vec::new(),
        options: Vec::new(),
        graph,
        settings_files: Vec::new(),
    };
    let input = ModuleInput::from_module(&module);
    assert_eq!(input.include_dirs, [PathBuf::from("lib")]);
    assert_eq!(input.compiled, [FileId::new(0)]);
}

// spec PRJ-5.4: a module's defines are defined before its first file, in both dialects and in
// FTEQCC's second autoprototyping pass: `#ifdef X` takes its first side with `X` defined and the
// other without, and a define's body is its text
#[test]
fn a_module_s_defines_hold_from_its_first_file() {
    let text = "#ifdef X\nfloat a = Y;\n#else\nfloat b;\n#endif\n";
    for dialect in [Dialect::Vanilla, Dialect::Fteqcc] {
        for autoproto in [None, Some(true)] {
            let names = |defines: &[(&str, &str)]| -> Vec<String> {
                let (mut db, mut input) = expansion_module(&[("a.qc", text)], &["a.qc"], dialect);
                input.autoproto = autoproto;
                input.defines = defines
                    .iter()
                    .map(|&(n, v)| (n.to_owned(), v.to_owned()))
                    .collect();
                let analysis = db.analyze_module(&input);
                assert!(
                    analysis_codes(&analysis).is_empty(),
                    "{dialect:?} {autoproto:?} {defines:?} {:?}",
                    analysis
                        .diagnostics()
                        .map(|d| d.diagnostic.message.clone())
                        .collect::<Vec<_>>()
                );
                analysis.index.defs.iter().map(|d| d.name.clone()).collect()
            };
            let with = names(&[("X", ""), ("Y", "2")]);
            assert!(
                with.contains(&"a".to_owned()) && !with.contains(&"b".to_owned()),
                "{with:?}"
            );
            let without = names(&[]);
            assert!(without.contains(&"b".to_owned()) && !without.contains(&"a".to_owned()));
        }
    }
    // `ModuleInput::from_module` takes them from the project's module.
    let module = qc_project::Module {
        name: "progs".to_owned(),
        kind: qc_project::ModuleKind::Ssqc,
        src: PathBuf::from("progs.src"),
        dialect: qc_project::Dialect::Fteqcc,
        target: qc_project::Target::Quake,
        output: PathBuf::from("progs.dat"),
        game: None,
        defines: vec![qc_project::Define::parse("X=1").unwrap()],
        include_dirs: Vec::new(),
        fixed: Vec::new(),
        options: Vec::new(),
        graph: FileGraph::default(),
        settings_files: Vec::new(),
    };
    let input = ModuleInput::from_module(&module);
    assert_eq!(input.defines, [("X".to_owned(), "1".to_owned())]);
}
