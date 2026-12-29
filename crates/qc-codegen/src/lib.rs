// SPDX-License-Identifier: GPL-3.0-or-later

//! The QuakeC compiler's code generator: a module the semantic model resolved, lowered to a
//! version 6 `progs.dat` as id's `qcc` writes it.
//!
//! Each function body's typed tree, which the semantic model records as it checks it
//! (`qc_sema::TypedBody`), is lowered here into the intermediate layer ([`ir`], `lower/`): the
//! statements `qcc` or FTEQCC emits for it, in order, emulations included, with operands that
//! name values. This crate reads each compiled file's declarations, the expansion the semantic
//! model read (QC-9.16), in the order `qcc`'s parser meets them, as the semantic model gives
//! them (`qc_sema::order`), and takes the definition each name is from the model (QC-12); it
//! reads no syntax (ADR-0032). It
//! builds what `qcc` builds, in the same order: the definition list and the global area, where
//! each definition is placed when first met (QC-21), literals shared by value (QC-20), each
//! body written from the layer by the passes its dialect's profile chooses (`back_end.rs`:
//! allocation, QC-21.5, and layout, QC-21.4 and FTE-21.9), the functions in the order their
//! definitions end (QC-25.2) and the string table (QC-25.4); then `progdefs.h`, whose CRC the
//! header carries, and the tables of the progs (QC-25). The behaviour is ported from
//! `qcc/pr_comp.c` and `qcc/qcc.c` at
//! id-Software/Quake-Tools@`c0d1b91c74eb654365ac7755bc837e497caaca73`, function by function as
//! `docs/spec/inventory-l4.md` lists. For every program id's `qcc` compiles, the progs is the
//! one `qcc` writes, byte for byte, but where QC-27 says otherwise.
//!
//! The type rules of expressions, and the errors they give, are the semantic model's (QC-16 to
//! QC-19, QCD-4).
//!
//! # Layer
//!
//! L4 bridges. It depends on `qc-sema` (L3), `qc-preproc` (L2), and `qc-progs`, `qc-lno`,
//! `qc-types`, `qc-diag`, `qs-bytes` and `qs-vfs` (L0).
//!
//! # Spec sections
//!
//! Implements QC-13 (function definitions) to QC-22 (the construct to statement mapping),
//! QC-25 (program output), QC-26 (precache lists) and the code-generation divergences of
//! QC-27 of `docs/spec/language.md`, and the expression errors QCD-4.2 to QCD-4.7 of
//! `docs/spec/language-diagnostics.md`.

mod annotate;
mod asm;
mod back_end;
mod compile;
mod compiled;
mod dump;
mod embed;
mod error;
pub mod ir;
mod lower;
mod module;
mod names;
mod ops;
mod pools;
mod precache;
mod program;
mod report;
mod write;

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use qc_diag::{LineIndex, Severity, Span};
use qc_preproc::{BuildFile, FileKind};
use qc_sema::{Db, Dialect, FileBuild, FileDiagnostic, FileId, ModuleInput};

pub use asm::{AsmDefs, AsmError};
pub use compiled::Compiled;
pub use dump::{Dump, DumpFile};
pub use embed::{EmbedError, Embedded, Sources};
pub use error::{CompileError, Internal};
pub use lower::{Body, Code, Gap, LoweringReport, lowering_report};
use module::{Module, SourceNumber, Unit};
pub use precache::Precache;
pub(crate) use precache::Precaches;
pub use report::after_writing;

