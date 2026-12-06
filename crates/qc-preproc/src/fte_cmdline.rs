// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qccmain.c, QCC_PR_CommandLinePrecompilerOptions, QCC_SetDefaultProperties, QCC_main
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_pr_lex.c, QCC_PR_DefineName, QCC_PR_AddIncludePath
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/qclib/qcc_cmdlib.c, QCC_CheckParm

//! What FTEQCC's command line says against no file, "cmdline" (FTEF-14.89): the warnings
//! `QCC_PR_CommandLinePrecompilerOptions` gives an option it does not take, a `-D` that defines a
//! macro anew and an `-I` that does not fit, and the help `QCC_main` prints instead of compiling.
//! Ported from FTEQCC's behaviour under ADR-0017's clean-port policy.

use crate::fte_directive::{FTE_MAX_MACRO_NAME, FteState};
use crate::fte_options::{Std, after};
use crate::fte_pragma::target_named;
use crate::fte_tables::{FLAGS, OPTIMISATIONS};
use crate::fte_warning::{FteWarning, WarningSettings};
use crate::{Code, CommandLine};

/// `QCC_main`'s help, printed instead of compiling when an option asks for it (FTEF-14.89).
pub const FTEQCC_HELP: &str = "Compile args:\n \
-src <DIRECTORY> : look for the progs.src and qc files in a different directory\n \
-srcfile <PATH> : explicit path for your starting .src file\n \
-O0 : disable optimisations\n \
-O1 : optimise for size\n \
-O2 : optimise more - some behaviours may change\n \
-O3 : optimise lots - experimental or non-future-proof\n \
-O<NAME> : enable an optimisation\n \
-Ono-<NAME> : disable optimisations\n \
-K[no-]<KEYWORD> : activate or deactivate a keyword\n     \
note that inactive keywords can still be used via __keyword\n \
-Wall : give a stupid number of warnings\n \
-T<TARGET> : set an output format\n     \
q1, h2, qtest, fte_5768, dp, kk7\n \
-F[no-]<FLAG> : Enable or disable some flagged setting\n     \
wasm : causes FTEQCC to dump all asm to qc.asm\n     \
autoproto : enable automatic prototyping\n     \
subscope : make locals specific to their subscope\n     \
assumeint : don't force immediates to floats, preserving precision\n     \
dumpautocvars : write a .cfg containing all autocvars, to be inserted into your mod's \
default.cfg file\n     \
dumplocalisation : write a localisation template file\n     \
dumpopcodes : write an opcodes file\n \
-D<MACRO>=<VALUE> : define a preprocessor macro via the commandline\n \
-I<PATH> : specify an alternative path to search for includes\n \
-std=<STD> : change default settings to be more accepting of code for other compilers\n     \
qcc(vanilla), hcc(hexen2), C, qccx, reacc(for nehahra)\n";

/// The options that ask for the help, any of them in any case (`QCC_CheckParm ("/?") ||
/// QCC_CheckParm ("?") || QCC_CheckParm ("-?") || QCC_CheckParm ("-help") || QCC_CheckParm
/// ("--help")`).
pub const HELP_OPTIONS: [&[u8]; 5] = [b"/?", b"?", b"-?", b"-help", b"--help"];

/// The options `-max_regs` to `-max_macros`, each taking the next argument
/// (`if (++i == myargc) QCC_PR_Warning(..., "Missing value for %s arg", ...)`).
const MAX_OPTIONS: [&[u8]; 9] = [
    b"-max_regs",
    b"-max_strings",
    b"-max_globals",
    b"-max_fields",
    b"-max_statements",
    b"-max_functions",
    b"-max_types",
    b"-max_temps",
    b"-max_macros",
];

/// The `-F` names no row of `compiler_flag[]` has that FTEQCC still takes, and does not warn of.
const COMPAT_FLAGS: [&[u8]; 10] = [
    b"short-logic",
    b"correct-logic",
    b"false-empty-strings",
    b"true-empty-strings",
    b"emulate-state",
    b"arithmetic-exceptions",
    b"lno",
    b"return-assignments",
    b"relaxed-switch",
    b"bail-on-werror",
];

