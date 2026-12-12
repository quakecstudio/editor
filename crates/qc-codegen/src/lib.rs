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
mod dump;
mod embed;
pub mod ir;
mod lower;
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
use qc_lno::LnoFile;
use qc_preproc::{BuildFile, FileKind};
use qc_progs::{Format, ProgsFile, TableId, WriteError};
use qc_sema::lower::FileDecls;
use qc_sema::order::FileOrder;
use qc_sema::{
    Db, Dialect, FileBuild, FileDiagnostic, FileId, ModuleIndex, ModuleInput, ResolveOptions,
    resolve_module, resolve_module_at_targets,
};

use crate::compile::Compiler;
use crate::names::Names;

pub use asm::{AsmDefs, AsmError};
use dump::{ChainDef, MacroTableShape, Places};
pub use dump::{Dump, DumpFile};
pub use embed::{EmbedError, Embedded, Sources};
pub use lower::{Body, Code, Gap, LoweringReport, lowering_report};
pub use precache::Precache;
pub(crate) use precache::Precaches;
pub use report::after_writing;

/// One compiled file: the name its functions record (`s_file`, QC-25.4) and its declarations in
/// compilation order, as the semantic model reads the text the compiler reads after
/// preprocessing (QC-9.16).
struct Unit<'a> {
    /// The file's name as the progs records it.
    name: &'a str,
    /// Its declarations.
    order: FileOrder,
}

/// A compiled program.
#[derive(Clone, Debug, PartialEq)]
pub struct Compiled {
    /// The progs, in `qcc`'s layout (QC-25.1).
    pub progs: ProgsFile,
    /// The text of `progdefs.h` (QC-25.5).
    pub progdefs: String,
    /// The CRC of `progdefs.h` the progs header carries (QC-25.6).
    pub crc: u16,
    /// The precache lists (QC-26).
    pub precaches: Precaches,
    /// The line map written beside the progs (LNO-1): the source line of each statement, with
    /// the progs' counts it is checked against (LNO-4.1).
    pub lno: LnoFile,
    /// The warnings of the parser and the semantic model, which never change the progs
    /// (QCD-7).
    pub warnings: Vec<FileDiagnostic>,
    /// The definition at each global offset, which `-asm` names operands by (QC-25.8).
    pub asm_defs: AsmDefs,
    /// What follows the progs in the output file (FTEF-14.94).
    pub embedded: Embedded,
    /// The files the dump flags write beside the output (FTEF-21.41).
    pub dumps: Vec<Dump>,
    /// What `dumpfilenames` prints once the progs is written, `QCC_DumpFiles`'s file lists
    /// (FTEF-21.41); `None` when the flag is off.
    pub file_lists: Option<String>,
    /// What FTEQCC prints as it writes the program, before writing it (FTEF-21.46).
    pub printed: String,
    /// `verbose` once every file is read (FTEF-21.46), which says what is printed once the
    /// program is written ([`after_writing`]).
    pub verbosity: qc_preproc::Verbosity,
    /// The flags in force once every file is read, which say which dumps are written.
    pub(crate) end_flags: qc_preproc::CompilerFlags,
    /// `qcc_targetformat` once every file is read.
    pub(crate) end_target: qc_progs::TargetFormat,
    /// What `annotate` prints of each function as the program is written (FTEF-21.47).
    pub(crate) annotated: String,
    /// Where the locals were laid out, `None` under id's layout.
    pub(crate) laid_locals: Option<program::LaidLocals>,
    /// FTEQCC's chain of definitions, which the tags and localisation dumps read; empty when
    /// neither is written.
    pub(crate) chain: Vec<ChainDef>,
}

impl Compiled {
    /// FTEF-21.41: the dumps `WriteData` writes that read the source, each where `QCC_WriteData`
    /// writes it among those [`compile_lowered`] made: the file lists before every file, the
    /// autocvars, localisation and tags after the symbols.
    fn dump_from_source(&mut self, db: &Db, input: &ModuleInput, index: &ModuleIndex) {
        let flags = self.end_flags;
        let mut places = Places::new(db, input, index);
        if flags.has(qc_preproc::FteFlag::Dumpfilenames) {
            self.file_lists = Some(index.file_lists().printed());
        }
        let after = self
            .dumps
            .iter()
            .position(|dump| dump.file == DumpFile::Opcodes)
            .unwrap_or(self.dumps.len());
        let mut made = Vec::new();
        if DumpFile::AutoCvars.written(flags) {
            made.push(Dump::auto_cvars(&self.progs, &places));
        }
        if DumpFile::Localisation.written(flags) {
            made.push(Dump::localisation(&self.chain, &self.progs, &mut places));
        }
        if DumpFile::Tags.written(flags) {
            let command_line = input
                .command_line
                .flags(qc_preproc::FlagSettings::default());
            let table = MacroTableShape {
                buckets: input.command_line.max_macros(),
                any_case: command_line.is_on(qc_preproc::FteFlag::Caseinsensitive),
            };
            made.push(Dump::tags(
                &self.chain,
                db.module_macros(),
                table,
                &mut places,
            ));
        }
        self.dumps.splice(after..after, made);
    }

