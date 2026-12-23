// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use std::path::{Path, PathBuf};

use qc_project::{MemoryLoader, normalize};
use qs_commands::{CommandError, Registry, Session};
use serde_json::json;

use crate::{
    Beyond, Config, EntryKind, Location, OPEN_FILE, OPEN_PROJECT, SymbolKind, Workbench,
    WorkbenchError, register,
};

const ROOT: &str = "/p";

fn path(name: &str) -> PathBuf {
    Path::new(ROOT).join(name)
}

/// A workbench whose loader holds `files`, `(path under ROOT, text)`, with no project open.
fn workbench(files: &[(&str, &str)]) -> Workbench<MemoryLoader> {
    let mut loader = MemoryLoader::new();
    for (name, text) in files {
        loader.insert(path(name), text.as_bytes().to_vec());
    }
    Workbench::new(loader, Config::default())
}

/// The ordinary project: a `progs.src` listing `defs.qc` and `code/world.qc`.
const PROJECT: &[(&str, &str)] = &[
    ("progs.src", "progs.dat\ndefs.qc\ncode/world.qc\n"),
    ("defs.qc", ".float health;\nfloat speed = 300;\n"),
    ("code/world.qc", "void() worldspawn = {};\n"),
];

fn opened(files: &[(&str, &str)]) -> Workbench<MemoryLoader> {
    let mut workbench = workbench(files);
    workbench.open_project(Path::new(ROOT)).unwrap();
    workbench
}

fn at(line: u32, column: u32) -> (u32, u32) {
    (line, column)
}

fn pair(location: Location) -> (u32, u32) {
    (location.line(), location.column())
}

#[test]
fn a_location_counts_lines_from_lf_and_columns_in_characters() {
    assert_eq!(pair(Location::of(b"", 0)), at(1, 1));
    assert_eq!(pair(Location::of(b"ab\ncd", 0)), at(1, 1));
    assert_eq!(pair(Location::of(b"ab\ncd", 2)), at(1, 3));
    assert_eq!(pair(Location::of(b"ab\ncd", 3)), at(2, 1));
    assert_eq!(pair(Location::of(b"ab\ncd", 4)), at(2, 2));
    assert_eq!(pair(Location::of(b"ab\ncd", 5)), at(2, 3));
    // Past the end is the end.
    assert_eq!(pair(Location::of(b"ab\ncd", 99)), at(2, 3));
    // A CR is a character of its line; only LF starts one.
    assert_eq!(pair(Location::of(b"a\r\nb", 2)), at(1, 3));
    assert_eq!(pair(Location::of(b"a\rb", 2)), at(1, 3));
    assert_eq!(pair(Location::of(b"a\r\nb", 3)), at(2, 1));
    // A two-byte character is one column.
    assert_eq!(pair(Location::of("\u{e9}x".as_bytes(), 2)), at(1, 2));
    // A byte that is not UTF-8 is one column, as its replacement character.
    assert_eq!(pair(Location::of(b"\xffx", 1)), at(1, 2));
    assert_eq!(pair(Location::of(b"\n\n\n", 3)), at(4, 1));
}

#[test]
fn the_tree_lists_directories_before_files_each_by_name() {
    let mut files = PROJECT.to_vec();
    files[0] = (
        "progs.src",
        "progs.dat\nz.qc\nAMTEST.QC\ndefs.qc\nAdmin.qc\ncode/world.qc\ncode/ai/fight.qc\n",
    );
    files.push(("z.qc", ""));
    files.push(("AMTEST.QC", ""));
    files.push(("Admin.qc", ""));
    files.push(("code/ai/fight.qc", ""));
    let workbench = opened(&files);
    let rows: Vec<(usize, String, bool)> = workbench
        .tree()
        .iter()
        .map(|e| (e.depth, e.name.clone(), e.kind == EntryKind::Directory))
        .collect();
    let expected = [
        (0, "code", true),
        (1, "ai", true),
        (2, "fight.qc", false),
        (1, "world.qc", false),
        // L-174: names without regard to case, as Finder and Zed list them.
        (0, "Admin.qc", false),
        (0, "AMTEST.QC", false),
        (0, "defs.qc", false),
        (0, "z.qc", false),
    ]
    .map(|(d, n, dir)| (d, n.to_owned(), dir));
    assert_eq!(rows, expected);
    let tree = workbench.tree();
    assert_eq!(tree[2].kind, EntryKind::File(path("code/ai/fight.qc")));
    let listed: Vec<PathBuf> = workbench.listed_files();
    let at = |name: &str| {
        listed
            .iter()
            .position(|p| *p == normalize(&path(name)))
            .unwrap()
    };
    assert!(at("Admin.qc") < at("AMTEST.QC") && at("AMTEST.QC") < at("defs.qc"));
}

