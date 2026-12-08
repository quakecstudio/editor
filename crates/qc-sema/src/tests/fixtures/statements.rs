// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Statements as FTEQCC checks them (`docs/spec/dialect-fteqcc.md` FTEF-34). Each case's
//! diagnostics are the pinned FTEQCC's on the standard target (2026-10-27); a warning its
//! settings make an error is `E0125` (F313).

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::tests::{FILE, diags};

pub(in crate::tests) const STATEMENT_DEFS: &str = "entity self; .float nextthink; float time; float a; string s; vector v; \
                    int i; __variant vr;\n";

/// The diagnostics of a function `g` returning `ret` with the body `body`.
pub(in crate::tests) fn function(ret: &str, body: &str) -> Vec<(Code, String)> {
    diags(&format!("{STATEMENT_DEFS}{ret}() g = {{ {body} }};\n"))
}

/// Each diagnostic of `source` with its line, counted from 1.
pub(in crate::tests) fn lined(source: &str) -> Vec<(u32, String)> {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(FILE, PathBuf::from("t.qc"), source.as_bytes().to_vec());
    db.analyze_module(&ModuleInput {
        compiled: vec![FILE],
        command_line: CommandLine::new::<&str>(&[]),
        ..ModuleInput::default()
    })
    .diagnostics()
    .map(|d| {
        let before = source.get(..d.diagnostic.span.start).unwrap_or_default();
        let line = u32::try_from(before.matches('\n').count())
            .unwrap()
            .saturating_add(1);
        (line, d.diagnostic.message.clone())
    })
    .collect()
}
