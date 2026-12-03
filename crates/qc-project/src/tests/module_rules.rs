// SPDX-License-Identifier: GPL-3.0-or-later

//! A module's fixed names (PRJ-5.19) and the PreQCC dialect's DOS rules for its files (PRJ-7.4).

use super::{GraphSpec, build, diags, names};
use crate::FileRules;

/// A PreQCC-style module: `PREPROGS.SRC` holding `body`, with the other `files`, under `rules`
/// on a file system that matches case.
fn preqcc(body: &str, files: &[(&str, &str)], rules: FileRules) -> crate::FileGraph {
    let mut all = vec![("PREPROGS.SRC", body)];
    all.extend_from_slice(files);
    build(&GraphSpec {
        files: &all,
        src: "preprogs.src",
        dialect: qc_lexer::Dialect::Fteqcc,
        file_rules: rules,
        ..GraphSpec::default()
    })
}

// spec PRJ-7.4: under DOS's rules each component of a name opens the entry its directory
// stores in another case, on a host that matches case, with no W0402, the entry's path in
// the stored spelling
#[test]
fn dos_rules_open_a_name_in_any_case_on_every_host() {
    let body = "#include \"defs.qc\"\n#include \"sub/combat.qc\"\n";
    let files = [("Defs.qc", ""), ("SUB/COMBAT.QC", "")];
    let graph = preqcc(body, &files, FileRules::Dos);
    assert_eq!(names(&graph), ["PREPROGS.SRC", "Defs.qc", "SUB/COMBAT.QC"]);
    assert!(graph.diagnostics.is_empty(), "{:?}", diags(&graph));

    // spec PRJ-7.1: the host's rules on a file system that matches case open neither.
    let host = build(&GraphSpec {
        files: &[("preprogs.src", body), files[0], files[1]],
        src: "preprogs.src",
        dialect: qc_lexer::Dialect::Fteqcc,
        ..GraphSpec::default()
    });
    assert_eq!(names(&host), ["preprogs.src"]);
    assert_eq!(diags(&host).len(), 2, "{:?}", diags(&host));
}

// spec PRJ-7.4: a component no entry matches in any case is kept as written, and the file does
// not open
#[test]
fn dos_rules_keep_a_name_no_entry_matches() {
    let graph = preqcc("#include \"gone.qc\"\n", &[("Defs.qc", "")], FileRules::Dos);
    assert_eq!(names(&graph), ["PREPROGS.SRC"]);
    assert_eq!(diags(&graph), ["E0111 PREPROGS.SRC:1"]);
}

// spec PRJ-7.4: under DOS's rules a file's text ends before its first Ctrl-Z byte, so a
// directive after it is not read; the host's rules read past it
#[test]
fn dos_rules_end_a_file_at_its_first_ctrl_z() {
    let body = "#include \"a.qc\"\n\x1a\n#include \"b.qc\"\n";
    let files = [
        ("a.qc", "\x1a\n#include \"c.qc\"\n"),
        ("b.qc", ""),
        ("c.qc", ""),
    ];
    let graph = preqcc(body, &files, FileRules::Dos);
    assert_eq!(names(&graph), ["PREPROGS.SRC", "a.qc"]);
    let host = build(&GraphSpec {
        files: &[("PREPROGS.SRC", body), files[0], files[1], files[2]],
        src: "PREPROGS.SRC",
        dialect: qc_lexer::Dialect::Fteqcc,
        ..GraphSpec::default()
    });
    assert_eq!(
        names(&host),
        ["PREPROGS.SRC", "a.qc", "c.qc", "b.qc"],
        "{:?}",
        diags(&host)
    );
}

/// Team Fortress's OPTIONS.QC in small: a file that defines NET and undefines Q, then picks
/// files by them.
const OPTIONS: &str = "#define NET\n#undef Q\n#append NET more\n\
    #ifdef NET\n#include \"net.qc\"\n#else\n#include \"lan.qc\"\n#endif\n\
    #ifdef Q\n#include \"q.qc\"\n#endif\n";

const CHOICES: [(&str, &str); 3] = [("net.qc", ""), ("lan.qc", ""), ("q.qc", "")];

fn options(defines: &[&str], fixed: &[&str]) -> Vec<String> {
    let mut all = vec![("main.src", OPTIONS)];
    all.extend_from_slice(&CHOICES);
    let graph = build(&GraphSpec {
        files: &all,
        src: "main.src",
        defines,
        fixed,
        dialect: qc_lexer::Dialect::Fteqcc,
        ..GraphSpec::default()
    });
    assert!(graph.diagnostics.is_empty(), "{:?}", diags(&graph));
    names(&graph)
}

// spec PRJ-5.19: a fixed name keeps the module's value through every file: a #define, #append
// or #undef of it changes nothing, so #ifdef chooses files by the module's value; a name not
// fixed follows the file
#[test]
fn a_fixed_name_keeps_the_modules_value_in_the_graph() {
    assert_eq!(options(&["Q"], &[]), ["main.src", "net.qc"]);
    assert_eq!(
        options(&["Q"], &["NET", "Q"]),
        ["main.src", "lan.qc", "q.qc"]
    );
    assert_eq!(options(&["Q", "NET"], &["NET"]), ["main.src", "net.qc"]);
    assert_eq!(options(&[], &["Q"]), ["main.src", "net.qc"]);
}
