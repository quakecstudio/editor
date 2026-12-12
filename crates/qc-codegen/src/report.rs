// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_WriteData, QCC_PR_CRCMessages, QCC_UnmarshalLocals, QCC_main

//! What FTEQCC prints as it writes a program (FTEF-21.46): the target it needs, the system
//! definitions its CRC is recognised as, and under `verbose` the layout of the locals and the
//! sizes of its tables; then, once written, its size and the line map's name.

use std::fmt::Write as _;
use std::path::Path;

use qc_preproc::{Limits, Verbosity};
use qc_progs::{ProgsFile, TargetFormat};

use crate::program::LaidLocals;
use crate::write::Fte32Reason;

/// `strofs = (strofs+3)&~3;`: the string table's size is counted to a multiple of 4.
const STRING_ALIGN: usize = 4;

/// `numpr_globals >= 32768`: past what id's 16-bit operands reach, "Globals exceeds 32k".
const SIGNED_GLOBALS: usize = 32768;

/// `numpr_globals < 65535`: few enough for the 16-bit layout uHexen2's warning names.
const UNSIGNED_GLOBALS: usize = 65535;

/// `numpr_globals > 65530`: KK7's saving warning.
const KK7_GLOBALS: usize = 65530;

/// What `QCC_PR_CRCMessages` prints for a CRC under `verbose`, each CRC it names; the CRCs it
/// warns of are not here.
const RECOGNISED: [(u16, &str); 8] = [
    (54730, "Recognised progs as QuakeWorld\n"),
    (5927, "Recognised progs as NetQuake server gamecode\n"),
    (26940, "Recognised progs as Quake pre-release...\n"),
    (38488, "Recognised progs as original Hexen2\n"),
    (26905, "Recognised progs as Hexen2 Mission Pack\n"),
    (14046, "Recognised progs as Hexen2 (demo)\n"),
    (22390, "Recognised progs as an EXT_CSQC_1 module\n"),
    (10020, "Recognised progs as a MenuQC module\n"),
];

/// DarkPlaces' CSQC CRC, which `QCC_PR_CRCMessages` prints at `VERBOSE_PROGRESS`.
const DARKPLACES_CSQC: (u16, &str) = (52195, "Recognised progs as DP-specific CSQC module\n");

/// What FTEQCC knows of a program as it writes it, which says what it prints.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WriteReport<'a> {
    /// The program as written.
    pub(crate) progs: &'a ProgsFile,
    /// `qcc_targetformat` once every file is read.
    pub(crate) target: TargetFormat,
    /// `verbose` once every file is read.
    pub(crate) verbosity: Verbosity,
    /// The table limits.
    pub(crate) limits: Limits,
    /// Where the locals were laid out.
    pub(crate) laid: Option<LaidLocals>,
    /// The header's CRC, when `end_sys_fields` is defined, which `QCC_PR_CRCMessages` reads.
    pub(crate) system_crc: Option<u16>,
    /// `nummodels` and `numsounds`, the precache lists' lengths (FTEF-17.19).
    pub(crate) models: usize,
    /// `numsounds`.
    pub(crate) sounds: usize,
}

