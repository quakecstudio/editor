// SPDX-License-Identifier: GPL-3.0-or-later

//! One module's way from its declarations to its progs, in the order `qcc` and FTEQCC work.
//!
//! [`Module::compile`] is the whole of it: resolve the names, compile each file, write the
//! functions the compiler makes itself and lay the program out, then write the tables.

use qc_diag::Severity;
use qc_lno::LnoFile;
use qc_preproc::FteFlag;
use qc_progs::{CallPassing, Format, Op, OpcodeTarget, ProgsFile, TargetFormat};
use qc_sema::lower::FileDecls;
use qc_sema::order::FileOrder;
use qc_sema::{
    Dialect, FileBuild, FileDiagnostic, FileId, ModuleIndex, ResolveOptions, resolve_module,
    resolve_module_at_targets,
};

use crate::back_end::BackEnd;
use crate::compile::{CompileOptions, Compiler};
use crate::dump::ChainDef;
use crate::embed::Sources;
use crate::names::Names;
use crate::program::{LiteralSharing, Program};
use crate::{AsmDefs, CompileError, Compiled, Dump, DumpFile, Embedded, annotate, write};

/// One compiled file: the name its functions record (`s_file`, QC-25.4) and its declarations in
/// compilation order, as the semantic model reads the text the compiler reads after
/// preprocessing (QC-9.16).
pub(crate) struct Unit<'a> {
    /// The file's name as the progs records it.
    pub(crate) name: &'a str,
    /// Its declarations.
    pub(crate) order: FileOrder,
}

/// A module to compile, whose files' declarations are read already.
pub(crate) struct Module<'a> {
    /// Its files, in compilation order (QC-23.3).
    pub(crate) units: &'a [Unit<'a>],
    /// The declarations the semantic model resolves, those of each unit.
    pub(crate) decls: &'a [FileDecls],
    /// The output targets and frame rates each unit is read at (FTEF-25, FTEF-14.88).
    pub(crate) builds: &'a [FileBuild<'a>],
    /// How its names are resolved.
    pub(crate) resolve: ResolveOptions,
    /// Its number among the source files, which `annotate` prints.
    pub(crate) source_number: SourceNumber,
}

