// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests for the semantic model.
//!
//! A module per spec section, under a directory per spec file (`dialect_fteqcc` holds the
//! tests of `docs/spec/dialect-fteqcc.md`, `dialect_fteqcc/references.rs` those of its section
//! FTEF-31), and each test cites the statement it pins (`// spec <ID>`). `incremental` tests
//! the database's queries, which no spec section covers.
//!
//! Fixtures come from two factories (CONV-11): [`resolve`] takes a [`ModuleSpec`] and gives a
//! module's index, with [`index_of`], [`fte_index_of`] and [`module_index_of`] its shorthands
//! for one vanilla file, one FTEQCC file and several vanilla files in compilation order;
//! [`analyze`] takes a [`ProgramSpec`] and gives a FTEQCC file's diagnostics, with [`diags`],
//! [`analysed`] and [`fteqcc_messages`] its shorthands. [`nth_offset`] finds a cursor position
//! by the n-th occurrence of a name, for the navigation tests. The fixtures the tests of
//! several sections share are in `fixtures`.
//!
//! Where a test expects FTEQCC's diagnostics, they are those the pinned FTEQCC
//! (fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e) printed for the program
//! (2026-10-27 and 2026-10-28), on the standard target unless the program sets another; a
//! warning its settings make an error is `E0125` (F313). The recorded cases are JSON-lines files
//! beside the module that reads them ([`recorded`]).

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap, expect, panic or index is a failed test"
)]

mod dialect_fteqcc;
mod dialect_fteqcc_rerelease;
mod dialect_gmqcc;
mod fixtures;
mod incremental;
mod language;
mod language_diagnostics;
mod order;
mod project_file;
mod recorded;

use std::path::PathBuf;

use qc_diag::Code;
use qc_preproc::CommandLine;
use qc_syntax::Dialect;

use crate::db::Db;
use crate::expand::ModuleInput;
use crate::resolve::ModuleIndex;
use crate::symbol::FileId;
use crate::ty::{SimpleType, Type};

/// A module for [`resolve`] to resolve: its files' text in compilation order (QC-23.3), the
/// dialect it is read in, and whether FTEQCC's autoprototyping pass runs
/// ([`Db::set_autoproto`]). The default is the ordinary case, one empty file in the vanilla
/// dialect with no autoprototyping, so a test spells out only the axis it is about.
#[derive(Clone, Copy, Debug)]
struct ModuleSpec<'a> {
    files: &'a [&'a str],
    dialect: qc_syntax::Dialect,
    autoproto: bool,
}

impl Default for ModuleSpec<'_> {
    fn default() -> Self {
        Self {
            files: &[""],
            dialect: qc_syntax::Dialect::default(),
            autoproto: false,
        }
    }
}

/// The factory every resolution fixture comes from: a fresh database holding `spec`'s files,
/// resolved as one module.
fn resolve(spec: &ModuleSpec<'_>) -> ModuleIndex {
    let mut db = Db::new();
    db.set_dialect(spec.dialect);
    db.set_autoproto(spec.autoproto);
    let ids: Vec<FileId> = spec
        .files
        .iter()
        .enumerate()
        .map(|(index, text)| {
            let id = FileId::new(index);
            db.set_file_text(id, text.as_bytes().to_vec());
            id
        })
        .collect();
    ModuleIndex::clone(&db.module_index(&ids))
}

/// Resolves a single-file module from `source` and returns its index.
fn index_of(source: &str) -> ModuleIndex {
    resolve(&ModuleSpec {
        files: &[source],
        ..ModuleSpec::default()
    })
}

/// Resolves a single-file module from `source` under the FTEQCC dialect.
fn fte_index_of(source: &str) -> ModuleIndex {
    resolve(&ModuleSpec {
        files: &[source],
        dialect: qc_syntax::Dialect::Fteqcc,
        ..ModuleSpec::default()
    })
}

/// Resolves a module of several files, in the order given (compilation order, QC-23.3).
fn module_index_of(files: &[&str]) -> ModuleIndex {
    resolve(&ModuleSpec {
        files,
        ..ModuleSpec::default()
    })
}