/// The options that set an optimisation level, each at its level's index: `-O0` to `-O3`.
const LEVELS: [&[u8]; 4] = [b"-O0", b"-O1", b"-O2", b"-O3"];

/// The optimisation level of `filenames`, `optimisations[]`' `"f", 1`: on from `-O1`.
const FILENAMES_LEVEL: u8 = 1;

/// One warning or error the command line gives, at no place in a file (FTEF-14.89).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLineMessage {
    /// Its code, as the warning settings in force at its option make it.
    pub code: Code,
    /// FTEQCC's text.
    pub message: String,
}

/// What reading the options has set so far.
struct Reading {
    settings: WarningSettings,
    /// Unused: `-Werror` turns the warnings into errors only after every option is read.
    werror: bool,
    /// The macro table, `FTEQCC` and `__FTEQCC__` in it: each name and its body.
    macros: Vec<(Vec<u8>, Vec<u8>)>,
    includes: FteState,
    filenames: bool,
    messages: Vec<CommandLineMessage>,
}

impl Reading {
    /// Gives `message` as `code`, an FTEQCC warning, under the settings in force.
    fn warn(&mut self, code: Code, message: String) {
        if let Some(code) = self.settings.reported_code(code) {
            self.messages.push(CommandLineMessage { code, message });
        }
    }

    /// `QCC_PR_Warning(WARN_BADPARAMS, "cmdline", 0, ...)`: a warning FTEQCC gives no name.
    fn bad_param(&mut self, message: String) {
        self.warn(Code::W0117, message);
    }

    /// `QCC_PR_DefineName(name, value)` of a `-D` option.
    fn define(&mut self, name: &[u8], value: &[u8]) {
        if name.is_empty() || name.len() > FTE_MAX_MACRO_NAME {
            self.messages.push(CommandLineMessage {
                code: Code::E0121,
                message: "Compiler constant name length is too long or short".to_owned(),
            });
            return;
        }
        // `if (strcmp(cnst->value, value?value:"") || ...)`, the table searched exactly: the
        // search in any case is set after the options are read.
        if let Some(at) = self.macros.iter().position(|(known, _)| known == name) {
            let (_, body) = self.macros.remove(at);
            if body != value {
                let text = String::from_utf8_lossy(name);
                let message = format!("Duplicate definition for Precompiler constant {text}");
                self.warn(Code::W0207, message);
            }
        }
        self.macros.push((name.to_vec(), value.to_vec()));
    }
}

impl CommandLine {
    /// This command line with `leading` before its arguments: FTEQCC's whole line, a module's
    /// `-I` and `-D` options (FTEF-14.48, FTEF-14.49) before the dialect's and its own
    /// (FTEF-14.89).
    #[must_use]
    pub fn preceded_by<A: AsRef<[u8]>>(&self, leading: &[A]) -> Self {
        let mut args: Vec<Vec<u8>> = leading.iter().map(|a| a.as_ref().to_vec()).collect();
        args.extend(self.args.iter().cloned());
        Self { args }
    }

    /// Whether an option asks for the help, which FTEQCC prints instead of compiling
    /// ([`FTEQCC_HELP`], FTEF-14.89).
    #[must_use]
    pub fn asks_for_help(&self) -> bool {
        self.options().any(|arg| {
            HELP_OPTIONS
                .iter()
                .any(|help| arg.eq_ignore_ascii_case(help))
        })
    }

    /// Each `-DNAME` or `-DNAME=VALUE` option's name and body, in order, as
    /// `QCC_PR_DefineName` is given them (`val = strchr(name, '=')`); a name without `=` has an
    /// empty body.
    #[must_use]
    pub fn defines(&self) -> Vec<(String, String)> {
        let mut defines = Vec::new();
        for arg in self.options() {
            let Some(rest) = arg.strip_prefix(b"-D") else {
                continue;
            };
            let (name, value) = split_define(rest);
            defines.push((
                String::from_utf8_lossy(name).into_owned(),
                String::from_utf8_lossy(value).into_owned(),
            ));
        }
        defines
    }