// No spec statement: L-174: an edit that changes the project's files, as one to progs.src
// does, lists them in the tree again; an edit that changes none leaves the tree as it is
#[test]
fn the_tree_follows_an_edit_that_changes_the_files() {
    let mut loader = MemoryLoader::new();
    loader.insert(path("progs.src"), b"progs.dat\nworld.qc\n".to_vec());
    loader.insert(path("world.qc"), b"float x;\n".to_vec());
    loader.insert(path("extra.qc"), b"float y;\n".to_vec());
    let mut workbench = Workbench::new(loader, Config::default());
    workbench.open_project(Path::new(ROOT)).unwrap();
    let names = |workbench: &Workbench<MemoryLoader>| -> Vec<String> {
        workbench.tree().iter().map(|e| e.name.clone()).collect()
    };
    let before = names(&workbench);
    assert!(!before.contains(&"extra.qc".to_owned()), "{before:?}");
    workbench
        .update(&path("world.qc"), b"float z;\n".to_vec())
        .unwrap();
    assert_eq!(names(&workbench), before);
    workbench
        .update(
            &path("progs.src"),
            b"progs.dat\nworld.qc\nextra.qc\n".to_vec(),
        )
        .unwrap();
    let after = names(&workbench);
    assert!(after.contains(&"extra.qc".to_owned()), "{after:?}");
}

#[test]
fn a_file_outside_the_project_directory_is_placed_by_its_whole_path() {
    let mut loader = MemoryLoader::new();
    loader.insert(
        path("progs.src"),
        b"progs.dat\n../shared/defs.qc\n".to_vec(),
    );
    loader.insert("/shared/defs.qc", b"float x;\n".to_vec());
    let mut workbench = Workbench::new(loader, Config::default());
    workbench.open_project(Path::new(ROOT)).unwrap();
    let names: Vec<(usize, String)> = workbench
        .tree()
        .iter()
        .map(|e| (e.depth, e.name.clone()))
        .collect();
    assert!(names.contains(&(1, "shared".to_owned())), "{names:?}");
    assert!(names.contains(&(2, "defs.qc".to_owned())), "{names:?}");
}

#[test]
fn with_no_project_the_tree_and_problems_are_empty() {
    let workbench = workbench(&[]);
    assert!(workbench.tree().is_empty());
    assert!(workbench.problems().is_empty());
    assert!(workbench.project_symbols().is_empty());
    assert_eq!(workbench.root(), None);
    assert_eq!(workbench.open(), None);
}

#[test]
fn every_problem_has_its_file_and_where_its_span_starts() {
    let mut files = PROJECT.to_vec();
    files[2] = ("code/world.qc", "void() worldspawn = {};\nfloat = 3;\n");
    let workbench = opened(&files);
    let problems = workbench.problems();
    assert!(!problems.is_empty());
    let first = &problems[0];
    assert_eq!(first.path, path("code/world.qc"));
    assert!(first.diagnostic.is_error());
    assert_eq!(first.location.line(), 2);
    assert_eq!(
        Location::of(files[2].1.as_bytes(), first.diagnostic.span.start),
        first.location
    );
    assert!(
        problems.iter().all(|p| p.path == path("code/world.qc")),
        "{problems:?}"
    );
}

#[test]
fn problems_are_by_path_then_source_order() {
    let mut files = PROJECT.to_vec();
    files[1] = ("defs.qc", "float = 1;\nfloat = 2;\n");
    files[2] = ("code/world.qc", "float = 3;\n");
    let workbench = opened(&files);
    let order: Vec<(PathBuf, u32)> = workbench
        .problems()
        .iter()
        .map(|p| (p.path.clone(), p.location.line()))
        .collect();
    let mut sorted = order.clone();
    sorted.sort();
    assert_eq!(order, sorted);
    assert!(order.iter().any(|(p, _)| *p == path("defs.qc")));
    assert!(order.iter().any(|(p, _)| *p == path("code/world.qc")));
}