/// The byte offset of the `n`-th occurrence (0-based) of `needle` in `source`.
fn nth_offset(source: &str, needle: &str, n: usize) -> usize {
    source
        .match_indices(needle)
        .nth(n)
        .map(|(index, _)| index)
        .expect("needle occurs enough times")
}

/// The file every one-file fixture is compiled as.
const FILE: FileId = FileId::new(0);

/// A program for [`analyze`]: one file, `t.qc`, read in the FTEQCC dialect with the command
/// line `args`, and `autoproto` what a list-form `progs.src`'s `#pragma autoproto` asks for
/// ([`ModuleInput::autoproto`]). The default is the ordinary case, no option and no such
/// pragma, so a test spells out only the source.
#[derive(Clone, Copy, Debug, Default)]
struct ProgramSpec<'a> {
    source: &'a str,
    args: &'a [&'a str],
    autoproto: Option<bool>,
}

/// The factory every diagnostics fixture comes from: each diagnostic of `spec`'s file analysed
/// alone as one module, its code and message, in order.
fn analyze(spec: &ProgramSpec<'_>) -> Vec<(Code, String)> {
    let mut db = Db::new();
    db.set_dialect(Dialect::Fteqcc);
    db.set_file(FILE, PathBuf::from("t.qc"), spec.source.as_bytes().to_vec());
    let analysis = db.analyze_module(&ModuleInput {
        compiled: vec![FILE],
        command_line: CommandLine::new(spec.args),
        autoproto: spec.autoproto,
        ..ModuleInput::default()
    });
    analysis
        .diagnostics()
        .map(|d| (d.diagnostic.code, d.diagnostic.message.clone()))
        .collect()
}

/// The diagnostics of the FTEQCC file `source` with no option.
fn diags(source: &str) -> Vec<(Code, String)> {
    analyze(&ProgramSpec {
        source,
        ..ProgramSpec::default()
    })
}

/// The diagnostics of the FTEQCC file `source` with the command line `args`.
fn analysed(source: &str, args: &[&str]) -> Vec<(Code, String)> {
    analyze(&ProgramSpec {
        source,
        args,
        ..ProgramSpec::default()
    })
}

/// The messages of [`diags`]: what FTEQCC prints for the file `source`.
fn fteqcc_messages(source: &str) -> Vec<String> {
    diags(source)
        .into_iter()
        .map(|(_, message)| message)
        .collect()
}

/// A diagnostic, its code and message.
fn d(code: Code, message: &str) -> (Code, String) {
    (code, message.to_owned())
}

/// The codes of [`analysed`] with the options `args`.
fn codes_with(source: &str, args: &[&str]) -> Vec<Code> {
    analysed(source, args).into_iter().map(|(c, _)| c).collect()
}

/// The one diagnostic `code` with `message`.
fn one(code: Code, message: &str) -> Vec<(Code, String)> {
    vec![(code, message.to_owned())]
}

/// The error codes of an index.
fn errors(index: &ModuleIndex) -> Vec<Code> {
    index
        .diagnostics
        .iter()
        .filter(|d| d.diagnostic.code.is_error())
        .map(|d| d.diagnostic.code)
        .collect()
}

/// The messages of an index's errors.
fn messages(index: &ModuleIndex) -> Vec<String> {
    index
        .diagnostics
        .iter()
        .filter(|d| d.diagnostic.code.is_error())
        .map(|d| d.diagnostic.message.clone())
        .collect()
}

/// FTEQCC's error for the opcode `op`, which the target does not have (E0320).
fn not_valid(op: &str) -> (Code, String) {
    d(
        Code::E0320,
        &format!("Opcode \"{op}\" not valid for target. Consider the use of: #pragma target fte"),
    )
}

/// FTEQCC's warning that the helper `name` an emulation of `what` calls is not defined (W0235).
fn helper(name: &str, what: &str) -> (Code, String) {
    d(
        Code::W0235,
        &format!("{name} function not defined: cannot emulate {what}"),
    )
}

/// The type `float`.
const FLOAT: Type = Type::Simple(SimpleType::Float);
