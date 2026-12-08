// SPDX-License-Identifier: GPL-3.0-or-later

//! PRJ-7 Matching a name to a file: the tests that pin `docs/spec/project-file.md`, section PRJ-7.

use qc_diag::Code;
use qc_syntax::Dialect;

use crate::tests::fixtures::expansion::{analysis_codes, expansion_module};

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
    let (mut db, mut input) = expansion_module(&files, &["Main.qc"], Dialect::Fteqcc);
    input.file_rules = qc_preproc::FileRules::Dos;
    input.fixed = vec!["QW".to_owned()];
    let analysis = db.analyze_module(&input);
    assert!(
        analysis_codes(&analysis).is_empty(),
        "{:?}",
        analysis_codes(&analysis)
    );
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
        analysis_codes(&analysis).contains(&Code::E0111),
        "{:?}",
        analysis_codes(&analysis)
    );
}
