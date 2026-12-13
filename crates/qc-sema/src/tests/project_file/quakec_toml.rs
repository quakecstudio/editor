// SPDX-License-Identifier: GPL-3.0-or-later

//! PRJ-2 quakec.toml: the tests that pin `docs/spec/project-file.md`, section PRJ-2.

use std::path::PathBuf;

use qc_preproc::CommandLine;
use qc_project::FileGraph;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;

// spec PRJ-2.17: the database reports the dialect it was set to.
#[test]
fn the_database_reports_its_dialect() {
    let mut db = Db::new();
    assert_eq!(db.dialect(), Dialect::Vanilla);
    db.set_dialect(Dialect::Fteqcc);
    assert_eq!(db.dialect(), Dialect::Fteqcc);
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
        game: None,
        defines: Vec::new(),
        include_dirs: Vec::new(),
        fixed: vec!["QUAKE_WORLD".to_owned()],
        options: Vec::new(),
        graph: FileGraph::default(),
        settings_files: Vec::new(),
    };
    let preqcc = ModuleInput::from_module(&spec(qc_project::Dialect::Preqcc));
    assert_eq!(preqcc.command_line, CommandLine::new(&["-std=preqcc"]));
    assert_eq!(preqcc.file_rules, qc_preproc::FileRules::Dos);
    assert_eq!(preqcc.fixed, ["QUAKE_WORLD"]);
    let fteqcc = ModuleInput::from_module(&spec(qc_project::Dialect::Fteqcc));
    assert_eq!(fteqcc.command_line, CommandLine::default());
    assert_eq!(fteqcc.file_rules, qc_preproc::FileRules::Host);
}