impl Module<'_> {
    /// Compiles the module. `line_of` is the source line of a place in a unit's text.
    ///
    /// The parser's errors and the module's stop here.
    pub(crate) fn compile(
        &self,
        line_of: impl FnMut(FileId, usize) -> i32,
    ) -> Result<Compiled, CompileError> {
        let index = if self.builds.is_empty() {
            resolve_module(self.decls, self.resolve)
        } else {
            resolve_module_at_targets(self.decls, self.builds, self.resolve)
        };
        let warnings = self.checked(&index)?;
        let names = Names::new(&index);
        let mut program = Program::new();
        // FTEF-14.93: a `#merge` starts the program from its progs.
        if let Some(merged) = index.merged_rc() {
            program.merge(&merged).map_err(CompileError::unlocated)?;
        }
        let mut compiler = Compiler::new(&index, &names, self.compile_options(), program);
        self.compile_files(&mut compiler)?;
        finish(&mut compiler)?;
        self.write(compiler, &index, warnings, line_of)
    }

    /// The warnings of the parser and the semantic model, or their errors.
    fn checked(&self, index: &ModuleIndex) -> Result<Vec<FileDiagnostic>, CompileError> {
        let mut diagnostics: Vec<FileDiagnostic> = Vec::new();
        for (i, unit) in self.units.iter().enumerate() {
            diagnostics.extend(unit.order.diagnostics.iter().map(|d| FileDiagnostic {
                file: FileId::new(i),
                diagnostic: d.clone(),
            }));
        }
        diagnostics.extend(index.diagnostics().iter().cloned());
        let (errors, warnings): (Vec<_>, Vec<_>) = diagnostics
            .into_iter()
            .partition(|d| d.diagnostic.code.severity() == Severity::Error);
        if errors.is_empty() {
            Ok(warnings)
        } else {
            Err(CompileError::Diagnostics(errors))
        }
    }

    /// The target the last file ends at.
    fn end_target(&self) -> Option<OpcodeTarget> {
        let (_, target) = self.builds.last()?.targets.last()?;
        Some(*target)
    }

    fn compile_options(&self) -> CompileOptions {
        // FTEQCC writes the functions it makes itself after every file, at the target the last
        // one ends at.
        let calls = if self
            .end_target()
            .is_some_and(|target| target.valid(Op::Call1h))
        {
            CallPassing::Operands
        } else {
            CallPassing::Slots
        };
        CompileOptions {
            dialect: self.resolve.dialect,
            back_end: BackEnd::of(self.resolve.dialect),
            autoproto: self.resolve.autoproto,
            calls,
        }
    }

    /// Compiles every file, after a pass that only makes the definitions with `-Fautoproto`.
    fn compile_files<'a>(&'a self, compiler: &mut Compiler<'a>) -> Result<(), CompileError> {
        let dialect = self.resolve.dialect;
        if dialect.has_fteqcc_extensions() && self.resolve.autoproto {
            for (i, unit) in self.units.iter().enumerate() {
                compiler.prototype_file(FileId::new(i), &unit.order)?;
            }
        }
        if dialect == Dialect::Fteqcc {
            compiler.program.literal_sharing = LiteralSharing::Constants;
        }
        for (i, unit) in self.units.iter().enumerate() {
            compiler.compile_file(FileId::new(i), unit.name, &unit.order)?;
        }
        Ok(())
    }

    /// Writes the tables of the program `compiler` holds, and what goes beside the progs.
    fn write(
        &self,
        compiler: Compiler<'_>,
        index: &ModuleIndex,
        warnings: Vec<FileDiagnostic>,
        mut line_of: impl FnMut(FileId, usize) -> i32,
    ) -> Result<Compiled, CompileError> {
        let dialect = self.resolve.dialect;
        let end_flags = compiler.end_flags();
        let Compiler {
            program, precaches, ..
        } = compiler;
        let (progdefs, crc) =
            write::progdefs(&program, write::ProgdefsAuthor::of(self.resolve.target));
        // FTEF-12.5, FTEF-35.3: `if (ForcedCRC) crc = ForcedCRC;`, after `progdefs.h` is written.
        let crc = index.forced_crc().crc().unwrap_or(crc);
        // What is read of the program before the write takes its tables.
        let lines: Vec<i32> = program
            .origins
            .iter()
            .map(|origin| origin.map_or(0, |(file, at)| line_of(file, at)))
            .collect();
        // QCD-6.12: where each statement came from, to place one the format cannot hold.
        let origins = program.origins.clone();
        let asm_defs = AsmDefs::of(program.defs(), program.globals().len());
        let laid_locals = program.locals.laid;
        // FTEF-21.41: the dumps `WriteData` writes once the progs's tables are, at the flags and
        // the target the last file ends at.
        let mut dumps = Vec::new();
        if DumpFile::Symbols.written(end_flags) {
            dumps.push(Dump::symbols(program.defs(), index));
        }
        let chain =
            if DumpFile::Tags.written(end_flags) || DumpFile::Localisation.written(end_flags) {
                ChainDef::of(&program)
            } else {
                Vec::new()
            };
        // FTEF-21.47: `annotate`, as the last file leaves it, needs the definitions the write
        // takes.
        let annotate_defs = end_flags
            .has(FteFlag::Guiannotate)
            .then(|| program.defs().to_vec());
        let records = if dialect == Dialect::Fteqcc {
            write::Records::Fteqcc
        } else {
            write::Records::Qcc
        };
        let reflection = if end_flags.has(FteFlag::Noreflection) {
            write::Reflection::Omitted
        } else {
            write::Reflection::Kept
        };
        let mut progs = write::progs(program, crc, index, (records, reflection))
            .map_err(CompileError::unlocated)?;
        let annotated = annotate_defs.map_or_else(String::new, |defs| {
            annotate::Annotation {
                progs: &progs,
                statements: &progs.statements,
                defs: &defs,
                index,
                lines: &lines,
                source_file: self.source_number.0,
            }
            .functions()
        });
        self.fit_to_format(&mut progs)?;
        // PROGS-22.4: a table or operand past the version 6 format's integers is refused here,
        // not when the caller writes the file.
        if let Err(error) = qc_progs::write(&progs) {
            return Err(CompileError::does_not_fit(&progs, &origins, index, error));
        }
        if DumpFile::Fields.written(end_flags) {
            dumps.insert(0, Dump::fields(&progs));
        }
        let target = self.end_target().unwrap_or_default();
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
            embedded: self.embedded(end_flags),
            dumps,
            file_lists: None,
            printed: String::new(),
            verbosity: qc_preproc::Verbosity::default(),
            annotated,
            end_flags,
            end_target: target.format(),
            laid_locals,
            chain,
        })
    }

    /// FTEF-14.94: FTEQCC's zip follows its progs, its files still to be added; id's `qcc`
    /// writes none.
    fn embedded(&self, end_flags: qc_preproc::CompilerFlags) -> Embedded {
        if self.resolve.dialect != Dialect::Fteqcc {
            return Embedded::Nothing;
        }
        // FTEF-21.40: `sourceaswell |= flag_embedsrc;`, with `debugtarget` the `ftedebug`
        // target's.
        let sources = if end_flags.has(FteFlag::Embedsrc)
            || self
                .resolve
                .target
                .is_some_and(TargetFormat::embeds_sources)
        {
            Sources::Written
        } else {
            Sources::Omitted
        };
        Embedded::Zip {
            files: Vec::new(),
            sources,
        }
    }

    /// Gives `progs` the layout its dialect and target write, its operands and calls as that
    /// layout holds them.
    fn fit_to_format(&self, progs: &mut ProgsFile) -> Result<(), CompileError> {
        let target = self.resolve.target;
        match self.resolve.dialect {
            Dialect::Fteqcc => {}
            // GMQ-27.1: GMQCC writes version 6, each operand as its low 16 bits.
            Dialect::Gmqcc => {
                write::wrap_short_operands(progs);
                return Ok(());
            }
            Dialect::Vanilla => return Ok(()),
        }
        // FTE-24.4: a Hexen II format's calls pass their first two arguments as operands by
        // the opcodes `OP_CALL1` to `OP_CALL8` themselves.
        if target.is_some_and(TargetFormat::targets_hexen2_engine) {
            write::hexen2_calls(progs).map_err(CompileError::unlocated)?;
        }
        let reason = write::Fte32Reason::of(progs);
        let uhexen2 = match target {
            Some(TargetFormat::Uhexen2) => true,
            Some(TargetFormat::Hexen2) => reason == Some(write::Fte32Reason::Globals),
            Some(
                TargetFormat::Standard
                | TargetFormat::Qss
                | TargetFormat::Kk7
                | TargetFormat::Fte
                | TargetFormat::Fteh2
                | TargetFormat::FteDebug
                | TargetFormat::Darkplaces
                | TargetFormat::Qtest,
            )
            | None => false,
        };
        if uhexen2 {
            // FTE-24.5: uHexen2's target always, and Hexen II's past 65530 globals, write
            // uHexen2's 32-bit layout.
            progs.format = Format::Uhexen2;
        } else if reason.is_some() {
            progs.format = Format::Fte32;
        } else if target.is_some_and(TargetFormat::writes_version_7) {
            // FTE-24.3: an FTE target's 16-bit layout is version 7, its operands unsigned.
            progs.format = Format::Fte16;
            write::wrap_unsigned_operands(progs);
        } else {
            write::wrap_short_operands(progs);
        }
        Ok(())
    }
}