// No spec statement: each file opened gets one tab, in the order first opened; closing the
// open file's tab opens the one open before it (Zed's `activate_on_close: "history"`), else
// none; a tab not there is an error; opening another project closes every tab
#[test]
fn tabs_open_once_and_close_to_the_last_one_open() {
    let mut workbench = opened(PROJECT);
    let (defs, world, src) = (path("defs.qc"), path("code/world.qc"), path("progs.src"));
    for file in [&defs, &world, &defs, &src] {
        workbench.open_file(file, 0).unwrap();
    }
    assert_eq!(workbench.tabs(), [defs.clone(), world.clone(), src.clone()]);
    assert_eq!(
        workbench.history(),
        [src.clone(), defs.clone(), world.clone()]
    );
    workbench.open_file(&world, 0).unwrap();
    workbench.close_file(&world).unwrap();
    assert_eq!(workbench.open().unwrap().path(), src, "open before world");
    workbench.open_file(&defs, 0).unwrap();
    workbench.close_file(&defs).unwrap();
    assert_eq!(workbench.open().unwrap().path(), src, "not the neighbour");
    workbench.open_file(&defs, 0).unwrap();
    workbench.close_file(&src).unwrap();
    assert_eq!(
        workbench.open().unwrap().path(),
        defs,
        "a tab not open stays"
    );
    assert!(matches!(
        workbench.close_file(&world),
        Err(WorkbenchError::NoFile { .. })
    ));
    workbench.close_file(&defs).unwrap();
    assert!(workbench.open().is_none());
    assert!(workbench.tabs().is_empty());
    workbench.open_file(&defs, 0).unwrap();
    workbench.open_file(&world, 0).unwrap();
    // Closing a tab that is not the open file leaves the open file.
    workbench.close_file(&defs).unwrap();
    assert_eq!(workbench.open().unwrap().path(), world);
    workbench.open_project(Path::new(ROOT)).unwrap();
    assert!(workbench.tabs().is_empty());
}