impl WriteReport<'_> {
    /// What `QCC_WriteData` prints before it writes the program, in its order: the locals'
    /// layout under `verbose`; the system definitions the CRC is recognised as; the target's
    /// line, as its `switch (qcc_targetformat)` prints it; and under `verbose` the table sizes,
    /// with the string table's padded to 4 bytes.
    pub(crate) fn before_writing(&self) -> String {
        let verbose = self.verbosity.is_standard();
        let mut text = String::new();
        if verbose && let Some(laid) = self.laid {
            text.push_str(&laid.printed());
        }
        if let Some(crc) = self.system_crc {
            if verbose && let Some((_, line)) = RECOGNISED.iter().find(|(c, _)| *c == crc) {
                text.push_str(line);
            }
            if crc == DARKPLACES_CSQC.0 {
                text.push_str(DARKPLACES_CSQC.1);
            }
        }
        self.target_lines(&mut text);
        if verbose {
            self.statistics(&mut text);
        }
        text
    }

    /// The lines `switch (qcc_targetformat)` prints. A standard, Hexen II or DarkPlaces program
    /// that FTE-24.1's reasons force to the 32-bit layout says so and goes on as an FTE one,
    /// `QCC_OPCodeSetTarget` having made the target FTE's; an FTE or QSS one says it uses that
    /// layout. "There are some functions without bodies" is never printed: a body-less
    /// function is refused before, an `extern` one on any target but FTE's.
    fn target_lines(&self, text: &mut String) {
        let globals = self.progs.globals.len();
        let verbose = self.verbosity.is_standard();
        let reason = Fte32Reason::of(self.progs);
        let large = |at: usize| self.function_name(at);
        let fte = match self.target {
            TargetFormat::Standard | TargetFormat::Hexen2 | TargetFormat::Darkplaces => {
                match reason {
                    Some(Fte32Reason::BigJump(at)) => {
                        let _infallible = writeln!(
                            text,
                            "Forcing target to FTE32 due to large function {}",
                            large(at)
                        );
                        Some(Uhexen2::No)
                    }
                    Some(Fte32Reason::Globals) => match self.target {
                        TargetFormat::Hexen2 => {
                            text.push_str("Forcing target to uHexen2 due to numpr_globals\n");
                            Some(Uhexen2::Yes)
                        }
                        TargetFormat::Standard
                        | TargetFormat::Qss
                        | TargetFormat::Uhexen2
                        | TargetFormat::Kk7
                        | TargetFormat::Fte
                        | TargetFormat::Fteh2
                        | TargetFormat::FteDebug
                        | TargetFormat::Darkplaces
                        | TargetFormat::Qtest => {
                            text.push_str("Forcing target to FTE32 due to numpr_globals\n");
                            Some(Uhexen2::No)
                        }
                    },
                    None => {
                        match self.target {
                            TargetFormat::Hexen2 => {
                                text.push_str("Progs execution requires a Hexen2 compatible HCVM\n")
                            }
                            TargetFormat::Darkplaces => {
                                text.push_str("Progs execution uses extended opcodes.\n");
                            }
                            TargetFormat::Standard
                            | TargetFormat::Qss
                            | TargetFormat::Uhexen2
                            | TargetFormat::Kk7
                            | TargetFormat::Fte
                            | TargetFormat::Fteh2
                            | TargetFormat::FteDebug
                            | TargetFormat::Qtest => {
                                if globals >= SIGNED_GLOBALS {
                                    text.push_str(
                                        "Globals exceeds 32k - an enhanced QCVM will be required\n",
                                    );
                                } else if verbose {
                                    text.push_str("Progs should run on any QuakeC VM\n");
                                }
                            }
                        }
                        None
                    }
                }
            }
            TargetFormat::Fte
            | TargetFormat::Fteh2
            | TargetFormat::FteDebug
            | TargetFormat::Qss => {
                match reason {
                    Some(Fte32Reason::BigJump(at)) => {
                        let _infallible = writeln!(
                            text,
                            "Using 32 bit target due to large function {}",
                            large(at)
                        );
                    }
                    Some(Fte32Reason::Globals) => {
                        text.push_str("Using 32 bit target due to numpr_globals\n");
                    }
                    None => {}
                }
                Some(Uhexen2::No)
            }
            TargetFormat::Uhexen2 => {
                if verbose {
                    text.push_str("uHexen2 will be required\n");
                }
                if globals < UNSIGNED_GLOBALS {
                    text.push_str(
                        "Warning: outputting 32 uHexen2 format when 16bit would suffice\n",
                    );
                }
                None
            }
            TargetFormat::Kk7 => {
                if globals > KK7_GLOBALS {
                    text.push_str(
                        "Warning: Saving is not fully supported. Ensure all engine read fields \
                         and globals are defined early on.\n",
                    );
                }
                text.push_str("A KK compatible executor will be required (FTE/KK)\n");
                None
            }
            TargetFormat::Qtest => {
                text.push_str(
                    "Compiled QTest progs will most likely not work at all. YOU'VE BEEN WARNED!\n",
                );
                None
            }
        };
        if let Some(uhexen2) = fte
            && verbose
        {
            text.push_str(match (self.target, uhexen2) {
                (TargetFormat::Qss, _) => "QSS or FTE will be required\n",
                (_, Uhexen2::Yes) => "FTE or uHexen2 will be required\n",
                (_, Uhexen2::No) => "FTE's QCLib will be required\n",
            });
        }
    }

    /// `"%6i strofs (of %i)\n"` and the other tables' lines.
    fn statistics(&self, text: &mut String) {
        let progs = self.progs;
        let limits = self.limits;
        let strofs = progs.strings.len().next_multiple_of(STRING_ALIGN);
        let _infallible = writeln!(text, "{strofs:6} strofs (of {})", limits.strings);
        let _infallible = writeln!(
            text,
            "{:6} numstatements (of {})",
            progs.statements.len(),
            limits.statements
        );
        let _infallible = writeln!(
            text,
            "{:6} numfunctions (of {})",
            progs.functions.len(),
            limits.functions
        );
        let _infallible = writeln!(
            text,
            "{:6} numglobaldefs (of {})",
            progs.global_defs.len(),
            limits.globals
        );
        let _infallible = writeln!(
            text,
            "{:6} numfielddefs ({} unique) (of {})",
            progs.field_defs.len(),
            progs.entityfields,
            limits.fields
        );
        let _infallible = writeln!(
            text,
            "{:6} numpr_globals (of {})",
            progs.globals.len(),
            limits.regs
        );
        let _infallible = writeln!(text, "{:6} nummodels", self.models);
        let _infallible = writeln!(text, "{:6} numsounds", self.sounds);
    }

    /// `QCC_FunctionForStatement`: the name of the function holding statement `at`, the last
    /// whose first statement is at or before it.
    fn function_name(&self, at: usize) -> String {
        let progs = self.progs;
        i32::try_from(at)
            .ok()
            .and_then(|at| {
                progs
                    .functions
                    .iter()
                    .filter(|f| f.first_statement > 0 && f.first_statement <= at)
                    .max_by_key(|f| f.first_statement)
            })
            .and_then(|f| usize::try_from(f.s_name).ok())
            .and_then(|start| progs.strings.get(start..))
            .and_then(|rest| rest.split(|&b| b == 0).next())
            .map_or_else(String::new, |name| {
                String::from_utf8_lossy(name).into_owned()
            })
    }
}