/// What follows the last file, in order: the functions kept until now and those the compiler
/// writes itself, and each offset and number that was not known before.
fn finish(compiler: &mut Compiler<'_>) -> Result<(), CompileError> {
    // FTEF-15.5, GMQ-16.2: each function `accumulate` marks, its bodies one after another.
    compiler.accumulated_functions()?;
    let program = &mut compiler.program;
    // FTEF-32.23: every function has its number now.
    program
        .resolve_function_relocs()
        .map_err(CompileError::unlocated)?;
    // FTE-21.9: every function's block of private locals is laid out after the globals,
    // statics and immediates of the module, before the array functions' own; under id's layout
    // there is none.
    program.resolve_blocks().map_err(CompileError::unlocated)?;
    // FTEF-21.36: every address a global holds, now that every definition has its offset.
    program.resolve_relocs().map_err(CompileError::unlocated)?;
    // FTE-21.8: then the module's shared temporaries, as `QCC_FinaliseTemps` follows
    // `QCC_UnmarshalLocals`.
    program
        .resolve_shared_temps()
        .map_err(CompileError::unlocated)?;
    compiler.emit_array_functions()?;
    compiler.emit_class_functions()?;
    // FTEF-9.29: the pools' fields follow every other field.
    compiler
        .program
        .number_class_fields()
        .map_err(CompileError::unlocated)?;
    // FTE-21.8: the shared temporaries the spawn functions took, laid out after them.
    compiler
        .program
        .resolve_shared_temps()
        .map_err(CompileError::unlocated)
}

/// `currentsourcefile`: the number of the source file being compiled, which `annotate` prints
/// unless it is 0 (FTEF-21.47).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SourceNumber(u32);

impl SourceNumber {
    /// No source file: `QCC_FindQCFiles`'s module under `-Facc`, and id's compiler's.
    const NONE: Self = Self(0);
    /// The first and only source file of a module.
    const FIRST: Self = Self(1);

    /// The number of a module compiled with `line`: none when `-Facc` has FTEQCC find the
    /// module's files itself, else the first.
    pub(crate) fn of(line: &qc_preproc::CommandLine) -> Self {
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