    /// FTEF-21.46: what FTEQCC prints as it writes the program, at the `verbose` the command
    /// line gives unless a pragma has set the flag since.
    fn report_writing(&mut self, input: &ModuleInput, index: &ModuleIndex) {
        let line = &input.command_line;
        let flagged = line
            .flags(qc_preproc::FlagSettings::default())
            .is_on(qc_preproc::FteFlag::Verbose);
        let at_end = self.end_flags.has(qc_preproc::FteFlag::Verbose);
        self.verbosity = match (at_end == flagged, at_end) {
            (true, _) => line.verbosity(),
            (false, true) => qc_preproc::Verbosity::STANDARD,
            (false, false) => qc_preproc::Verbosity::PROGRESS,
        };
        let system_crc = index
            .definitions()
            .any(|(_, def)| {
                def.owner.is_none() && def.member_of.is_none() && def.name == "end_sys_fields"
            })
            .then_some(self.crc);
        let lists = index.file_lists();
        // FTEF-21.47: `QCC_PR_FinaliseFunctions` annotates every function before
        // `QCC_UnmarshalLocals` prints their layout.
        self.printed = std::mem::take(&mut self.annotated);
        self.printed += &report::WriteReport {
            progs: &self.progs,
            target: self.end_target,
            verbosity: self.verbosity,
            limits: line.limits(),
            laid: self.laid_locals,
            system_crc,
            models: lists.models(),
            sounds: lists.sounds(),
        }
        .before_writing();
    }

    /// The name of the function holding `statement`, the last whose first statement is at or
    /// before it, and the source line the line map gives the statement (LNO-1).
    #[must_use]
    pub fn function_and_line(&self, statement: usize) -> (Option<String>, Option<i32>) {
        let progs = &self.progs;
        let function = i32::try_from(statement).ok().and_then(|at| {
            progs
                .functions
                .iter()
                .filter(|f| f.first_statement > 0 && f.first_statement <= at)
                .max_by_key(|f| f.first_statement)
        });
        let name = function
            .and_then(|f| usize::try_from(f.s_name).ok())
            .and_then(|at| progs.strings.get(at..))
            .and_then(|rest| rest.split(|&b| b == 0).next())
            .map(|name| String::from_utf8_lossy(name).into_owned());
        (name, self.lno.lines.get(statement).copied())
    }
}

/// `currentsourcefile`: the number of the source file being compiled, which `annotate` prints
/// unless it is 0 (FTEF-21.47).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SourceNumber(u32);

impl SourceNumber {
    /// No source file: `QCC_FindQCFiles`'s module under `-Facc`, and id's compiler's.
    const NONE: Self = Self(0);
    /// The first and only source file of a module.
    const FIRST: Self = Self(1);

    /// The number of a module compiled with `line`: none when `-Facc` has FTEQCC find the
    /// module's files itself, else the first.
    fn of(line: &qc_preproc::CommandLine) -> Self {
        if line
            .flags(qc_preproc::FlagSettings::default())
            .is_on(qc_preproc::FteFlag::Acc)
        {
            Self::NONE
        } else {
            Self::FIRST
        }
    }
}

/// Why a module was not compiled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompileError {
    /// The module has errors: the preprocessor's, the parser's, the semantic model's or the
    /// compiler's. Nothing is emitted (QC-24.5, QC-24.6).
    Diagnostics(Vec<FileDiagnostic>),
    /// A compiled file of the input that [`Db::analyze_module`] did not read.
    NotAnalysed(FileId),
    /// The progs does not fit the version 6 format: more globals, statements or strings than
    /// its integers hold (PROGS-22.4).
    Write(WriteError),
    /// The compiler met a construct the semantic model should have refused, or a table grew
    /// past what an offset can hold.
    Internal {
        /// The file it is in.
        file: FileId,
        /// Where.
        span: Span,
        /// What.
        internal: Internal,
    },
}

