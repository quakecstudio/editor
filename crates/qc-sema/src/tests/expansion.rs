// SPDX-License-Identifier: GPL-3.0-or-later

//! A module read through the preprocessor (`Db::analyze_module`, P2-32): each file is parsed
//! and resolved from its expansion, and every location is a span of a source file.

use std::collections::HashMap;
use std::path::PathBuf;

use qc_diag::{Code, Span};
use qc_preproc::CommandLine;
use qc_project::{FileGraph, Form, GraphFile, Via};
use qc_syntax::Dialect;

use crate::db::{Db, ModuleAnalysis};
use crate::expand::{Files, ModuleInput, OriginMap, preprocess};
use crate::lower::lower_file;
use crate::symbol::{DefKind, FileId, Location};
use crate::ty::{SimpleType, Type};

/// A module of named files: every file is put in a database under its name, and the ones
/// named in `compiled` are compiled in that order. Returns the database and the input.
fn module(files: &[(&str, &str)], compiled: &[&str], dialect: Dialect) -> (Db, ModuleInput) {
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
fn codes(analysis: &ModuleAnalysis) -> Vec<Code> {
    analysis.diagnostics().map(|d| d.diagnostic.code).collect()
}

/// The text a location covers in the database.
fn text_at(db: &Db, at: Location) -> String {
    String::from_utf8_lossy(&db.file_text(at.file)[at.span.range()]).into_owned()
}

const DEFS: &str = "float coop;\nfloat x;\n#define INHIBIT_COOP if (coop) return;\n";
const USES: &str = "void() f =\n{\n\tINHIBIT_COOP\n\tx = 1;\n};\n";
const OTHER: &str = "void() g = { x = 2; };\n";

// spec QC-9.7: a file that uses a macro as a statement resolves from its expansion, and a
// name the macro body uses is a reference at the span of the macro use in the source.
#[test]
fn a_macro_used_as_a_statement_resolves_at_the_use() {
    let files = [("defs.qc", DEFS), ("uses.qc", USES)];
    let (mut db, input) = module(&files, &["defs.qc", "uses.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    assert!(codes(&analysis).is_empty(), "{:?}", codes(&analysis));
    let index = &analysis.index;
    let coop = index.defs.iter().position(|d| d.name == "coop").unwrap();
    let uses: Vec<_> = index
        .refs
        .iter()
        .filter(|r| r.def.index() == coop)
        .map(|r| r.location)
        .collect();
    assert_eq!(uses.len(), 1);
    assert_eq!(uses[0].file, FileId::new(1));
    assert_eq!(text_at(&db, uses[0]), "INHIBIT_COOP");
    // An ordinary token is at its own span.
    let x = index.defs.iter().position(|d| d.name == "x").unwrap();
    let x_use = index
        .refs
        .iter()
        .find(|r| r.def.index() == x)
        .unwrap()
        .location;
    assert_eq!(x_use.file, FileId::new(1));
    assert_eq!(x_use.span.start, USES.find("x = 1").unwrap());
    assert_eq!(text_at(&db, x_use), "x");
}

// spec QC-9.7: the same files resolved as written, with no preprocessor, have errors, so
// reading the expansion is what makes them resolve.
#[test]
fn the_files_as_written_do_not_resolve() {
    let files = [
        ("defs.qc", DEFS),
        ("uses.qc", "void() f = { INHIBIT_COOP; };\n"),
    ];
    let (mut db, input) = module(&files, &["defs.qc", "uses.qc"], Dialect::Fteqcc);
    let c = codes(&db.analyze_module(&input));
    assert!(!c.iter().any(|code| code.is_error()), "{c:?}");
    // As written, uses.qc calls `INHIBIT_COOP`, which only the macro defines, so resolving
    // the files without the preprocessor reports the name as unknown.
    let ids = [FileId::new(0), FileId::new(1)];
    let index = db.module_index(&ids);
    let unknown: Vec<String> = index
        .diagnostics
        .iter()
        .filter(|d| d.diagnostic.code.is_error() && d.file == FileId::new(1))
        .map(|d| d.diagnostic.message.clone())
        .collect();
    assert!(
        unknown.iter().any(|m| m.contains("INHIBIT_COOP")),
        "{unknown:?}"
    );
}

// spec QC-9.7: a semantic diagnostic on a name from a macro body is at the macro use.
#[test]
fn a_diagnostic_from_a_macro_body_is_at_the_use() {
    let files = [
        ("defs.qc", "#define BAD missing = 1;\n"),
        ("uses.qc", "void() f = { BAD };\n"),
    ];
    let (mut db, input) = module(&files, &["defs.qc", "uses.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    let unknown: Vec<_> = analysis
        .diagnostics()
        .filter(|d| d.diagnostic.code == Code::E0301)
        .collect();
    assert_eq!(unknown.len(), 1);
    let at = Location {
        file: unknown[0].file,
        span: unknown[0].diagnostic.span,
    };
    assert_eq!(at.file, FileId::new(1));
    assert_eq!(text_at(&db, at), "BAD");
}

// spec QC-9.7: a parse error in a file's expansion is reported at the source span it came
// from, in the file it is in.
#[test]
fn a_parse_error_is_at_its_source_span() {
    let files = [("bad.qc", "float a;\nvoid() f = { a = ; };\n")];
    let (mut db, input) = module(&files, &["bad.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    let errors: Vec<_> = analysis
        .syntax
        .iter()
        .filter(|d| d.diagnostic.code.is_error())
        .collect();
    assert!(!errors.is_empty());
    let source = files[0].1;
    for d in errors {
        assert_eq!(d.file, FileId::new(0));
        assert!(d.diagnostic.span.start >= source.find("a = ;").unwrap());
        assert!(d.diagnostic.span.end <= source.len());
    }
}

// spec QC-9.2: a definition in an included file is at its span in the included file, which
// the database finds by path; the include is not compiled on its own.
#[test]
fn an_included_definition_is_in_the_included_file() {
    let files = [
        (
            "main.qc",
            "#include \"inc.qh\"\nvoid() f = { common = 1; };\n",
        ),
        ("inc.qh", "float common;\n"),
    ];
    let (mut db, input) = module(&files, &["main.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    assert!(codes(&analysis).is_empty(), "{:?}", codes(&analysis));
    let common = analysis
        .index
        .defs
        .iter()
        .find(|d| d.name == "common")
        .unwrap();
    assert_eq!(common.location.file, FileId::new(1));
    assert_eq!(text_at(&db, common.location), "common");
}

// spec QC-9.11: an include the database has no file for is an error at the directive, in the
// file that holds it.
#[test]
fn an_include_the_database_lacks_is_an_error() {
    let files = [("main.qc", "#include \"gone.qh\"\nfloat a;\n")];
    let (mut db, input) = module(&files, &["main.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    let d = analysis
        .syntax
        .iter()
        .find(|d| d.diagnostic.code == Code::E0111)
        .unwrap();
    assert_eq!(d.file, FileId::new(0));
    assert_eq!(d.diagnostic.span.start, 0);
}

// spec QC-9.20: under the vanilla dialect an include only an include directory holds is read
// from there, and one beside the including file is preferred to it.
#[test]
fn a_vanilla_include_is_found_in_the_include_directories() {
    let files = [
        (
            "src/main.qc",
            "#include \"inc.qh\"\nvoid() f = { common = 1; };\n",
        ),
        ("lib/inc.qh", "float common;\n"),
    ];
    let (mut db, mut input) = module(&files, &["src/main.qc"], Dialect::Vanilla);
    input.include_dirs = vec![PathBuf::from("lib")];
    let analysis = db.analyze_module(&input);
    assert!(codes(&analysis).is_empty(), "{:?}", codes(&analysis));
    let beside = [
        files[0],
        ("src/inc.qh", "float common;\n"),
        ("lib/inc.qh", "float other;\n"),
    ];
    let (mut db, mut input) = module(&beside, &["src/main.qc"], Dialect::Vanilla);
    input.include_dirs = vec![PathBuf::from("lib")];
    let analysis = db.analyze_module(&input);
    assert!(codes(&analysis).is_empty(), "{:?}", codes(&analysis));
    let common = analysis
        .index
        .defs
        .iter()
        .find(|d| d.name == "common")
        .unwrap();
    assert_eq!(common.location.file, FileId::new(1));
    assert!(analysis.index.defs.iter().all(|d| d.name != "other"));
}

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
    assert_eq!(codes(&analysis), [Code::E0402]);
    assert_eq!(analysis.syntax[0].file, FileId::new(2));
    let names: Vec<_> = analysis
        .index
        .defs
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(names, ["a", "b"]);
}

// spec QC-9.6: the side of a conditional the build does not take is not parsed, so code in it
// is neither a definition nor an error.
#[test]
fn an_untaken_conditional_side_is_dropped() {
    let files = [(
        "a.qc",
        "#ifdef NOPE\nthis is not QuakeC\nfloat hidden;\n#else\nfloat shown;\n#endif\n",
    )];
    let (mut db, input) = module(&files, &["a.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    assert!(codes(&analysis).is_empty(), "{:?}", codes(&analysis));
    let names: Vec<_> = analysis
        .index
        .defs
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(names, ["shown"]);
}

// spec QC-9.8: the macros of the prelude, the source-form `progs.src` (PRJ-4.4), are defined
// for the compiled files, and the prelude's own tokens are not compiled.
#[test]
fn the_prelude_defines_macros_and_is_not_compiled() {
    let files = [
        ("progs.src", "#define FLAG\nfloat not_compiled;\n"),
        ("a.qc", "#ifdef FLAG\nfloat seen;\n#endif\n"),
    ];
    let (mut db, mut input) = module(&files, &["a.qc"], Dialect::Fteqcc);
    input.prelude.push(FileId::new(0));
    let analysis = db.analyze_module(&input);
    let names: Vec<_> = analysis
        .index
        .defs
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(names, ["seen"]);
}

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
        let (mut db, mut input) = module(&files, compiled, Dialect::Fteqcc);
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

// spec FTE-22.4: with autoprototyping the module is preprocessed twice, so a frame macro a
// later file defines is known to an earlier one.
#[test]
fn autoprototyping_preprocesses_twice() {
    let files = [
        ("a.qc", "float out;\nvoid() f = { out = $LATER; };\n"),
        ("b.qc", "$frame LATER\n"),
    ];
    let (mut db, input) = module(&files, &["a.qc", "b.qc"], Dialect::Fteqcc);
    let without = db.analyze_module(&input);
    assert!(codes(&without).contains(&Code::E0106));
    db.set_autoproto(true);
    let with = db.analyze_module(&input);
    // FTEF-18.29: the frame is the first pass's, so the use is stale, a warning.
    assert_eq!(codes(&with), [Code::W0105]);
}

/// The three-file module of the incremental tests, analysed once so every cache is full.
fn seeded() -> (Db, ModuleInput) {
    let files = [("defs.qc", DEFS), ("uses.qc", USES), ("other.qc", OTHER)];
    let (mut db, input) = module(&files, &["defs.qc", "uses.qc", "other.qc"], Dialect::Fteqcc);
    db.analyze_module(&input);
    (db, input)
}

// spec QC-9.7: editing a macro's definition re-parses and re-lowers the file that uses it
// and no other: the defining file's expansion and the other file's are unchanged.
#[test]
fn editing_a_macro_reparses_only_its_users() {
    let (mut db, input) = seeded();
    let before = db.counts();
    let edited = DEFS.replace("if (coop) return;", "if (coop) { return; }");
    db.set_file(
        FileId::new(0),
        PathBuf::from("defs.qc"),
        edited.into_bytes(),
    );
    let analysis = db.analyze_module(&input);
    let after = db.counts();
    assert!(codes(&analysis).is_empty(), "{:?}", codes(&analysis));
    assert_eq!(after.preprocess - before.preprocess, 1);
    assert_eq!(after.parse - before.parse, 1);
    assert_eq!(after.lower - before.lower, 1);
    assert_eq!(after.module_index - before.module_index, 1);
}

// spec QC-9.7: editing a file that defines no macro re-parses only that file.
#[test]
fn editing_a_plain_file_reparses_only_it() {
    let (mut db, input) = seeded();
    let before = db.counts();
    let edited = OTHER.replace("x = 2", "x = 3");
    db.set_file(
        FileId::new(2),
        PathBuf::from("other.qc"),
        edited.into_bytes(),
    );
    db.analyze_module(&input);
    let after = db.counts();
    assert_eq!(after.parse - before.parse, 1);
    assert_eq!(after.lower - before.lower, 1);
}

// spec QC-9.7: asking again with nothing changed runs nothing, and asking with another input
// preprocesses again.
#[test]
fn an_unchanged_module_is_served_from_cache() {
    let (mut db, input) = seeded();
    let before = db.counts();
    db.analyze_module(&input);
    assert_eq!(db.counts(), before);
    let fewer = ModuleInput {
        prelude: Vec::new(),
        compiled: input.compiled[..2].to_vec(),
        ..ModuleInput::default()
    };
    db.analyze_module(&fewer);
    let after = db.counts();
    assert_eq!(after.preprocess - before.preprocess, 1);
    assert_eq!(after.parse, before.parse);
}

// spec QC-9.7: changing the dialect or autoprototyping re-analyses the module.
#[test]
fn a_profile_change_reanalyses() {
    let (mut db, input) = seeded();
    let before = db.counts();
    db.set_autoproto(true);
    db.analyze_module(&input);
    let after = db.counts();
    assert_eq!(after.preprocess - before.preprocess, 1);
    assert_eq!(after.parse, before.parse);
    db.set_dialect(Dialect::Vanilla);
    db.analyze_module(&input);
    assert_eq!(db.counts().parse - after.parse, 3);
}

// spec QC-9.7: a span of the rendered text maps to the source span of the token it starts in,
// through the token it ends in when both are in one file, and to nothing before any token.
#[test]
fn origin_maps_locate_spans() {
    let a = FileId::new(0);
    let b = FileId::new(1);
    let map = OriginMap::from_origins(vec![
        (
            2,
            Location {
                file: a,
                span: Span::new(10, 13),
            },
        ),
        (
            6,
            Location {
                file: a,
                span: Span::new(20, 21),
            },
        ),
        (
            8,
            Location {
                file: b,
                span: Span::new(0, 4),
            },
        ),
    ]);
    assert_eq!(map.locate(Span::new(0, 1)), None);
    assert_eq!(OriginMap::default().locate(Span::new(0, 0)), None);
    let one = map.locate(Span::new(2, 5)).unwrap();
    assert_eq!((one.file, one.span), (a, Span::new(10, 13)));
    let empty = map.locate(Span::new(3, 3)).unwrap();
    assert_eq!(empty.span, Span::new(10, 13));
    let two = map.locate(Span::new(2, 7)).unwrap();
    assert_eq!(two.span, Span::new(10, 21));
    let across = map.locate(Span::new(6, 9)).unwrap();
    assert_eq!((across.file, across.span), (a, Span::new(20, 21)));
}

// spec QC-9.7: a span that ends in an earlier source position than it starts (a macro use
// before the macro's own tokens) keeps the first token's origin.
#[test]
fn origin_maps_keep_the_first_origin_out_of_order() {
    let a = FileId::new(0);
    let map = OriginMap::from_origins(vec![
        (
            0,
            Location {
                file: a,
                span: Span::new(30, 32),
            },
        ),
        (
            3,
            Location {
                file: a,
                span: Span::new(5, 6),
            },
        ),
    ]);
    let at = map.locate(Span::new(0, 4)).unwrap();
    assert_eq!(at.span, Span::new(30, 32));
}

// spec PRJ-5.3: a graph's files are compiled in order, except an include of another file, which
// the preprocessor reads where it is included, and a source-form root, which is the prelude.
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
    assert_eq!(input.prelude, [FileId::new(0)]);
    assert_eq!(input.compiled, [FileId::new(1), FileId::new(3)]);
    graph.form = Some(Form::List);
    graph.files = vec![file("defs.qc", Via::Listed), file("world.qc", Via::Listed)];
    let input = ModuleInput::from_graph(&graph);
    assert!(input.prelude.is_empty());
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
        defines: Vec::new(),
        include_dirs: vec![PathBuf::from("lib")],
        fixed: Vec::new(),
        options: Vec::new(),
        graph,
    };
    let input = ModuleInput::from_module(&module);
    assert_eq!(input.include_dirs, [PathBuf::from("lib")]);
    assert_eq!(input.compiled, [FileId::new(0)]);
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
        defines: Vec::new(),
        include_dirs: Vec::new(),
        fixed: Vec::new(),
        options: Vec::new(),
        graph: graph.clone(),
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
        defines: Vec::new(),
        include_dirs: Vec::new(),
        fixed: Vec::new(),
        options: Vec::new(),
        graph: FileGraph::default(),
    };
    let gmqcc = ModuleInput::from_module(&spec(qc_project::Dialect::Gmqcc));
    assert_eq!(gmqcc.command_line, CommandLine::new(&["-std=gmqcc"]));
    let fteqcc = ModuleInput::from_module(&spec(qc_project::Dialect::Fteqcc));
    assert_eq!(fteqcc.command_line, CommandLine::default());
    let text = "void print(string s) = #1;\n[[accumulate]] void f() { print(\"a\"); };\n[[accumulate]] void f() { print(\"b\"); };\n";
    let (mut db, mut input) = module(&[("a.qc", text)], &["a.qc"], Dialect::Gmqcc);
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
    let (mut db, mut input) = module(&files, &["progs.inc"], Dialect::Gmqcc);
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

// spec PRJ-5.4: a module's defines are defined before its first file, in both dialects and in
// FTEQCC's second autoprototyping pass: `#ifdef X` takes its first side with `X` defined and the
// other without, and a define's body is its text
#[test]
fn a_module_s_defines_hold_from_its_first_file() {
    let text = "#ifdef X\nfloat a = Y;\n#else\nfloat b;\n#endif\n";
    for dialect in [Dialect::Vanilla, Dialect::Fteqcc] {
        for autoproto in [None, Some(true)] {
            let names = |defines: &[(&str, &str)]| -> Vec<String> {
                let (mut db, mut input) = module(&[("a.qc", text)], &["a.qc"], dialect);
                input.autoproto = autoproto;
                input.defines = defines
                    .iter()
                    .map(|&(n, v)| (n.to_owned(), v.to_owned()))
                    .collect();
                let analysis = db.analyze_module(&input);
                assert!(
                    codes(&analysis).is_empty(),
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
        defines: vec![qc_project::Define::parse("X=1").unwrap()],
        include_dirs: Vec::new(),
        fixed: Vec::new(),
        options: Vec::new(),
        graph: FileGraph::default(),
    };
    let input = ModuleInput::from_module(&module);
    assert_eq!(input.defines, [("X".to_owned(), "1".to_owned())]);
}

// spec FTEF-12.18: the `#pragma autoproto` setting the graph read from a list-form
// `progs.src` is the module input's.
#[test]
fn module_input_keeps_the_graph_autoproto() {
    for autoproto in [None, Some(true), Some(false)] {
        let graph = FileGraph {
            autoproto,
            ..FileGraph::default()
        };
        assert_eq!(ModuleInput::from_graph(&graph).autoproto, autoproto);
    }
}

/// The text the parser reads for the one-file module `text`: its tokens rendered after
/// preprocessing in `dialect`.
fn rendered(text: &str, dialect: Dialect) -> String {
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

// spec QC-9.7: a file is rendered a line for each source line its tokens came from, with a
// token that starts its line indented kept indented and tokens that touch in the source kept
// touching, so the parser's line-start recovery (QCD-1.4) sees the source's lines.
#[test]
fn rendering_keeps_lines_and_indentation() {
    assert_eq!(
        rendered("float x;\n  float y;\nfloat z;\n", Dialect::Vanilla),
        "float x;\n float y;\nfloat z;"
    );
}

// spec QC-8.5: a frame macro reference is rendered as its frame number, and every other float
// literal as written.
#[test]
fn rendering_writes_a_frame_reference_as_its_number() {
    assert_eq!(
        rendered(
            "$frame stand walk\nfloat f = $walk;\nfloat g = 1.50;\n",
            Dialect::Vanilla
        ),
        "float f = 1 ;\nfloat g = 1.50;"
    );
}

// spec QC-9.16: an expansion keeps its macro body's spacing; under FTEQCC an argument touches
// the body token its parameter touches; tokens from two macros, or a macro's and the text
// around it, stay apart
#[test]
fn rendering_keeps_a_macro_body_s_spacing() {
    for (text, want) in [
        (
            "#define LABEL done:\nvoid() f = { LABEL };\nvoid() g = { done: };\n",
            "void() f = { done: };\nvoid() g = { done: };",
        ),
        ("#define B #5\nvoid() f = B;\n", "void() f = #5 ;"),
        ("#define B #  5\nvoid() f = B;\n", "void() f = # 5 ;"),
        (
            "#define M(a) a:\nvoid() f = { M(lbl) };\n",
            "void() f = { lbl: };",
        ),
        (
            "#define M(a) a :\nvoid() f = { M(lbl) };\n",
            "void() f = { lbl : };",
        ),
        (
            "#define M lbl/**/:\nvoid() f = { M };\n",
            "void() f = { lbl: };",
        ),
        ("#define M(a) #a\nvoid() f = M(5);\n", "void() f = \"5\" ;"),
        ("#define M(a) -a\nvoid() f = #M(5);\n", "void() f = -5 ;"),
        ("#define M(a) a\nvoid() f = M(#5);\n", "void() f = #5 ;"),
        (
            "#define H #\n#define F 5\nvoid() f = H F;\n",
            "void() f = # 5 ;",
        ),
        ("#define B #\nvoid() f = B5;\n", "void() f = B5;"),
    ] {
        assert_eq!(rendered(text, Dialect::Fteqcc), want, "{text:?}");
    }
}

// spec QC-9.7: the declarations of a compiled file are those of its expansion, kept from the
// last analysis, and there are none before one
#[test]
fn the_expansion_s_declarations_are_kept() {
    let files = [("a.qc", "#define D float x;\nD\n")];
    let (mut db, input) = module(&files, &["a.qc"], Dialect::Fteqcc);
    assert!(db.expanded_decls(FileId::new(0)).is_none());
    db.analyze_module(&input);
    let names: Vec<_> = db
        .expanded_decls(FileId::new(0))
        .unwrap()
        .decls
        .iter()
        .map(|decl| decl.name.clone())
        .collect();
    assert_eq!(names, ["x"]);
    assert!(db.expanded_decls(FileId::new(1)).is_none());
}

// spec QC-9.16: a builtin initialiser or a label a macro makes reads as the same text written
// in the file would: the FTEQCC `#` before its number (FTE-23.1), a `-` before a digit
// (FTE-23.4), a label's `:` (FTEF-18.23); a body that writes them apart is read apart
#[test]
fn rules_on_touching_tokens_read_a_macro_s_tokens_as_written() {
    let binding = |text: &str| {
        let rendered = rendered(text, Dialect::Fteqcc);
        let parse = qc_syntax::parse_preprocessed(rendered.as_bytes(), Dialect::Fteqcc);
        let errors: Vec<Code> = parse.errors().map(|d| d.code).collect();
        let function = lower_file(&parse, Dialect::Fteqcc)
            .decls
            .into_iter()
            .find(|decl| decl.name == "f")
            .and_then(|decl| decl.literal().cloned())
            .and_then(|literal| literal.builtin_function("f"))
            .map(|function| (function.number.get(), function.name));
        (errors, function)
    };
    let bound = |number: i32, name: &str| (vec![], Some((number, name.to_owned())));
    assert_eq!(binding("#define B #5\nvoid() f = B;\n"), bound(5, "f"));
    assert_eq!(binding("#define B #-5\nvoid() f = B;\n"), bound(-5, "f"));
    assert_eq!(
        binding("#define B #\"ex_a\"\nvoid() f = B;\n"),
        bound(0, "ex_a")
    );
    assert_eq!(
        binding("#define B #5:ex_a\nvoid() f = B;\n"),
        bound(5, "ex_a")
    );
    assert_eq!(binding("#define B # 5\nvoid() f = B;\n").0, [Code::E0209]);
    assert_eq!(binding("#define B #- 5\nvoid() f = B;\n").0, [Code::E0209]);
    let files = [("a.qc", "#define L lbl:\nvoid() f = { L goto lbl; };\n")];
    let (mut db, input) = module(&files, &["a.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    assert!(
        analysis.diagnostics().next().is_none(),
        "{:?}",
        codes(&analysis)
    );
}

// spec QC-9.16: through `Db::analyze_module` under FTEQCC, `#define L(x) x:` then `L(lbl)` used
// as a statement is a label (FTEF-18.23), as are `L(lbl )`, a variadic `V(lbl)` and a body
// with a comment before its `:`; with the `:` apart in the body, after `L(lbl/**/)`, after
// `V(lbl )` or with an empty expansion before the `:` it is not
#[test]
fn an_argument_against_a_body_token_reads_as_written_there() {
    let errors = |text: &str| {
        let files = [("a.qc", text)];
        let (mut db, input) = module(&files, &["a.qc"], Dialect::Fteqcc);
        codes(&db.analyze_module(&input))
    };
    let label = |define: &str, use_: &str| {
        errors(&format!("{define}\nvoid() f = {{ {use_} goto lbl; }};\n"))
    };
    for (define, use_) in [
        ("#define L(x) x:", "L(lbl)"),
        ("#define L(x) x:", "L(lbl )"),
        ("#define L(x) x/**/:", "L(lbl)"),
        ("#define L(x,y) x y:", "L(,lbl)"),
        ("#define V(...) __VA_ARGS__:", "V(lbl)"),
    ] {
        assert_eq!(label(define, use_), [], "{define} {use_}");
    }
    for (define, use_) in [
        ("#define L(x) x :", "L(lbl)"),
        ("#define L(x) x:", "L(lbl/**/)"),
        ("#define L(x,y) x y:", "L(lbl,)"),
        ("#define V(...) __VA_ARGS__:", "V(lbl )"),
        ("#define E\n#define L lbl E:", "L"),
        ("#define F(a) a\n#define L lbl F():", "L"),
    ] {
        assert!(
            label(define, use_).contains(&Code::E0301),
            "{define} {use_}"
        );
    }
}

// spec FTEF-14.13: through `Db::analyze_module` under FTEQCC a macro's name followed by `!`
// stays a name, "Unknown value", in the source, in a body and after an argument; followed by
// `=`, white space or the end of an expansion it expands
#[test]
fn a_macro_followed_by_a_byte_that_does_not_end_its_word_is_unknown() {
    let errors = |define: &str, use_: &str| {
        let text = format!("#define N 5\n{define}\nvoid() g = {{ local float x; x = {use_}; }};\n");
        let files = [("a.qc", text.as_str())];
        let (mut db, input) = module(&files, &["a.qc"], Dialect::Fteqcc);
        codes(&db.analyze_module(&input))
    };
    for (define, use_) in [
        ("", "N!=5"),
        ("#define M N!=5", "M"),
        ("#define A(a) a!=5", "A(N)"),
        ("", "N\\\n"),
    ] {
        assert_eq!(errors(define, use_), [Code::E0301], "{define} {use_}");
    }
    for (define, use_) in [
        ("", "N==5"),
        ("", "N !=5"),
        ("#define M N !=5", "M"),
        ("#define A(a) a !=5", "A(N)"),
        ("#define M N", "M !=5"),
    ] {
        assert_eq!(errors(define, use_), [], "{define} {use_}");
    }
}

// spec FTEF-14.14: a name `##` makes is rendered as its own text, so it defines and resolves
// like any other.
#[test]
fn a_pasted_name_resolves() {
    let files = [(
        "a.qc",
        "#define NET(x) float x; float x ##_net;\nNET(health)\nvoid() f = { health_net = 1; };\n",
    )];
    let (mut db, input) = module(&files, &["a.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    assert!(codes(&analysis).is_empty(), "{:?}", codes(&analysis));
    let names: Vec<_> = analysis
        .index
        .defs
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert!(names.contains(&"health_net"), "{names:?}");
}

/// The code, message and source text of every diagnostic of `text` compiled alone in
/// `dialect`.
fn diagnostics_of(text: &str, dialect: Dialect) -> Vec<(Code, String, String)> {
    let files = [("a.qc", text)];
    let (mut db, input) = module(&files, &["a.qc"], dialect);
    let analysis = db.analyze_module(&input);
    analysis
        .diagnostics()
        .map(|d| {
            let at = Location {
                file: d.file,
                span: d.diagnostic.span,
            };
            (
                d.diagnostic.code,
                d.diagnostic.message.clone(),
                text_at(&db, at),
            )
        })
        .collect()
}

/// A program's first diagnostic, its code and the source text it covers; `None` for none.
type FirstError = Option<(Code, &'static str)>;

/// A `#` first on its line of the preprocessor's output, each program's first diagnostic in
/// the vanilla and FTEQCC profiles (code and source text), and what id's `qcc` and the pinned
/// FTEQCC report for it (the oracles `cargo xtask oracles build` makes, run on 2026-10-20).
const HASH_FIRST_ON_ITS_LINE: [(&str, FirstError, FirstError); 6] = [
    // qcc: `"#" is not a type`; FTEQCC: "Explicit precompiler usage when not defined foo".
    (
        "/* c */#foo\nvoid() f = #5;\n",
        Some((Code::E0203, "#")),
        Some((Code::E0203, "#")),
    ),
    // qcc: "Bad builtin immediate"; FTEQCC: "Explicit precompiler usage when not defined foo".
    (
        "void() f =\n/* c */#foo;\n",
        Some((Code::E0209, "foo")),
        Some((Code::E0209, "foo")),
    ),
    // Both compile it, with builtin 5.
    ("void() f =\n/* c */#5;\n", None, None),
    // Later in a file, and after a comment that spans lines. qcc: `"#" is not a type`; FTEQCC:
    // "Explicit precompiler usage when not defined foo".
    (
        "float x;\n/* c */#foo\n",
        Some((Code::E0203, "#")),
        Some((Code::E0203, "#")),
    ),
    (
        "/* a\nb */ #foo\n",
        Some((Code::E0203, "#")),
        Some((Code::E0203, "#")),
    ),
    // A `#` a macro's body writes first on a line of the output. FTEQCC: "Explicit precompiler
    // usage when not defined unknown"; id's `qcc` has no macros (QC-9), so the vanilla row is
    // this project's own rule.
    (
        "#define H #\nH foo\n",
        Some((Code::E0203, "H")),
        Some((Code::E0203, "H")),
    ),
];

// spec QC-9.19: a `#` the preprocessor leaves first on its line of the output, after a comment
// at the line's start or from a macro's body, is the `#` token the parser reads, never a
// directive line it drops: both profiles refuse `/* c */#foo` and `void() f =` before
// `/* c */#foo;`, as id's `qcc` and the pinned FTEQCC do, and take `/* c */#5;`, and the
// preprocessor reports nothing of its own (FTEF-14.52)
#[test]
fn a_hash_first_on_its_line_of_the_output_is_code() {
    for (text, vanilla, fteqcc) in HASH_FIRST_ON_ITS_LINE {
        for (dialect, expected) in [(Dialect::Vanilla, vanilla), (Dialect::Fteqcc, fteqcc)] {
            let found = diagnostics_of(text, dialect);
            assert!(
                found.iter().all(|(code, _, _)| *code != Code::E0121),
                "{text:?} {dialect:?}: {found:?}"
            );
            let first = found.first().map(|(code, _, at)| (*code, at.as_str()));
            assert_eq!(first, expected, "{text:?} {dialect:?}: {found:?}");
        }
    }
}

// spec QC-9.19: under FTEQCC an included file's first line is read with no spaces skipped, so
// ` #define N 5` there is no directive (FTEF-14.52) and its `#` is code the parser refuses, as
// the pinned FTEQCC does ("Explicit precompiler usage when not defined define")
#[test]
fn an_indented_hash_on_an_included_file_s_first_line_is_code() {
    let files = [
        ("a.qc", "#include \"b.qc\"\nfloat x;\n"),
        ("b.qc", " #define N 5\n"),
    ];
    let (mut db, input) = module(&files, &["a.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    let found: Vec<(Code, FileId, String)> = analysis
        .diagnostics()
        .map(|d| {
            let at = Location {
                file: d.file,
                span: d.diagnostic.span,
            };
            (d.diagnostic.code, d.file, text_at(&db, at))
        })
        .collect();
    assert_eq!(
        found.first(),
        Some(&(Code::E0203, FileId::new(1), "#".to_owned())),
        "{found:?}"
    );
}

// spec FTEF-12.12: a compiled file's expansion is parsed with the flags FTEQCC's lexer read, a
// `#pragma flag` holding from the token after it, and parsed again when only the flags change
#[test]
fn an_expansion_is_parsed_with_the_lexer_s_flags() {
    let source = "#pragma flag enable qccx\nstring s = \"a\":\"b\";\nfloat x = %5;\n";
    let files = [("t.qc", source)];
    let (mut db, input) = module(&files, &["t.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    // `%5` is F313's "denormalized immediate", an error by default, and nothing else is.
    assert_eq!(codes(&analysis), [Code::E0125], "{:?}", analysis.syntax);
    let plain = "string s = \"a\":\"b\";\n";
    let (mut db, input) = module(&[("t.qc", plain)], &["t.qc"], Dialect::Fteqcc);
    assert!(!db.analyze_module(&input).syntax.is_empty());
    // The same rendered text under other flags is parsed again, not served from the cache.
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        format!("#pragma flag enable qccx\n{plain}").into_bytes(),
    );
    assert!(db.analyze_module(&input).syntax.is_empty());
}

// spec FTEF-12.12: a flag change holds from the token after the pragma, with built-in constants'
// values among the tokens before it
#[test]
fn lexer_flags_hold_from_the_right_token() {
    let source = concat!(
        "float x = __LINE__;\nstring f = __FILE__;\n",
        "#pragma flag enable qccx\n",
        "string s = \"a\":\"b\";\n",
    );
    let (mut db, input) = module(&[("t.qc", source)], &["t.qc"], Dialect::Fteqcc);
    let analysis = db.analyze_module(&input);
    assert!(analysis.syntax.is_empty(), "{:?}", analysis.syntax);
}

// spec GMQ-13.1, FTEF-32.7: `...(index, TYPE)` reads a variadic argument as TYPE in a function with
// `...`; outside one it is E0346
#[test]
fn gmqcc_reads_variadic_arguments() {
    let analyse = |text: &str| {
        let (mut db, mut input) = module(&[("a.qc", text)], &["a.qc"], Dialect::Gmqcc);
        input.command_line = CommandLine::new(&["-std=gmqcc"]);
        let analysis = db.analyze_module(&input);
        analysis
            .diagnostics()
            .filter(|d| d.diagnostic.code.severity() == qc_diag::Severity::Error)
            .map(|d| d.diagnostic.code)
            .collect::<Vec<_>>()
    };
    let read = "entity first(float a, ...) { entity e = ...(0, entity); return e; };\n";
    assert_eq!(analyse(read), []);
    let outside = "entity first(float a) { return ...(0, entity); };\n";
    assert_eq!(analyse(outside), [Code::E0346]);
}

// spec GMQ-22.3: under GMQCC an element of an array of fields picked inside `e.( )` is the field
// its index names, at a constant index or another, as under FTEQCC
#[test]
fn a_gmqcc_field_array_element_is_picked_inside_e_parens() {
    let found = |text: &str, dialect: Dialect| {
        let (mut db, mut input) = module(&[("a.qc", text)], &["a.qc"], dialect);
        if dialect == Dialect::Gmqcc {
            input.command_line = CommandLine::new(&["-std=gmqcc"]);
        }
        codes(&db.analyze_module(&input))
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

// spec GMQ-23.1: under GMQCC a parameter that repeats an earlier one's name is no error, and a
// use of the name is the first parameter; FTEQCC reports "Duplicate definition"
#[test]
fn a_repeated_parameter_name_is_the_first_parameter_under_gmqcc() {
    let found = |text: &str, dialect: Dialect| {
        let (mut db, mut input) = module(&[("a.qc", text)], &["a.qc"], dialect);
        if dialect == Dialect::Gmqcc {
            input.command_line = CommandLine::new(&["-std=gmqcc"]);
        }
        codes(&db.analyze_module(&input))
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
    let (mut db, mut input) = module(&[("a.qc", text)], &["a.qc"], Dialect::Gmqcc);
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

// spec GMQ-22.2: under GMQCC a constant index past an array of fields' end, picked inside
// `e.( )`, is reported as any array's is; the element's type is the field's
#[test]
fn a_gmqcc_field_array_element_past_the_end_is_reported() {
    let text = "entity self;\n.float _scores[4];\nvoid t() { float s = self.(_scores[9]); }\n";
    let (mut db, mut input) = module(&[("a.qc", text)], &["a.qc"], Dialect::Gmqcc);
    input.command_line = CommandLine::new(&["-std=gmqcc"]);
    let analysis = db.analyze_module(&input);
    assert!(codes(&analysis).contains(&Code::W0249));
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

// spec FTEF-15.12: the name after `...`, `...count` or `string...count`, is the variadic
// arguments' count, a `float` local of the body; a `type ...` is no parameter
#[test]
fn the_name_after_an_ellipsis_is_the_argument_count() {
    let text = "void f(float a, ...count) { float n = count; };\n\
                void g(float a, string...cmdargc) { float n = cmdargc; string s = ...(0, string); };\n\
                void h() { g(1, \"x\", \"y\"); f(2); };\n";
    let (mut db, mut input) = module(&[("a.qc", text)], &["a.qc"], Dialect::Gmqcc);
    input.command_line = CommandLine::new(&["-std=gmqcc"]);
    let analysis = db.analyze_module(&input);
    let codes: Vec<_> = analysis.diagnostics().map(|d| d.diagnostic.code).collect();
    assert_eq!(codes, Vec::<Code>::new());
    let count = analysis
        .index
        .defs()
        .iter()
        .find(|d| d.name == "cmdargc")
        .unwrap();
    assert_eq!(count.kind, DefKind::Local);
}

// spec PRJ-2.17: a PreQCC module is read with `-std=preqcc` and DOS's file rules, the others
// with the host's
// spec PRJ-5.19: the module's fixed names are the input's
#[test]
fn a_preqcc_module_reads_with_preqcc_rules() {
    let spec = |dialect| qc_project::Module {
        name: "lan".to_owned(),
        kind: qc_project::ModuleKind::Ssqc,
        src: PathBuf::from("PREPROGS.SRC"),
        dialect,
        target: qc_project::Target::Quake,
        output: PathBuf::from("progs.dat"),
        defines: Vec::new(),
        include_dirs: Vec::new(),
        fixed: vec!["QUAKE_WORLD".to_owned()],
        options: Vec::new(),
        graph: FileGraph::default(),
    };
    let preqcc = ModuleInput::from_module(&spec(qc_project::Dialect::Preqcc));
    assert_eq!(preqcc.command_line, CommandLine::new(&["-std=preqcc"]));
    assert_eq!(preqcc.file_rules, qc_preproc::FileRules::Dos);
    assert_eq!(preqcc.fixed, ["QUAKE_WORLD"]);
    let fteqcc = ModuleInput::from_module(&spec(qc_project::Dialect::Fteqcc));
    assert_eq!(fteqcc.command_line, CommandLine::default());
    assert_eq!(fteqcc.file_rules, qc_preproc::FileRules::Host);
}

// spec PRJ-7.4: under DOS's rules an `#include` finds the database's file in another case, and
// a file's text ends at its first Ctrl-Z
// spec PRJ-5.19: a fixed name keeps the module's value through the files
#[test]
fn a_dos_module_reads_the_database_by_dos_rules() {
    let files = [
        (
            "Main.qc",
            "#define QW\n#include \"DEFS.QH\"\n\x1a\nfloat after;\n",
        ),
        (
            "Defs.qh",
            "#ifdef QW\nfloat qw;\n#else\nfloat lan;\n#endif\n",
        ),
    ];
    let (mut db, mut input) = module(&files, &["Main.qc"], Dialect::Fteqcc);
    input.file_rules = qc_preproc::FileRules::Dos;
    input.fixed = vec!["QW".to_owned()];
    let analysis = db.analyze_module(&input);
    assert!(codes(&analysis).is_empty(), "{:?}", codes(&analysis));
    let names: Vec<_> = analysis
        .index
        .defs
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    assert_eq!(names, ["lan"]);
    input.file_rules = qc_preproc::FileRules::Host;
    let analysis = db.analyze_module(&input);
    assert!(
        codes(&analysis).contains(&Code::E0111),
        "{:?}",
        codes(&analysis)
    );
}