/// Compiles the module `input` of `db`, as the editor and the command line build it.
///
/// The module is read through [`Db::analyze_module`] (QC-9, QC-12); any error there stops the
/// build. Each compiled file is then lowered from the expansion the analysis read, named by
/// `name_of` in the progs (`s_file`: the name `progs.src` lists it by, as `qcc` records it run in
/// the source directory, QC-25.4). The compiler's own diagnostics are located in the source
/// files, as the analysis's are (QC-9.7).
///
/// # Errors
///
/// - [`CompileError::Diagnostics`] when the module has errors, the analysis's or the
///   compiler's.
/// - [`CompileError::NotAnalysed`] when a compiled file of `input` was not analysed.
/// - [`CompileError::Write`] when the progs does not fit the version 6 format.
/// - [`CompileError::Internal`] when the compiler meets a construct the semantic model should
///   have refused, or a table grows past what an offset can hold.
pub fn compile_module(
    db: &mut Db,
    input: &ModuleInput,
    name_of: impl Fn(FileId) -> String,
) -> Result<Compiled, CompileError> {
    let analysis = db.analyze_module(input);
    // GMQ-33.1: the files the analysis compiled, the intrinsics' among them, which are named by
    // their paths.
    let given = &input.compiled;
    let name_of = |id: FileId| match db.file_path(id) {
        Some(path) if !given.contains(&id) => path.to_string_lossy().into_owned(),
        Some(_) | None => name_of(id),
    };
    let input = &ModuleInput {
        compiled: analysis.compiled.clone(),
        ..input.clone()
    };
    let (errors, warnings): (Vec<FileDiagnostic>, Vec<FileDiagnostic>) = analysis
        .diagnostics()
        .cloned()
        .partition(|d| d.diagnostic.code.severity() == Severity::Error);
    if !errors.is_empty() {
        return Err(CompileError::Diagnostics(errors));
    }
    let names: Vec<String> = input.compiled.iter().map(|&id| name_of(id)).collect();
    let mut units = Vec::with_capacity(input.compiled.len());
    let mut decls = Vec::with_capacity(input.compiled.len());
    for (&id, name) in input.compiled.iter().zip(&names) {
        let order = db.declarations(id).ok_or(CompileError::NotAnalysed(id))?;
        let lowered = db.expanded_decls(id).ok_or(CompileError::NotAnalysed(id))?;
        units.push(Unit { name, order });
        decls.push(lowered.clone());
    }
    // L-25, COMP-2: each file is built at the targets its analysis read it at, its
    // `#pragma target`s included, so the build refuses no opcode the check allows; and at its
    // frame rates (FTEF-14.88).
    let builds: Vec<FileBuild<'_>> = input
        .compiled
        .iter()
        .map(|&id| FileBuild {
            targets: db.expanded_targets(id),
            frame_rates: db.expanded_frame_rates(id),
            merges: db.expanded_merges(id),
            forced_crcs: db.expanded_forced_crcs(id),
        })
        .collect();
    // Each source file is indexed by line once, the first time a statement comes from it.
    let mut lines: HashMap<FileId, LineIndex> = HashMap::new();
    let module = Module {
        units: &units,
        decls: &decls,
        builds: &builds,
        resolve: analysis.options,
        source_number: SourceNumber::of(&input.command_line),
    };
    let mut compiled = module
        .compile(|file, at| {
            // QC-27.19: the line in the source file the expansion's text came from (QC-9.7).
            let id = input.compiled.get(file.index()).copied().unwrap_or(file);
            let (source, at) = db
                .expanded_origins(id)
                .and_then(|origins| origins.locate(Span::new(at, at)))
                .map_or((id, at), |location| (location.file, location.span.start));
            let index = lines
                .entry(source)
                .or_insert_with(|| LineIndex::new(db.file_text(source)));
            line_at(index, at)
        })
        .map_err(|error| error.located(db, input))?;
    // The analysis's warnings are at their source spans.
    compiled.warnings = warnings;
    compiled.dump_from_source(db, input, &analysis.index);
    if analysis.options.dialect != Dialect::Vanilla {
        compiled.report_writing(input, &analysis.index);
    }
    // FTEF-14.94, FTEF-21.40: `qcc_sourcefile` holds the last file added first: the module's
    // source, then each compiled file, each followed by the files it includes and adds.
    if let Embedded::Zip { files, .. } = &mut compiled.embedded {
        files.extend(
            input
                .source
                .iter()
                .map(|source| (FileKind::Code, source.clone())),
        );
        for (&id, name) in input.compiled.iter().zip(&names) {
            let name = input.names.get(&id).unwrap_or(name);
            let code = BuildFile {
                name: name.clone().into_bytes(),
                bytes: qc_preproc::qcc_cached_text(db.file_text(id).to_vec()),
            };
            files.push((FileKind::Code, code));
            files.extend(db.expanded_embedded(id).iter().cloned());
        }
        files.reverse();
    }
    Ok(compiled)
}

/// The line of byte `at` of the file `index` indexes, counted from 1 (LNO-3.1), as the .lno
/// holds it.
fn line_at(index: &LineIndex, at: usize) -> i32 {
    i32::try_from(index.line(at)).unwrap_or(i32::MAX)
}