    /// Each `-IDIR` option's directory, or a bare `-I`'s next argument (`if (!*name &&
    /// i+1<myargc) name = myargv[++i];`), in order; a bare `-I` that ends the line names none,
    /// the empty name `QCC_PR_AddIncludePath` takes as `.`.
    #[must_use]
    pub fn include_dirs(&self) -> Vec<Vec<u8>> {
        let mut dirs = Vec::new();
        let mut args = self.args.iter();
        while let Some(arg) = args.next() {
            if is_valued(arg) {
                args.next();
                continue;
            }
            let Some(name) = arg.strip_prefix(b"-I") else {
                continue;
            };
            if name.is_empty() {
                dirs.push(args.next().cloned().unwrap_or_default());
            } else {
                dirs.push(name.to_vec());
            }
        }
        dirs
    }

    /// The warnings and errors reading the options gives, in order, each as the warning
    /// settings read so far make it (FTEF-14.89).
    #[must_use]
    pub fn messages(&self) -> Vec<CommandLineMessage> {
        let mut reading = Reading {
            settings: self.warnings_before(WarningSettings::default()),
            werror: false,
            macros: vec![
                (b"FTEQCC".to_vec(), Vec::new()),
                (b"__FTEQCC__".to_vec(), Vec::new()),
            ],
            includes: FteState::default(),
            filenames: self.optimisation_level() >= Some(FILENAMES_LEVEL),
            messages: Vec::new(),
        };
        let mut args = self.args.iter();
        while let Some(given) = args.next() {
            let shown = String::from_utf8_lossy(given).into_owned();
            let arg = &*Self::switch(given);
            if is_valued(arg) {
                if args.next().is_none() && MAX_OPTIONS.contains(&arg) {
                    reading.bad_param(format!("Missing value for {shown} arg"));
                }
                continue;
            }
            Self::read_warning_option(&mut reading.settings, &mut reading.werror, arg);
            match arg {
                b"-v" | b"-progdefs" | b"-copy" | b"-h2" | b"-fteh2" | b"-fte" | b"-dp"
                | b"-stdout" | b"-log" | b"-nolog" | b"--help" | b"-help" | b"-srcfile"
                | b"-src" => continue,
                b"-qc" | b"-E" => {
                    reading.bad_param(format!("Argument {shown} is experimental"));
                    continue;
                }
                b"-bspmodels" | b"-pak" | b"-pak2" => {
                    reading.bad_param(format!("Argument {shown} is not supported"));
                    continue;
                }
                b"--version" => continue,
                _ => {}
            }
            if arg.starts_with(b"-o") {
                continue;
            }
            if let Some(rest) = arg.strip_prefix(b"-D") {
                let (name, value) = split_define(rest);
                reading.define(name, value);
            } else if let Some(name) = arg.strip_prefix(b"-I") {
                let name = if name.is_empty() {
                    args.next().map_or(&b""[..], Vec::as_slice)
                } else {
                    name
                };
                if let Some(message) = reading.includes.add_include_dir(name) {
                    reading.warn(Code::W0117, message.to_owned());
                }
            } else if let Some(name) = after(arg, b"-O") {
                Self::read_optimisation(&mut reading, name, &shown);
            } else if let Some(name) = after(arg, b"-K") {
                let name = after(name, b"no-").unwrap_or(name);
                if !is_flag(name) {
                    reading.bad_param(format!("Unrecognised keyword parameter ({shown})"));
                }
            } else if let Some(name) = after(arg, b"-std=") {
                if Std::of(name) == Std::Unknown {
                    reading.bad_param(format!("Unrecognised std parameter ({shown})"));
                }
            } else if after(arg, b"-state-fps=").is_some() {
                // FTEF-14.88: the frame rate, read before the options.
            } else if let Some(name) = after(arg, b"-F") {
                Self::read_flag(&mut reading, name, &shown);
            } else if let Some(name) = arg.strip_prefix(b"-T") {
                if name != b"parse" && target_named(name).is_none() {
                    reading.bad_param(format!("Unrecognised target parameter ({shown})"));
                }
            } else if let Some(name) = after(arg, b"-W") {
                let known = [&b"all"[..], b"extra", b"none", b"error", b"no-mundane"]
                    .iter()
                    .any(|word| name.eq_ignore_ascii_case(word));
                let name = after(name, b"error-")
                    .or_else(|| after(name, b"no-"))
                    .unwrap_or(name);
                if !known && FteWarning::for_name(name).is_none() {
                    reading.bad_param(format!("Unrecognised warning parameter ({shown})"));
                }
            } else if arg.first() == Some(&b'-') || (cfg!(windows) && arg.first() == Some(&b'/')) {
                reading.bad_param(format!("Unrecognised parameter ({shown})"));
            }
        }
        reading.messages
    }