impl CompileError {
    /// `internal` in a pass over the whole module, which no source span locates: the layout
    /// of its blocks and temporaries, or its writing.
    const fn unlocated(internal: Internal) -> Self {
        Self::Internal {
            file: FileId::new(0),
            span: Span::new(0, 0),
            internal,
        }
    }
}

/// What the compiler could not lower, which no module the semantic model accepts under the
/// vanilla profile has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Internal {
    /// A name the semantic model resolved to no definition.
    Unresolved,
    /// A name used before the compiler made its definition.
    Unallocated,
    /// A definition id the semantic model does not have, or a vector component it did not make.
    NoDefinition,
    /// A construct of another dialect.
    Unsupported,
    /// A part of a construct the parser left out.
    Unlowered,
    /// A body no statements are written for: a function with no typed body, a construct `qcc`
    /// has no statements of, or statements that name a value none of them makes.
    Unwritable,
    /// A call that passes, or stops before, a parameter default this compiler keeps and the
    /// semantic model did not know of (FTE-18.7, FTE-18.8).
    DefaultUnknown,
    /// A table or offset past what the format's integers hold.
    TooLarge,
    /// A body with a construct the lowering of the typed tree does not cover yet (ADR-0032).
    Uncovered(Gap),
    /// A body whose typed tree the semantic model left a part of out, which it could not lay
    /// out (`qc_sema::TypedBody::omitted`).
    Incomplete(qc_sema::Omission),
}

impl Internal {
    /// For a part of the dialect the compiler does not compile yet, what it is: "not compiled
    /// yet: ..."; `None` for any other stop.
    #[must_use]
    pub fn uncompiled(self) -> Option<String> {
        let what = match self {
            Self::Uncovered(gap) => gap.to_string(),
            Self::Incomplete(omission) => omission.to_string(),
            _ => return None,
        };
        Some(format!("not compiled yet: {what}"))
    }
}