/// Whether a forced 32-bit layout is uHexen2's, `outputsttype == PST_UHEXEN2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Uhexen2 {
    /// It is.
    Yes,
    /// It is FTE's.
    No,
}

/// What FTEQCC prints once it has written the program, under `verbose`: its size in bytes,
/// `"%6i TOTAL SIZE\n"`, then `"Writing %s for debugging\n"` of the line map, then "Compile
/// Complete" and an empty line. Nothing otherwise.
#[must_use]
pub fn after_writing(verbosity: Verbosity, size: usize, lno: &Path) -> String {
    if !verbosity.is_standard() {
        return String::new();
    }
    format!(
        "{size:6} TOTAL SIZE\nWriting {} for debugging\nCompile Complete\n\n",
        lno.display()
    )
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use qc_preproc::{CommandLine, Verbosity};
    use qc_progs::opcode::Opcode;
    use qc_progs::{Function, ProgsFile, Statement, TargetFormat};
    use qc_types::Slot;

    use super::{WriteReport, after_writing};
    use crate::program::LaidLocals;

    /// What the axes a test is about change of an ordinary report.
    #[derive(Clone, Default)]
    struct ReportSpec {
        target: TargetFormat,
        verbose: bool,
        globals: usize,
        far_jump: bool,
        system_crc: Option<u16>,
    }

    /// The program the report is of: `main`, whose statement 1 is a `GOTO` past `0x7fff` when
    /// `far_jump`, and `globals` globals.
    fn progs(spec: &ReportSpec) -> ProgsFile {
        let goto = u32::from(Opcode::Goto.number());
        let far = if spec.far_jump { 0x8000 } else { 1 };
        ProgsFile {
            statements: vec![
                Statement::default(),
                Statement {
                    op: goto,
                    a: far,
                    b: 0,
                    c: 0,
                },
            ],
            functions: vec![
                Function::default(),
                Function {
                    first_statement: 1,
                    s_name: 1,
                    ..Function::default()
                },
            ],
            strings: b"\0main\0".to_vec(),
            globals: vec![Slot::from_bits(0); spec.globals],
            ..ProgsFile::default()
        }
    }

    /// What is printed before the program is written.
    fn printed(spec: &ReportSpec) -> String {
        let progs = progs(spec);
        let verbosity = if spec.verbose {
            Verbosity::STANDARD
        } else {
            Verbosity::PROGRESS
        };
        WriteReport {
            progs: &progs,
            target: spec.target,
            verbosity,
            limits: CommandLine::new::<&str>(&[]).limits(),
            laid: Some(LaidLocals {
                after_globals: 10,
                after_private: 13,
                end: 15,
            }),
            system_crc: spec.system_crc,
            models: 2,
            sounds: 1,
        }
        .before_writing()
    }

    /// `printed` with only `target` and `verbose` changed.
    fn target_text(target: TargetFormat, verbose: bool, globals: usize) -> String {
        printed(&ReportSpec {
            target,
            verbose,
            globals,
            ..ReportSpec::default()
        })
    }

    // spec FTEF-21.46: under `verbose` the locals' layout, the standard target's line and the
    // tables' sizes, the string table's padded to 4, against the default limits
    #[test]
    fn verbose_prints_the_layout_and_the_tables() {
        assert_eq!(
            target_text(TargetFormat::Standard, true, 16),
            "2 shared locals, 3 private, 5 total\n\
             Progs should run on any QuakeC VM\n\
             \x20    8 strofs (of 2097152)\n\
             \x20    2 numstatements (of 1048576)\n\
             \x20    2 numfunctions (of 32768)\n\
             \x20    0 numglobaldefs (of 131072)\n\
             \x20    0 numfielddefs (0 unique) (of 8192)\n\
             \x20   16 numpr_globals (of 2097152)\n\
             \x20    2 nummodels\n\
             \x20    1 numsounds\n"
        );
        assert_eq!(target_text(TargetFormat::Standard, false, 16), "");
    }

    // spec FTEF-21.46: a target's line is printed whatever `verbose` is, but the standard
    // target's "should run" line and the "will be required" lines only under it
    #[test]
    fn each_target_prints_its_line() {
        let quiet = |target| target_text(target, false, 16);
        assert_eq!(
            quiet(TargetFormat::Hexen2),
            "Progs execution requires a Hexen2 compatible HCVM\n"
        );
        assert_eq!(
            quiet(TargetFormat::Darkplaces),
            "Progs execution uses extended opcodes.\n"
        );
        assert_eq!(quiet(TargetFormat::Fte), "");
        assert_eq!(
            quiet(TargetFormat::Kk7),
            "A KK compatible executor will be required (FTE/KK)\n"
        );
        assert_eq!(
            quiet(TargetFormat::Qtest),
            "Compiled QTest progs will most likely not work at all. YOU'VE BEEN WARNED!\n"
        );
        assert_eq!(
            quiet(TargetFormat::Uhexen2),
            "Warning: outputting 32 uHexen2 format when 16bit would suffice\n"
        );
        assert_eq!(quiet(TargetFormat::Standard), "");
        let required = |target| {
            let text = target_text(target, true, 16);
            text.lines().nth(1).unwrap().to_owned()
        };
        assert_eq!(required(TargetFormat::Fte), "FTE's QCLib will be required");
        assert_eq!(
            required(TargetFormat::Fteh2),
            "FTE's QCLib will be required"
        );
        assert_eq!(required(TargetFormat::Qss), "QSS or FTE will be required");
        assert_eq!(required(TargetFormat::Uhexen2), "uHexen2 will be required");
    }

    // spec FTEF-21.46: past 32767 globals the standard target says an enhanced VM is needed,
    // and past 65530 each target says why it takes the 32-bit layout, KK7 warns of saving
    #[test]
    fn many_globals_are_reported() {
        assert_eq!(
            target_text(TargetFormat::Standard, false, 32768),
            "Globals exceeds 32k - an enhanced QCVM will be required\n"
        );
        assert_eq!(target_text(TargetFormat::Standard, false, 32767), "");
        let many = 65531;
        assert_eq!(
            target_text(TargetFormat::Standard, false, many),
            "Forcing target to FTE32 due to numpr_globals\n"
        );
        assert_eq!(
            target_text(TargetFormat::Hexen2, false, many),
            "Forcing target to uHexen2 due to numpr_globals\n"
        );
        assert!(target_text(TargetFormat::Hexen2, true, many).contains(
            "Forcing target to uHexen2 due to numpr_globals\nFTE or uHexen2 will be required\n"
        ));
        assert_eq!(
            target_text(TargetFormat::Fte, false, many),
            "Using 32 bit target due to numpr_globals\n"
        );
        assert_eq!(target_text(TargetFormat::Uhexen2, false, 65535), "");
        assert!(target_text(TargetFormat::Kk7, false, many).starts_with("Warning: Saving"));
        assert!(!target_text(TargetFormat::Kk7, false, 65530).starts_with("Warning: Saving"));
    }

    // spec FTEF-21.46: a far jump names its function, first of the reasons
    #[test]
    fn a_far_jump_names_its_function() {
        let far = |target| {
            printed(&ReportSpec {
                target,
                far_jump: true,
                globals: 65531,
                ..ReportSpec::default()
            })
        };
        assert_eq!(
            far(TargetFormat::Standard),
            "Forcing target to FTE32 due to large function main\n"
        );
        assert_eq!(
            far(TargetFormat::Qss),
            "Using 32 bit target due to large function main\n"
        );
    }

    // spec FTEF-21.46: a CRC of known system definitions is named under `verbose` when
    // `end_sys_fields` is defined; DarkPlaces' CSQC always
    #[test]
    fn known_crcs_are_recognised() {
        let crc = |system_crc, verbose| {
            printed(&ReportSpec {
                target: TargetFormat::Fte,
                verbose,
                system_crc,
                ..ReportSpec::default()
            })
        };
        assert!(crc(Some(5927), true).contains("Recognised progs as NetQuake server gamecode\n"));
        assert!(!crc(Some(5927), false).contains("Recognised"));
        assert!(!crc(None, true).contains("Recognised"));
        assert!(!crc(Some(1), true).contains("Recognised"));
        assert_eq!(
            crc(Some(52195), false),
            "Recognised progs as DP-specific CSQC module\n"
        );
    }

    // spec FTEF-21.46: once written, under `verbose`, the file's size, the line map's name and
    // "Compile Complete"
    #[test]
    fn verbose_prints_after_writing() {
        let lno = std::path::Path::new("progs.lno");
        assert_eq!(
            after_writing(Verbosity::STANDARD, 458, lno),
            "   458 TOTAL SIZE\nWriting progs.lno for debugging\nCompile Complete\n\n"
        );
        assert_eq!(after_writing(Verbosity::PROGRESS, 458, lno), "");
    }
}