    /// `-ONAME` or `-Ono-NAME`, NAME an optimisation's abbreviation or name in any case, or
    /// `overlap-locals`; a digit `0` to `3` is a level, read before the options.
    fn read_optimisation(reading: &mut Reading, name: &[u8], shown: &str) {
        if name.first().is_some_and(|b| (b'0'..=b'3').contains(b)) {
            return;
        }
        let (name, on) = match after(name, b"no-") {
            Some(name) => (name, false),
            None => (name, true),
        };
        let row = OPTIMISATIONS.iter().find(|(abbrev, full)| {
            (!abbrev.is_empty() && name.eq_ignore_ascii_case(abbrev.as_bytes()))
                || name.eq_ignore_ascii_case(full.as_bytes())
        });
        match row {
            Some((_, full)) => {
                if *full == "filenames" {
                    reading.filenames = on;
                }
            }
            None if name.eq_ignore_ascii_case(b"overlap-locals") => {}
            None => reading.bad_param(format!("Unrecognised optimisation parameter ({shown})")),
        }
    }

    /// `-FNAME` or `-Fno-NAME`: a row of `compiler_flag[]`, a compatibility name, else
    /// "Unrecognised flag parameter"; `-Flno` turns `filenames` off, saying so when it was on.
    fn read_flag(reading: &mut Reading, name: &[u8], shown: &str) {
        let name = after(name, b"no-").unwrap_or(name);
        if is_flag(name) {
            return;
        }
        if !COMPAT_FLAGS
            .iter()
            .any(|known| name.eq_ignore_ascii_case(known))
        {
            reading.bad_param(format!("Unrecognised flag parameter ({shown})"));
            return;
        }
        if name.eq_ignore_ascii_case(b"lno") && reading.filenames {
            reading.bad_param("Disabling -Ofilenames to satisfy -flno request".to_owned());
            reading.filenames = false;
        }
    }

    /// The level `-O0` to `-O3` sets, the first of them FTEQCC looks for that is given, in any
    /// case (`QCC_CheckParm("-O0")`, then `-O1`, `-O2` and `-O3`); `None` for none.
    fn optimisation_level(&self) -> Option<u8> {
        let at = LEVELS
            .iter()
            .position(|option| self.options().any(|arg| arg.eq_ignore_ascii_case(option)))?;
        u8::try_from(at).ok()
    }
}

/// Whether `arg` takes the next argument as its value.
fn is_valued(arg: &[u8]) -> bool {
    matches!(arg, b"-srcfile" | b"-src" | b"-o") || MAX_OPTIONS.contains(&arg)
}

/// Whether `name` is a row of `compiler_flag[]`, its abbreviation in any case.
fn is_flag(name: &[u8]) -> bool {
    FLAGS
        .iter()
        .any(|row| name.eq_ignore_ascii_case(row.name.as_bytes()))
}

/// A `-D` option's text after `-D` split at its first `=` into the name and the body, the body
/// empty without one (`val = strchr(name, '=')`).
fn split_define(rest: &[u8]) -> (&[u8], &[u8]) {
    match rest.iter().position(|&b| b == b'=') {
        Some(at) => (
            rest.get(..at).unwrap_or_default(),
            rest.get(at.saturating_add(1)..).unwrap_or_default(),
        ),
        None => (rest, &[]),
    }
}