// No spec statement: an edit marks a file unsaved until it is saved; a closed tab keeps its
// unsaved text, shown when it is opened again
#[test]
fn edits_are_unsaved_until_saved_and_survive_a_closed_tab() {
    let dir = std::env::temp_dir().join(format!("qs-workbench-unsaved-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("defs.qc");
    std::fs::write(dir.join("progs.src"), "progs.dat\ndefs.qc\n").unwrap();
    std::fs::write(&file, "float a;\n").unwrap();
    let mut workbench = Workbench::new(qc_project::FsLoader, Config::default());
    workbench.open_project(&dir).unwrap();
    workbench.open_file(&file, 0).unwrap();
    assert!(!workbench.is_unsaved(&file));
    workbench.update(&file, b"float b;\n".to_vec()).unwrap();
    assert!(workbench.is_unsaved(&file));
    workbench.close_file(&file).unwrap();
    workbench.open_file(&file, 0).unwrap();
    assert_eq!(workbench.open().unwrap().text(), b"float b;\n");
    assert!(workbench.is_unsaved(&file));
    workbench.save(&file).unwrap();
    assert!(!workbench.is_unsaved(&file));
    assert_eq!(std::fs::read(&file).unwrap(), b"float b;\n");
}

// No spec statement: the breadcrumb names the last definition written at or before the caret,
// none before the first; L-166: on a definition's line before its name, as at its first column,
// it names that definition, not the one before
#[test]
fn the_definition_at_a_caret_is_the_last_one_before_it() {
    let mut workbench = opened(PROJECT);
    workbench.open_file(&path("defs.qc"), 0).unwrap();
    let open = workbench.open().unwrap();
    let names: Vec<_> = open.outline().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["health", "speed"]);
    let at = |offset| open.symbol_at(offset).map(|s| s.name.as_str());
    let speed = open.outline()[1].range.span.start;
    assert_eq!(at(0), Some("health"), "the first column of its line");
    assert_eq!(at(speed - 1), Some("speed"), "before the name, on its line");
    assert_eq!(at(speed - 6), Some("speed"), "the first column of its line");
    assert_eq!(at(speed - 7), Some("health"), "the end of the line before");
    assert_eq!(at(speed), Some("speed"));
    assert_eq!(at(usize::MAX), Some("speed"));
    workbench
        .update(&path("defs.qc"), b"// notes\n.float health;\n".to_vec())
        .unwrap();
    let open = workbench.open().unwrap();
    assert_eq!(
        open.symbol_at(0).map(|s| s.name.as_str()),
        None,
        "before the first"
    );
    // Two definitions on one line: between them, the caret is in the first.
    workbench
        .update(&path("defs.qc"), b"float a; float b;\n".to_vec())
        .unwrap();
    let open = workbench.open().unwrap();
    assert_eq!(open.symbol_at(9).map(|s| s.name.as_str()), Some("a"));
    assert_eq!(open.symbol_at(15).map(|s| s.name.as_str()), Some("b"));
}

#[test]
fn opening_a_file_moves_its_caret_and_counts_each_open() {
    let mut workbench = opened(PROJECT);
    let location = workbench.open_file(&path("defs.qc"), 15).unwrap();
    assert_eq!(pair(location), at(2, 1));
    let open = workbench.open().unwrap();
    assert_eq!(open.path(), path("defs.qc"));
    assert_eq!(open.offset(), 15);
    let first = open.generation();
    workbench.open_file(&path("defs.qc"), 15).unwrap();
    assert_ne!(workbench.open().unwrap().generation(), first);
    // The end of the file is a place for the caret.
    let len = PROJECT[1].1.len();
    let end = workbench.open_file(&path("defs.qc"), len).unwrap();
    assert_eq!(pair(end), at(3, 1));
    // The path is normalized as the project graph names it.
    workbench
        .open_file(Path::new("/p/code/../defs.qc"), 0)
        .unwrap();
    assert_eq!(workbench.open().unwrap().path(), path("defs.qc"));
}

#[test]
fn a_file_that_cannot_be_read_or_an_offset_past_its_end_is_refused() {
    let mut workbench = opened(PROJECT);
    workbench.open_file(&path("defs.qc"), 0).unwrap();
    let before = workbench.open().cloned();
    let missing = workbench.open_file(&path("nowhere.qc"), 0).unwrap_err();
    assert!(
        matches!(&missing, WorkbenchError::NoFile { path: p } if *p == path("nowhere.qc")),
        "{missing:?}"
    );
    assert!(missing.to_string().contains("nowhere.qc"));
    let len = PROJECT[1].1.len();
    let past = workbench
        .open_file(&path("defs.qc"), len.saturating_add(1))
        .unwrap_err();
    assert!(
        matches!(past, WorkbenchError::Offset { offset, len: l, .. } if offset == len + 1 && l == len),
        "{past:?}"
    );
    assert!(past.to_string().contains("past the end"));
    assert_eq!(
        workbench.open().cloned(),
        before,
        "a refused open changes nothing"
    );
}

#[test]
fn opening_a_project_closes_the_open_file() {
    let mut workbench = opened(PROJECT);
    workbench.open_file(&path("defs.qc"), 0).unwrap();
    workbench.open_project(Path::new(ROOT)).unwrap();
    assert_eq!(workbench.open(), None);
    assert_eq!(workbench.root(), Some(Path::new(ROOT)));
}

#[test]
fn a_project_that_fails_to_open_leaves_the_one_open_before() {
    let mut files = PROJECT.to_vec();
    files.push(("bad/quakec.toml", "[project\n"));
    let mut workbench = opened(&files);
    workbench.open_file(&path("defs.qc"), 0).unwrap();
    let error = workbench.open_project(&path("bad")).unwrap_err();
    assert!(matches!(error, WorkbenchError::Project(_)), "{error:?}");
    assert!(std::error::Error::source(&error).is_some());
    assert_eq!(workbench.root(), Some(Path::new(ROOT)));
    assert_eq!(workbench.open().unwrap().path(), path("defs.qc"));
    assert_eq!(workbench.tree().len(), 3, "the project is read again");
}

#[test]
fn the_outline_and_project_symbols_come_from_the_analysis() {
    let mut workbench = opened(PROJECT);
    workbench.open_file(&path("defs.qc"), 0).unwrap();
    let open = workbench.open().unwrap();
    assert_eq!(open.text(), PROJECT[1].1.as_bytes());
    let outline: Vec<(String, SymbolKind)> = open
        .outline()
        .iter()
        .map(|s| (s.name.clone(), s.kind))
        .collect();
    assert_eq!(
        outline,
        [
            ("health".to_owned(), SymbolKind::Field),
            ("speed".to_owned(), SymbolKind::Constant),
        ]
    );
    let names: Vec<String> = workbench
        .project_symbols()
        .iter()
        .map(|s| s.name.clone())
        .collect();
    assert_eq!(names, ["worldspawn", "health", "speed"]);
}

fn session(files: &[(&str, &str)]) -> Session<Workbench<MemoryLoader>> {
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    Session::new(workbench(files), registry)
}

#[test]
fn the_commands_open_a_project_and_a_file_outside_the_history() {
    let mut session = session(PROJECT);
    let opened = session
        .execute(OPEN_PROJECT, json!({ "path": ROOT }))
        .unwrap();
    assert_eq!(opened, json!({ "files": 2 }));
    let file = session
        .execute(OPEN_FILE, json!({ "path": "/p/defs.qc", "offset": 15 }))
        .unwrap();
    assert_eq!(
        file,
        json!({
            "path": qc_project::normalize(&path("defs.qc")),
            "location": { "line": 2, "column": 1 }
        }),
        "the path as the project graph names it, with this OS's separators"
    );
    let start = session
        .execute(OPEN_FILE, json!({ "path": "/p/defs.qc" }))
        .unwrap();
    assert_eq!(start["location"], json!({ "line": 1, "column": 1 }));
    assert_eq!(session.context().open().unwrap().offset(), 0);
    // L-162: file.open takes a line and column, as the symbol tools do.
    let by_line = session
        .execute(
            OPEN_FILE,
            json!({ "path": "/p/defs.qc", "line": 2, "column": 1 }),
        )
        .unwrap();
    assert_eq!(by_line["location"], json!({ "line": 2, "column": 1 }));
    assert_eq!(session.context().open().unwrap().offset(), 15);
    assert!(
        session
            .execute(OPEN_FILE, json!({ "path": "/p/defs.qc", "line": 2 }))
            .is_err()
    );
    assert_eq!(session.undo_depth(), 0, "opening is not in the history");
}

#[test]
fn a_command_that_cannot_open_its_target_fails() {
    let mut session = session(PROJECT);
    let error = session
        .execute(OPEN_FILE, json!({ "path": "/p/nowhere.qc" }))
        .unwrap_err();
    assert!(matches!(error, CommandError::Failed { .. }), "{error:?}");
    let mut files = PROJECT.to_vec();
    files.push(("quakec.toml", "[project\n"));
    let mut session = self::session(&files);
    let error = session
        .execute(OPEN_PROJECT, json!({ "path": ROOT }))
        .unwrap_err();
    assert!(matches!(error, CommandError::Failed { .. }), "{error:?}");
    // L-162: a line with no column is no place.
    let error = session
        .execute(OPEN_FILE, json!({ "path": "/p/defs.qc", "line": 3 }))
        .unwrap_err();
    assert!(error.to_string().contains("give the place"), "{error}");
    let error = session
        .execute(OPEN_FILE, json!({ "path": "/p/defs.qc", "row": 3 }))
        .unwrap_err();
    assert!(
        matches!(error, CommandError::InvalidParams { .. }),
        "{error:?}"
    );
}

#[test]
fn the_config_applies_from_the_next_open() {
    let files = [
        ("progs.src", "progs.dat\na.qc\n"),
        (
            "a.qc",
            "void() f = { local float i; for (i = 0; i < 3; i++) {} };\n",
        ),
    ];
    let mut workbench = opened(&files);
    workbench.set_config(Config {
        dialect: Some(qc_project::Dialect::Vanilla),
        ..Config::default()
    });
    workbench.open_project(Path::new(ROOT)).unwrap();
    let vanilla = workbench.problems().len();
    workbench.set_config(Config {
        dialect: Some(qc_project::Dialect::Fteqcc),
        ..Config::default()
    });
    assert_eq!(
        workbench.problems().len(),
        vanilla,
        "not before the next open"
    );
    workbench.open_project(Path::new(ROOT)).unwrap();
    let fteqcc = workbench.problems().len();
    assert!(vanilla > fteqcc, "{vanilla} > {fteqcc}");
}

// No spec statement: P4-13, file.read answers a file's current text, the editor's unsaved one
// when it has one, else what is read; a file that cannot be read is an error
#[test]
fn file_read_answers_the_current_text() {
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    let mut session = Session::new(
        opened(&[("progs.src", "progs.dat\na.qc\n"), ("a.qc", "float a;\n")]),
        registry,
    );
    let read = |session: &mut Session<Workbench<MemoryLoader>>| {
        session
            .execute("file.read", json!({ "path": path("a.qc") }))
            .unwrap()
    };
    let saved = read(&mut session);
    assert_eq!(saved["text"], "float a;\n");
    assert_eq!(saved["unsaved"], false);
    session
        .execute(
            "file.update",
            json!({ "path": path("a.qc"), "text": "float b;\n" }),
        )
        .unwrap();
    let edited = read(&mut session);
    assert_eq!(edited["text"], "float b;\n");
    assert_eq!(edited["unsaved"], true);
    assert!(
        session
            .execute("file.read", json!({ "path": path("nope.qc") }))
            .is_err()
    );
}

// No spec statement: P4-34: file.format formats the open file's text, which is then unsaved;
// formatting it again changes nothing
#[test]
fn file_format_formats_the_text_and_leaves_it_unsaved() {
    let dir = std::env::temp_dir().join(format!("qs-wb-format-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    let world = dir.join("world.qc");
    std::fs::write(&world, "void() worldspawn =\n{\n  local float a;   \n};\n").unwrap();
    let mut registry = qs_commands::Registry::new();
    crate::register(&mut registry).unwrap();
    let mut s = qs_commands::Session::new(
        crate::Workbench::new(qc_project::FsLoader, crate::Config::default()),
        registry,
    );
    s.execute("project.open", serde_json::json!({ "path": dir }))
        .unwrap();
    s.execute("file.open", serde_json::json!({ "path": world }))
        .unwrap();
    let first = s
        .execute(crate::FORMAT_FILE, serde_json::json!({ "path": world }))
        .unwrap();
    assert_eq!(first, serde_json::json!({ "changed": true }));
    let open = s.context().open().unwrap();
    assert_eq!(
        open.text(),
        b"void() worldspawn =\n{\n\tlocal float a;\n};\n"
    );
    assert!(s.context().is_unsaved(&world));
    let again = s
        .execute(crate::FORMAT_FILE, serde_json::json!({ "path": world }))
        .unwrap();
    assert_eq!(again, serde_json::json!({ "changed": false }));
}

// No spec statement: P4-34, the acceptance criterion through the commands: code.actions lists
// the fix for the unused local at the caret, code.fix applies it and the warning goes; the
// inlay hints name each argument's parameter
#[test]
fn quick_fixes_and_inlay_hints_through_the_commands() {
    let dir = std::env::temp_dir().join(format!("qs-wb-fix-{}", std::process::id()));
    let _gone = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("progs.src"), "progs.dat\nworld.qc\n").unwrap();
    let world = dir.join("world.qc");
    let text = "void(float a, float b) g = {};\nvoid() worldspawn =\n{\n\tlocal float x;\n\tg (1, 2);\n};\n";
    std::fs::write(&world, text).unwrap();
    let mut registry = qs_commands::Registry::new();
    crate::register(&mut registry).unwrap();
    let mut s = qs_commands::Session::new(
        crate::Workbench::new(qc_project::FsLoader, crate::Config::default()),
        registry,
    );
    s.execute("project.open", serde_json::json!({ "path": dir }))
        .unwrap();
    s.execute("file.open", serde_json::json!({ "path": world }))
        .unwrap();
    let at = text.find("x;").unwrap();
    let listed = s
        .execute(
            crate::CODE_ACTIONS,
            serde_json::json!({ "path": world, "offset": at }),
        )
        .unwrap();
    assert_eq!(listed[0]["title"], "Remove the unused local x");
    assert_eq!(listed[0]["code"], "W0321");
    let warned = |s: &qs_commands::Session<crate::Workbench<qc_project::FsLoader>>| {
        s.context()
            .problems()
            .iter()
            .any(|p| p.diagnostic.code.as_str() == "W0321")
    };
    assert!(warned(&s));
    s.execute(
        crate::CODE_FIX,
        serde_json::json!({ "path": world, "offset": at }),
    )
    .unwrap();
    let has_local = |s: &qs_commands::Session<crate::Workbench<qc_project::FsLoader>>| {
        String::from_utf8_lossy(s.context().open().unwrap().text()).contains("local float x")
    };
    assert!(!has_local(&s));
    assert!(!warned(&s), "the warning went with the local");
    // Undo takes the fix back and redo makes it again, as for any other edit.
    assert_eq!(s.undo().unwrap().as_str(), crate::CODE_FIX);
    assert!(has_local(&s));
    assert_eq!(s.redo().unwrap().as_str(), crate::CODE_FIX);
    assert!(!has_local(&s));
    assert!(
        s.execute(
            crate::CODE_FIX,
            serde_json::json!({ "path": world, "offset": 0 })
        )
        .is_err()
    );
    let hints = s
        .execute(crate::INLAY_HINTS, serde_json::json!({ "path": world }))
        .unwrap();
    let names: Vec<&str> = hints
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["a", "b"]);
}

// No spec statement: P6-40: a map command's error reads the same when the workbench carries
// it, and its cause is still reached
#[test]
fn the_workbench_shows_a_map_error_as_it_is() {
    use std::error::Error as _;

    use qs_map_edit::MapEditError;

    assert_eq!(
        WorkbenchError::from(MapEditError::NoMap).to_string(),
        "no map is open"
    );
    let save = || MapEditError::Save {
        path: PathBuf::from("a.map"),
        error: std::io::Error::other("full"),
    };
    let carried = WorkbenchError::from(save());
    assert_eq!(carried.to_string(), save().to_string());
    assert_eq!(carried.to_string(), "a.map: cannot be written: full");
    assert_eq!(
        carried.source().map(ToString::to_string),
        Some("full".to_owned())
    );
    assert!(WorkbenchError::from(MapEditError::NoMap).source().is_none());
}

// No spec statement: L-134: a line and column turn back into the byte offset Location::of
// gives, at every byte that starts a character, a line's end included; one past is no place
#[test]
fn a_location_turns_back_into_its_offset() {
    let text = [
        b"ab\n".as_slice(),
        "\u{e9}t".as_bytes(),
        &[0xff, 0xfe],
        b"\n\nlast",
    ]
    .concat();
    let starts = (0..=text.len()).filter(|&at| at != 4);
    for offset in starts {
        let location = Location::of(&text, offset);
        assert_eq!(location.offset_in(&text), Ok(offset), "{offset}");
    }
    assert_eq!(Location::new(1, 3).offset_in(b"ab\ncd"), Ok(2));
    assert_eq!(Location::new(2, 3).offset_in(b"ab\ncd"), Ok(5));
    // L-162: a column past a line's end is told apart from a line the text lacks.
    assert_eq!(
        Location::new(1, 4).offset_in(b"ab\ncd"),
        Err(Beyond::PastEnd { length: 2 })
    );
    assert_eq!(
        Location::new(3, 1).offset_in(b"ab\ncd"),
        Err(Beyond::NoLine { lines: 2 })
    );
    assert_eq!(Location::new(0, 1).offset_in(b"ab"), Err(Beyond::Zero));
    assert_eq!(Location::new(1, 0).offset_in(b"ab"), Err(Beyond::Zero));
    assert_eq!(Location::new(1, 1).offset_in(b""), Ok(0));
}

// No spec statement: L-134: the commands asked at a place take the line and column answers
// give as well as a byte offset, and refuse a place the file does not have, none, or two
#[test]
fn a_place_is_an_offset_or_a_line_and_column() {
    let mut session = session(PROJECT);
    session
        .execute(OPEN_PROJECT, json!({ "path": ROOT }))
        .unwrap();
    let speed = ".float health;\nfloat speed".len() - 1;
    let by_offset = session
        .execute(
            "symbol.hover",
            json!({ "path": "/p/defs.qc", "offset": speed }),
        )
        .unwrap();
    let by_line = session
        .execute(
            "symbol.hover",
            json!({ "path": "/p/defs.qc", "line": 2, "column": 8 }),
        )
        .unwrap();
    assert_eq!(by_offset, by_line);
    assert_eq!(
        by_line["place"]["location"],
        json!({ "line": 2, "column": 7 })
    );
    let definition = session
        .execute(
            "symbol.definition",
            json!({ "path": "/p/defs.qc", "line": 2, "column": 7 }),
        )
        .unwrap();
    assert_eq!(definition["start"], speed - 4);
    let refused = |session: &mut Session<Workbench<MemoryLoader>>, params| match session
        .execute("symbol.hover", params)
        .unwrap_err()
    {
        CommandError::Failed { error, .. } => error.to_string(),
        other => format!("not a failure: {other:?}"),
    };
    assert!(
        refused(
            &mut session,
            json!({ "path": "/p/defs.qc", "line": 9, "column": 1 })
        )
        .contains("the file has no line 9: it has 3 lines"),
    );
    // L-162: the line is there; only the column is past its end, which is told with its length.
    let past = refused(
        &mut session,
        json!({ "path": "/p/defs.qc", "line": 1, "column": 40 }),
    );
    assert!(
        past.contains(
            "line 1 has 14 characters, so column 40 is past its end; its last column is 15"
        ),
        "{past}"
    );
    assert!(
        refused(&mut session, json!({ "path": "/p/defs.qc", "offset": 999 }))
            .contains("past the end"),
    );
    for params in [
        json!({ "path": "/p/defs.qc" }),
        json!({ "path": "/p/defs.qc", "line": 2 }),
        json!({ "path": "/p/defs.qc", "offset": 1, "line": 1, "column": 2 }),
    ] {
        assert!(refused(&mut session, params).contains("give the place"));
    }
}

// No spec statement: L-149: another project is refused while the open one has unsaved changes,
// naming them; once they are saved it opens, and the last project's open file is neither in its
// tree nor checked with it
#[test]
fn another_project_leaves_the_last_ones_files_behind() {
    let dir = std::env::temp_dir().join(format!("qs-wb-switch-{}", std::process::id()));
    let (mine, theirs) = (dir.join("mine"), dir.join("theirs"));
    for (root, code) in [
        (&mine, "void() worldspawn = {};\n"),
        (&theirs, "void() main = {};\n"),
    ] {
        std::fs::create_dir_all(root).unwrap();
        std::fs::write(root.join("progs.src"), "progs.dat\nmain.qc\n").unwrap();
        std::fs::write(root.join("main.qc"), code).unwrap();
    }
    let mut workbench = Workbench::new(qc_project::FsLoader, Config::default());
    workbench.open_project(&mine).unwrap();
    let mine_main = mine.join("main.qc");
    workbench.open_file(&mine_main, 0).unwrap();
    workbench
        .update(
            &mine_main,
            b"void() worldspawn = { nowhere(); };\n".to_vec(),
        )
        .unwrap();
    let refused = workbench.open_project(&theirs).unwrap_err();
    assert!(
        matches!(&refused, WorkbenchError::UnsavedChanges { paths } if *paths == [mine_main.clone()]),
        "{refused:?}"
    );
    assert!(
        refused
            .to_string()
            .contains("throw them away (file.revert)"),
        "{refused}"
    );
    assert_eq!(workbench.root(), Some(mine.as_path()));
    workbench.save(&mine_main).unwrap();
    workbench.open_project(&theirs).unwrap();
    let named: Vec<&str> = workbench
        .tree()
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    assert!(!named.contains(&"mine"), "{named:?}");
    assert!(
        workbench
            .problems()
            .iter()
            .all(|problem| !problem.path.starts_with(&mine)),
        "{:?}",
        workbench.problems()
    );
    // Opening the same project again keeps its own open file's text.
    workbench.open_file(&theirs.join("main.qc"), 0).unwrap();
    workbench.open_project(&theirs).unwrap();
}

// No spec statement: L-160: the project's files and its tree list its maps, tests, project
// files and other text files beside the sources it compiles, but not its build folder's, a
// hidden folder's or a file of another kind; nor, L-164, the map editor's backups, which are
// no project map
#[test]
fn the_project_lists_its_maps_tests_and_project_files() {
    let root = std::env::temp_dir().join(format!("qs-wb-listed-{}", std::process::id()));
    for (name, text) in [
        ("progs.src", "progs.dat\nmain.qc\n"),
        ("main.qc", "void() worldspawn = {};\n"),
        ("maps/room.map", "{\n\"classname\" \"worldspawn\"\n}\n"),
        ("tests/start.scenario", "map room\n"),
        ("notes.txt", "to do\n"),
        ("build/mod/maps/room.map", "{\n}\n"),
        ("maps/autosave/room.1.map", "{\n}\n"),
        (".git/HEAD.txt", "ref\n"),
        ("gfx/pop.lmp", "\0"),
    ] {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    let mut session = Session::new(
        Workbench::new(qc_project::FsLoader, Config::default()),
        registry,
    );
    session
        .execute(OPEN_PROJECT, json!({ "path": root }))
        .unwrap();
    let files: Vec<PathBuf> =
        serde_json::from_value(session.execute("project.files", json!({})).unwrap()).unwrap();
    let names: Vec<String> = files
        .iter()
        .map(|file| {
            file.strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    assert_eq!(
        names,
        [
            "main.qc",
            "maps/room.map",
            "notes.txt",
            "progs.src",
            "tests/start.scenario"
        ]
    );
    let tree: Vec<&str> = session
        .context()
        .tree()
        .iter()
        .map(|entry| entry.name.as_str())
        .collect();
    for name in ["room.map", "start.scenario", "progs.src", "notes.txt"] {
        assert!(tree.contains(&name), "{name}: {tree:?}");
    }
    assert!(
        !tree.contains(&"build") && !tree.contains(&"pop.lmp") && !tree.contains(&"autosave"),
        "{tree:?}"
    );
    assert_eq!(
        session.context().project_maps(),
        [root.join("maps/room.map")]
    );
}
