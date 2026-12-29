// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake-Tools@c0d1b91c74eb654365ac7755bc837e497caaca73: qcc/pr_comp.c, PR_GetDef, PR_ParseDefs, PR_ParseImmediateStatements, PR_ParseState, PR_ParseValue
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_comp.c, QCC_PR_GetDef, QCC_PR_ParseDefs, QCC_PR_GenerateInitializerType, QCC_PR_ParseInitializerType_Internal, QCC_PR_ParseDefaultInitialiser, QCC_PR_ParseEnum, QCC_PR_ParseImmediateStatements, QCC_PR_ParseState, QCC_PR_ParseRefValue
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, typecmp, typecmp_lax, QCC_TypeForName
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_PR_FinishCompilation

//! Module resolution: one symbol table per module (QC-12).
//!
//! `qcc` compiles a module's files in the order of its `progs.src` as one program, each file
//! seeing every definition of the files before it (QC-23.3). This module joins the per-file
//! [`crate::lower::FileDecls`] in that order into one definition list (QC-12.2), resolves
//! every name use against it (QC-12.5), and records the diagnostics the semantic model owns.
//!
//! Implements QC-11 (declarations and redeclaration, the vector components of QC-11.7), QC-12
//! (scopes and lookup) and the state-header name rule of QC-13.6; reports QCD-3.5, QCD-3.6,
//! QCD-3.7, QCD-3.11, QCD-5.4 and QCD-7.3. Under an FTEQCC profile it follows FTE-22 instead
//! where FTEQCC differs: locals shadow globals (FTE-22.1), a constant may be initialised twice
//! with the same literal (FTE-22.6), and with autoprototyping every top-level name is visible
//! to every function body (FTE-22.3). The full dialect's classes resolve by FTEF-17: a class's
//! members are found through the class and its parents, inside a member function's body before
//! the globals, and after a `.` through the type of what the access is made on. FTEQCC's
//! definitions follow FTEF-19, ported from `QCC_PR_ParseDefs` and `QCC_PR_GetDef`: casts and
//! constness of initialisers, parameters, array sizes, typedefs, enum values and the
//! redeclaration rules.

mod aggregate;
mod body;
mod check_env;
mod crc;
mod generation;
mod global;
mod index;
mod init;
mod intrinsics;
mod merge;
mod profile;
mod report;
mod resolver;
mod scope;
mod shape;
mod sources;
mod types;

use qc_diag::{Code, Diagnostic};
use qc_progs::TargetFormat;
use qc_syntax::Dialect;

use crate::intrinsic::Intrinsics;
use crate::lower::FileDecls;
use crate::symbol::{FileId, Location};

pub use index::{AliasKind, AliasOf, InitialValue, ModuleIndex, SpawnFunction};
pub use merge::{MergedDef, MergedPart, MergedPlace, MergedProgs, MergedType};
pub use shape::{
    ExpandedField, FieldExpansion, MemberShape, RecordShape, Scalar, ShapeKind, StructShape,
};
pub use sources::FileBuild;
pub(crate) use sources::{FilePlace, FileSource, FirstPass, Pass, Sources};
pub(crate) use types::{AccessorFacts, Layout};

/// A diagnostic and the file it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileDiagnostic {
    /// The file the diagnostic's span is in.
    pub file: FileId,
    /// The diagnostic.
    pub diagnostic: Diagnostic,
}

impl FileDiagnostic {
    /// The diagnostic `code` with `message` at `location`.
    #[must_use]
    pub const fn new(code: Code, location: Location, message: String) -> Self {
        Self {
            file: location.file,
            diagnostic: Diagnostic {
                code,
                message,
                span: location.span,
            },
        }
    }
}

/// How a module is resolved: the dialect profile and FTEQCC's autoprototyping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ResolveOptions {
    /// The dialect profile (PRJ-2.17). An FTEQCC dialect resolves by FTE-22.
    pub dialect: Dialect,
    /// FTEQCC's `-Fautoproto` (FTE-22.3): every top-level declaration of the module is
    /// visible to every function body. Only meaningful with an FTEQCC dialect.
    pub autoproto: bool,
    /// FTEQCC's `-Fcaseinsens` (FTEF-19.33): a name no definition has is looked up again in
    /// any case. Only meaningful with an FTEQCC dialect.
    pub case_insensitive: bool,
    /// Whether `qcfuncs` was off when FTEQCC named its core types, by the command line's
    /// `-Fno-qcfuncs` (FTEF-19.28): then `string`, `vector` and `entity` are no type names.
    pub qcfuncs_off: bool,
    /// FTEQCC's output format once every file is read, which `QCC_PR_FinishCompilation` reads
    /// for `extern` functions (FTEF-22.5); `None` when the module was not preprocessed, which
    /// checks none.
    pub target: Option<TargetFormat>,
    /// Whether the module's first file declares the GMQCC intrinsics it names (GMQ-33.1),
    /// whose definitions are intrinsics, folded as GMQCC folds them.
    pub intrinsics: Intrinsics,
    /// Under GMQCC, what the command line sets for the checks its code generation makes
    /// (GMQ-34).
    pub gmqcc: qc_preproc::GmqccCodegen,
}

/// Resolves a module from its files' lowered declarations, in compilation order (QC-23.3).
///
/// `files` is the module's file graph order; each entry is that file's [`FileDecls`]. The
/// returned [`ModuleIndex`] holds the definition list, the resolved references and the
/// diagnostics.
#[must_use]
pub fn resolve_module(files: &[FileDecls], options: ResolveOptions) -> ModuleIndex {
    Sources::default().resolve_mapped(files, options)
}

/// [`resolve_module`] of files each read at the output targets and frame rates `builds` gives
/// it, by its place in `files`, and the offsets they hold from (FTEF-25, FTEF-14.88), as
/// [`crate::Db::expanded_targets`] and [`crate::Db::expanded_frame_rates`] give them: a build
/// checks each file at the target its analysis read it at.
#[must_use]
pub fn resolve_module_at_targets(
    files: &[FileDecls],
    builds: &[FileBuild<'_>],
    options: ResolveOptions,
) -> ModuleIndex {
    let sources: Vec<FileSource<'_>> = (0..files.len())
        .map(|index| {
            let build = builds.get(index).copied().unwrap_or_default();
            FileSource {
                targets: build.targets,
                frame_rates: build.frame_rates,
                merges: build.merges,
                forced_crcs: build.forced_crcs,
                ..FileSource::default()
            }
        })
        .collect();
    let sources = Sources {
        files: &sources,
        ..Sources::default()
    };
    sources.resolve_mapped(files, options)
}

/// The `_x`, `_y` and `_z` suffixes of a vector's component names (QC-11.7).
const COMPONENTS: [&str; 3] = ["_x", "_y", "_z"];

/// The deepest chain of parent classes followed; a deeper or circular one stops there.
pub(in crate::resolve) const MAX_CLASS_DEPTH: usize = 64;
