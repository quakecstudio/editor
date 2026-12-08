// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixtures the tests of several spec sections share.
//!
//! Adversarial tests from the P2-R3 readiness review (TEST-9), written by a reviewer who did
//! not write the semantic model.

use std::path::PathBuf;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::symbol::FileId;

/// The error codes of the FTEQCC module of `files`, read through the preprocessor in that
/// order (`Db::analyze_module`), each with the index of its file; with FTEQCC's
/// autoprototyping when `autoproto` is set.
pub(in crate::tests) fn fte_module_errors(
    files: &[&str],
    autoproto: bool,
) -> Vec<(usize, qc_diag::Code)> {
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    db.set_autoproto(autoproto);
    let mut input = ModuleInput::default();
    for (index, text) in files.iter().enumerate() {
        let id = FileId::new(index);
        db.set_file(
            id,
            PathBuf::from(format!("f{index}.qc")),
            text.as_bytes().to_vec(),
        );
        input.compiled.push(id);
    }
    db.analyze_module(&input)
        .diagnostics()
        .filter(|d| d.diagnostic.code.is_error())
        .map(|d| (d.file.index(), d.diagnostic.code))
        .collect()
}

/// The error codes of `defines` then `void() f = USE;` as one FTEQCC module, read through the
/// preprocessor (`Db::analyze_module`), and the builtin function `f`'s initialiser lowers to.
pub(in crate::tests) fn fte_binding(
    defines: &str,
    use_: &str,
) -> (Vec<qc_diag::Code>, Option<(i32, String)>) {
    let mut db = Db::new();
    db.set_dialect(qc_syntax::Dialect::Fteqcc);
    db.set_file(
        FileId::new(0),
        PathBuf::from("t.qc"),
        format!("{defines}\nvoid() f = {use_};\n").into_bytes(),
    );
    let errors = db
        .analyze_module(&ModuleInput {
            prelude: Vec::new(),
            compiled: vec![FileId::new(0)],
            ..ModuleInput::default()
        })
        .diagnostics()
        .filter(|d| d.diagnostic.code.is_error())
        .map(|d| d.diagnostic.code)
        .collect();
    let function = db
        .expanded_decls(FileId::new(0))
        .and_then(|decls| decls.decls.iter().find(|decl| decl.name == "f"))
        .and_then(|decl| decl.literal())
        .and_then(|literal| literal.builtin_function("f"))
        .map(|function| (function.number.get(), function.name));
    (errors, function)
}

pub(in crate::tests) fn bound(
    number: i32,
    name: &str,
) -> (Vec<qc_diag::Code>, Option<(i32, String)>) {
    (vec![], Some((number, name.to_owned())))
}