/// Compiles `units`, a module's files in compilation order (QC-23.3), whose declarations are
/// lowered already, `decls[i]` from `units[i]`, each read at the output targets and frame rates
/// `builds[i]` gives (FTEF-25, FTEF-14.88). The parser's errors and the module's stop here.
#[expect(
    clippy::too_many_lines,
    reason = "one pass from the lowered files to the written progs, in qcc's order"
)]
fn compile_lowered(
    units: &[Unit<'_>],
    decls: &[FileDecls],
    builds: &[FileBuild<'_>],
    resolve: ResolveOptions,
    source_number: SourceNumber,
    mut line_of: impl FnMut(FileId, usize) -> i32,
) -> Result<Compiled, CompileError> {
    let index = if builds.is_empty() {
        resolve_module(decls, resolve)
    } else {
        resolve_module_at_targets(decls, builds, resolve)
    };
    let mut errors: Vec<FileDiagnostic> = Vec::new();
    for (i, unit) in units.iter().enumerate() {
        errors.extend(unit.order.diagnostics.iter().map(|d| FileDiagnostic {
            file: FileId::new(i),
            diagnostic: d.clone(),
        }));
    }
    errors.extend(index.diagnostics().iter().cloned());
    let (errors, warnings): (Vec<_>, Vec<_>) = errors
        .into_iter()
        .partition(|d| d.diagnostic.code.severity() == Severity::Error);
    if !errors.is_empty() {
        return Err(CompileError::Diagnostics(errors));
    }
    let names = Names::new(&index);
    let mut compiler = Compiler::new(&index, &names);
    // FTEF-14.93: a `#merge` starts the program from its progs.
    if let Some(merged) = index.merged_rc() {
        compiler
            .program
            .merge(&merged)
            .map_err(CompileError::unlocated)?;
    }
    compiler.dialect = resolve.dialect;
    compiler.back_end = back_end::BackEnd::of(resolve.dialect);
    compiler.autoproto = resolve.autoproto;
    // FTEQCC writes the functions it makes itself after every file, at the target the last
    // one ends at.
    if builds
        .last()
        .and_then(|file| file.targets.last())
        .is_some_and(|(_, target)| target.valid(qc_progs::Op::Call1h))
    {
        compiler.calls = qc_progs::CallPassing::Operands;
    }
    if resolve.dialect.has_fteqcc_extensions() && resolve.autoproto {
        for (i, unit) in units.iter().enumerate() {
            compiler
                .prototype_file(FileId::new(i), &unit.order)
                .map_err(|(internal, file, span)| CompileError::Internal {
                    file,
                    span,
                    internal,
                })?;
        }
    }
    if resolve.dialect == Dialect::Fteqcc {
        compiler.program.literal_sharing = program::LiteralSharing::Constants;
    }
    for (i, unit) in units.iter().enumerate() {
        compiler
            .compile_file(FileId::new(i), unit.name, &unit.order)
            .map_err(|(internal, file, span)| CompileError::Internal {
                file,
                span,
                internal,
            })?;
    }
    // FTEF-15.5, GMQ-16.2: each function `accumulate` marks, its bodies one after another.
    compiler
        .accumulated_functions()
        .map_err(|(internal, file, span)| CompileError::Internal {
            file,
            span,
            internal,
        })?;
    // FTEF-32.23: every function has its number now.
    compiler
        .program
        .resolve_function_relocs()
        .map_err(CompileError::unlocated)?;
    // FTE-21.9: every function's block of private locals is laid out after the globals,
    // statics and immediates of the module, before the array functions' own; under id's layout
    // there is none.
    compiler
        .program
        .resolve_blocks()
        .map_err(CompileError::unlocated)?;
    // FTEF-21.36: every address a global holds, now that every definition has its offset.
    compiler
        .program
        .resolve_relocs()
        .map_err(CompileError::unlocated)?;
    // FTE-21.8: then the module's shared temporaries, as `QCC_FinaliseTemps` follows
    // `QCC_UnmarshalLocals`.
    compiler
        .program
        .resolve_shared_temps()
        .map_err(CompileError::unlocated)?;
    compiler
        .emit_array_functions()
        .map_err(|(internal, file, span)| CompileError::Internal {
            file,
            span,
            internal,
        })?;
    compiler
        .emit_class_functions()
        .map_err(|(internal, file, span)| CompileError::Internal {
            file,
            span,
            internal,
        })?;
    // FTEF-9.29: the pools' fields follow every other field.
    compiler
        .program
        .number_class_fields()
        .map_err(CompileError::unlocated)?;
    // FTE-21.8: the shared temporaries the spawn functions took, laid out after them.
    compiler
        .program
        .resolve_shared_temps()
        .map_err(CompileError::unlocated)?;
    if !compiler.errors.is_empty() {
        return Err(CompileError::Diagnostics(compiler.errors));
    }
    let (progdefs, crc) =
        write::progdefs(&compiler.program, write::ProgdefsAuthor::of(resolve.target));
    // FTEF-12.5, FTEF-35.3: `if (ForcedCRC) crc = ForcedCRC;`, after `progdefs.h` is written.
    let crc = index.forced_crc().crc().unwrap_or(crc);
    let reflection = if compiler.end_flags().has(qc_preproc::FteFlag::Noreflection) {
        write::Reflection::Omitted
    } else {
        write::Reflection::Kept
    };
    // FTEF-21.40: `sourceaswell |= flag_embedsrc;`, with `debugtarget` the `ftedebug` target's.
    let sources = if compiler.end_flags().has(qc_preproc::FteFlag::Embedsrc)
        || resolve
            .target
            .is_some_and(qc_progs::TargetFormat::embeds_sources)
    {
        Sources::Written
    } else {
        Sources::Omitted
    };
    let end_flags = compiler.end_flags();
    let precaches = compiler.precaches;
    let lines: Vec<i32> = compiler
        .program
        .origins
        .iter()
        .map(|origin| origin.map_or(0, |(file, at)| line_of(file, at)))
        .collect();
    let records = if compiler.dialect == Dialect::Fteqcc {
        write::Records::Fteqcc
    } else {
        write::Records::Qcc
    };
    // QCD-6.12: where each statement came from, to place one the format cannot hold.
    let origins = compiler.program.origins.clone();
    let asm_defs = AsmDefs::of(compiler.program.defs(), compiler.program.globals().len());
    let laid_locals = compiler.program.laid_locals;
    // FTEF-21.41: the dumps `WriteData` writes once the progs's tables are, at the flags and the
    // target the last file ends at.
    let mut dumps = Vec::new();
    if DumpFile::Symbols.written(end_flags) {
        dumps.push(Dump::symbols(compiler.program.defs(), &index));
    }
    let chain = if DumpFile::Tags.written(end_flags) || DumpFile::Localisation.written(end_flags) {
        ChainDef::of(&compiler.program)
    } else {
        Vec::new()
    };
    // FTEF-21.47: `annotate`, as the last file leaves it, needs the definitions the write
    // takes.
    let annotate_defs = end_flags
        .has(qc_preproc::FteFlag::Guiannotate)
        .then(|| compiler.program.defs().to_vec());
    let mut progs = write::progs(compiler.program, crc, &index, (records, reflection))
        .map_err(CompileError::unlocated)?;
    let annotated = annotate_defs.map_or_else(String::new, |defs| {
        annotate::Annotation {
            progs: &progs,
            statements: &progs.statements,
            defs: &defs,
            index: &index,
            lines: &lines,
            source_file: source_number.0,
        }
        .functions()
    });
    if compiler.dialect == Dialect::Fteqcc {
        // FTE-24.4: a Hexen II format's calls pass their first two arguments as operands by
        // the opcodes `OP_CALL1` to `OP_CALL8` themselves.
        if resolve
            .target
            .is_some_and(qc_progs::TargetFormat::targets_hexen2_engine)
        {
            write::hexen2_calls(&mut progs).map_err(CompileError::unlocated)?;
        }
        let reason = write::Fte32Reason::of(&progs);
        let uhexen2 = match resolve.target {
            Some(qc_progs::TargetFormat::Uhexen2) => true,
            Some(qc_progs::TargetFormat::Hexen2) => reason == Some(write::Fte32Reason::Globals),
            Some(
                qc_progs::TargetFormat::Standard
                | qc_progs::TargetFormat::Qss
                | qc_progs::TargetFormat::Kk7
                | qc_progs::TargetFormat::Fte
                | qc_progs::TargetFormat::Fteh2
                | qc_progs::TargetFormat::FteDebug
                | qc_progs::TargetFormat::Darkplaces
                | qc_progs::TargetFormat::Qtest,
            )
            | None => false,
        };
        if uhexen2 {
            // FTE-24.5: uHexen2's target always, and Hexen II's past 65530 globals, write
            // uHexen2's 32-bit layout.
            progs.format = Format::Uhexen2;
        } else if reason.is_some() {
            progs.format = Format::Fte32;
        } else if resolve
            .target
            .is_some_and(qc_progs::TargetFormat::writes_version_7)
        {
            // FTE-24.3: an FTE target's 16-bit layout is version 7, its operands unsigned.
            progs.format = Format::Fte16;
            write::wrap_unsigned_operands(&mut progs);
        } else {
            write::wrap_short_operands(&mut progs);
        }
    } else if compiler.dialect == Dialect::Gmqcc {
        // GMQ-27.1: GMQCC writes version 6, each operand as its low 16 bits.
        write::wrap_short_operands(&mut progs);
    }
    // PROGS-22.4: a table or operand past the version 6 format's integers is refused here,
    // not when the caller writes the file.
    if let Err(error) = qc_progs::write(&progs) {
        return Err(does_not_fit(&progs, &origins, &index, error));
    }
    if DumpFile::Fields.written(end_flags) {
        dumps.insert(0, Dump::fields(&progs));
    }
    let target = builds
        .last()
        .and_then(|file| file.targets.last())
        .map_or_else(Default::default, |(_, target)| *target);
    let end_target = target.format();
    if DumpFile::Opcodes.written(end_flags) {
        dumps.push(Dump::opcodes(&target));
    }
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let lno = LnoFile {
        numglobaldefs: count(progs.global_defs.len()),
        numglobals: count(progs.globals.len()),
        numfielddefs: count(progs.field_defs.len()),
        lines,
        columns: None,
        trailing: Vec::new(),
    };
    Ok(Compiled {
        progs,
        progdefs,
        crc,
        precaches,
        lno,
        warnings,
        asm_defs,
        // FTEF-14.94: FTEQCC's zip follows its progs, id's `qcc` writes none.
        embedded: if compiler.dialect == Dialect::Fteqcc {
            Embedded::Zip {
                files: Vec::new(),
                sources,
            }
        } else {
            Embedded::Nothing
        },
        dumps,
        file_lists: None,
        printed: String::new(),
        verbosity: qc_preproc::Verbosity::default(),
        annotated,
        end_flags,
        end_target,
        laid_locals,
        chain,
    })
}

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
    let source_number = SourceNumber::of(&input.command_line);
    let mut compiled = compile_lowered(
        &units,
        &decls,
        &builds,
        analysis.options,
        source_number,
        |file, at| {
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
        },
    )
    .map_err(|error| locate(db, input, error))?;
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

/// Why `progs` does not fit its format, `error` (PROGS-22.4), as the diagnostic QCD-6.12
/// gives: a definition at the declaration of its name, a statement at the source statement it
/// came from, by `origins`. An error of no table's limit stays the writer's.
fn does_not_fit(
    progs: &ProgsFile,
    origins: &[Option<(FileId, usize)>],
    index: &ModuleIndex,
    error: WriteError,
) -> CompileError {
    let diagnostic = |location: Option<(FileId, Span)>, message: String| {
        let (file, span) = location.unwrap_or((FileId::new(0), Span::new(0, 0)));
        CompileError::Diagnostics(vec![FileDiagnostic {
            file,
            diagnostic: qc_diag::Diagnostic {
                code: qc_diag::Code::E0512,
                message,
                span,
            },
        }])
    };
    match error {
        WriteError::DefOutOfRange { table, index: at } => {
            let (defs, kind) = match table {
                TableId::FieldDefs => (&progs.field_defs, "fields"),
                TableId::GlobalDefs
                | TableId::Statements
                | TableId::Functions
                | TableId::Strings
                | TableId::Globals
                | TableId::LineNumbers
                | TableId::BodylessFunctions => (&progs.global_defs, "globals"),
            };
            let Some(def) = defs.get(at) else {
                return CompileError::Write(error);
            };
            let name = usize::try_from(def.s_name)
                .ok()
                .and_then(|from| progs.strings.get(from..))
                .and_then(|rest| rest.split(|&b| b == 0).next())
                .map_or_default(|bytes| String::from_utf8_lossy(bytes).into_owned());
            // A global before a local of the same name, as the program's own scope reads it.
            let mut found = None;
            for (_, definition) in index.definitions() {
                if definition.name == name && (found.is_none() || definition.owner.is_none()) {
                    found = Some((definition.location.file, definition.location.span));
                    if definition.owner.is_none() {
                        break;
                    }
                }
            }
            diagnostic(
                found,
                format!(
                    "too many {kind} for progs.dat: {name} is at slot {}, which a \
                     definition's 16-bit offset cannot hold",
                    def.ofs
                ),
            )
        }
        WriteError::StatementOutOfRange { index: at } => {
            let operand = progs.statements.get(at).map_or(0, |statement| {
                let mut widest = statement.a;
                for operand in [statement.b, statement.c] {
                    if operand.unsigned_abs() > widest.unsigned_abs() {
                        widest = operand;
                    }
                }
                widest
            });
            let place = origins
                .get(at)
                .copied()
                .flatten()
                .map(|(file, start)| (file, Span::new(start, start)));
            diagnostic(
                place,
                format!(
                    "too many globals for progs.dat: this statement's operand {operand} does \
                     not fit its 16-bit operands (too many globals, or a jump over too many \
                     statements)"
                ),
            )
        }
        WriteError::TooLarge { table } => diagnostic(
            None,
            format!("the {table} table is too large for progs.dat"),
        ),
        WriteError::FtePartsInV6
        | WriteError::LineNumberCount { .. }
        | WriteError::NulInBodylessName { .. }
        | WriteError::OpaqueTableWithoutLayout => CompileError::Write(error),
    }
}

/// `error` with each file and span of a unit's text located in its source file (QC-9.7).
fn locate(db: &Db, input: &ModuleInput, error: CompileError) -> CompileError {
    let at = |file: FileId, span: Span| {
        let id = input.compiled.get(file.index()).copied().unwrap_or(file);
        db.expanded_origins(id)
            .and_then(|origins| origins.locate(span))
            .map_or((id, span), |location| (location.file, location.span))
    };
    match error {
        CompileError::Diagnostics(diagnostics) => CompileError::Diagnostics(
            diagnostics
                .into_iter()
                .map(|mut d| {
                    let (file, span) = at(d.file, d.diagnostic.span);
                    d.file = file;
                    d.diagnostic.span = span;
                    d
                })
                .collect(),
        ),
        CompileError::Internal {
            file,
            span,
            internal,
        } => {
            let (file, span) = at(file, span);
            CompileError::Internal {
                file,
                span,
                internal,
            }
        }
        CompileError::NotAnalysed(_) | CompileError::Write(_) => error,
    }
}

/// The line of byte `at` of the file `index` indexes, counted from 1 (LNO-3.1), as the .lno
/// holds it.
fn line_at(index: &LineIndex, at: usize) -> i32 {
    i32::try_from(index.line(at)).unwrap_or(i32::MAX)
}
