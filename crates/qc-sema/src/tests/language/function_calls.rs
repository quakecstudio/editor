// SPDX-License-Identifier: GPL-3.0-or-later

//! QC-18 Function calls: the tests that pin `docs/spec/language.md`, section QC-18.

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::tests::fixtures::vanilla_checks::vanilla_body;
use crate::tests::{FILE, d};

// spec QC-18.8: a call needs a function; with arguments, one past a fixed list, one of another
// type and too few are errors; with none no count is checked
// spec QC-18.2: nine or more arguments are "More than eight parameters"
// spec QCD-4.3: E0303 "not a function"
// spec QCD-4.4: E0304 "too many parameters"
// spec QCD-4.5: E0305 "too few parameters"
// spec QCD-4.6: E0306 "type mismatch on parm N"
// spec QCD-4.7: E0307 "More than eight parameters"
#[test]
fn calls() {
    assert_eq!(vanilla_body("f1(1); f1(); va(1, \"x\", v);"), []);
    let cases = [
        ("a();", d(Code::E0303, "not a function")),
        ("f1(1, 2);", d(Code::E0304, "too many parameters")),
        ("f1(s);", d(Code::E0306, "type mismatch on parm 0")),
        (
            "va(1, 2, 3, 4, 5, 6, 7, 8, 9);",
            d(Code::E0307, "More than eight parameters"),
        ),
    ];
    for (statement, expected) in cases {
        assert_eq!(vanilla_body(statement), [expected], "{statement}");
    }
    let source =
        "void(float x, float y) f2;\nvoid() g = { f2(1); };\nvoid(float x, float y) f2 = {};\n";
    let mut db = Db::new();
    db.set_dialect(Dialect::Vanilla);
    db.set_file(FILE, PathBuf::from("t.qc"), source.as_bytes().to_vec());
    let found: Vec<(Code, String)> = db
        .analyze_module(&ModuleInput {
            compiled: vec![FILE],
            command_line: CommandLine::new::<&str>(&[]),
            ..ModuleInput::default()
        })
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect();
    assert_eq!(found, [d(Code::E0305, "too few parameters")]);
}
