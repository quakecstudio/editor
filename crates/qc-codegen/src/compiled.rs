// SPDX-License-Identifier: GPL-3.0-or-later

//! What compiling a module gives: the progs, the files written beside it, and what the compiler
//! prints.

use qc_lno::LnoFile;
use qc_progs::ProgsFile;
use qc_sema::{Db, FileDiagnostic, ModuleIndex, ModuleInput};

use crate::dump::{ChainDef, MacroTableShape, Places};
use crate::program::LaidLocals;
use crate::{AsmDefs, Dump, DumpFile, Embedded, Precaches, report};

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
    /// program is written ([`after_writing`](crate::after_writing)).
    pub verbosity: qc_preproc::Verbosity,
    /// The flags in force once every file is read, which say which dumps are written.
    pub(crate) end_flags: qc_preproc::CompilerFlags,
    /// `qcc_targetformat` once every file is read.
    pub(crate) end_target: qc_progs::TargetFormat,
    /// What `annotate` prints of each function as the program is written (FTEF-21.47).
    pub(crate) annotated: String,
    /// Where the locals were laid out, `None` under id's layout.
    pub(crate) laid_locals: Option<LaidLocals>,
    /// FTEQCC's chain of definitions, which the tags and localisation dumps read; empty when
    /// neither is written.
    pub(crate) chain: Vec<ChainDef>,
}

impl Compiled {
    /// FTEF-21.41: the dumps `WriteData` writes that read the source, each where `QCC_WriteData`
    /// writes it among those [`crate::module::Module::compile`] made: the file lists before every file, the
    /// autocvars, localisation and tags after the symbols.
    pub(crate) fn dump_from_source(&mut self, db: &Db, input: &ModuleInput, index: &ModuleIndex) {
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
    pub(crate) fn report_writing(&mut self, input: &ModuleInput, index: &ModuleIndex) {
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
