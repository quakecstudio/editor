// SPDX-License-Identifier: GPL-3.0-or-later

//! A module's compiler options (PRJ-2.18): the command line id's `qcc` or FTEQCC is run with,
//! which `quakec.toml`'s `options` and `quakec-ide build` give. Their `-D` and `-I` options are
//! the module's defines and include directories too, and id's `-src` names the directory its
//! `progs.src` is read from.

use std::path::{Path, PathBuf};

use qc_preproc::{CommandLine, FlagSettings, FteFlag, HELP_OPTIONS};

use crate::{Define, Dialect, MissingSource, normalize};

/// The options FTEQCC's front end takes to archive or decompile instead of compiling
/// (`qcctui.c`, `main`: `-d`, `-l`, `-x`, `-p`, `-z`, `-0`, `-9`).
const ARCHIVE_OPTIONS: [&str; 7] = ["-d", "-l", "-x", "-p", "-z", "-0", "-9"];

/// The FTEQCC options that take the next argument as their value and choose nothing of the
/// files: `-I` alone and the `-max_` limits.
const VALUED: [&str; 10] = [
    "-I",
    "-max_regs",
    "-max_strings",
    "-max_globals",
    "-max_fields",
    "-max_statements",
    "-max_functions",
    "-max_types",
    "-max_temps",
    "-max_macros",
];

/// An option that chooses the files, the output or the tool, which a module's `src` and
/// `output` give (PRJ-2.18).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OptionError {
    /// The option.
    ChoosesFiles(String),
}

/// What a module's options give beyond the command line itself.
#[derive(Debug, Default)]
pub(crate) struct CompilerOptions {
    /// Each `-D` option's define, in order.
    pub(crate) defines: Vec<Define>,
    /// Each `-I` option's directory, as given, which the graph joins to the source's.
    pub(crate) include_dirs: Vec<PathBuf>,
    /// What the module reads when its source cannot be opened: FTEQCC's `-Facc`, on with
    /// `-std=reacc` too, lists the source directory's `.qc` files (PRJ-4.16).
    pub(crate) missing: MissingSource,
    /// id's `-src DIR`: the directory its `progs.src` is read from, under the source's.
    source_dir: Option<PathBuf>,
}

impl CompilerOptions {
    /// The include directories the options give a module whose source is `src`. PRJ-2.18: FTEQCC
    /// runs in the source's directory, so an `-I` is under it.
    pub(crate) fn include_dirs_from(&self, src: &Path) -> Vec<PathBuf> {
        let src_dir = src.parent().unwrap_or_else(|| Path::new(""));
        self.include_dirs
            .iter()
            .map(|dir| normalize(&src_dir.join(dir)))
            .collect()
    }

    /// Reads `options` for a module in `dialect`. Under FTEQCC's dialects an option that names
    /// a source file (an argument that is no option), the source or the output (`-srcfile`,
    /// `-src`, `-o`), or makes FTEQCC archive, decompile, print its version, preprocess only
    /// (`-E`) or write an object file (`-qc`) instead, is refused: the module's `src` and
    /// `output` say those (PRJ-2.18).
    ///
    /// # Errors
    ///
    /// [`OptionError::ChoosesFiles`] with the refused option.
    pub(crate) fn read(dialect: Dialect, options: &[String]) -> Result<Self, OptionError> {
        if dialect == Dialect::Vanilla {
            // id's `p = CheckParm ("-src"); if (p && p < argc-1 )`: the first, in any case.
            let at = options.iter().position(|o| o.eq_ignore_ascii_case("-src"));
            let source_dir = at
                .and_then(|at| options.get(at.saturating_add(1)))
                .map(PathBuf::from);
            return Ok(Self {
                source_dir,
                ..Self::default()
            });
        }
        let mut args = options.iter();
        while let Some(option) = args.next() {
            if VALUED.contains(&option.as_str()) {
                args.next();
                continue;
            }
            // FTEF-14.92: a help option, `/?` and `?` among them, names no file.
            let help = HELP_OPTIONS
                .iter()
                .any(|ask| option.as_bytes().eq_ignore_ascii_case(ask));
            let names_files = !option.starts_with('-') && !help;
            let chooses = ["-srcfile", "-src", "--version", "-E", "-qc"].contains(&option.as_str())
                || option.starts_with("-o")
                || ARCHIVE_OPTIONS.contains(&option.as_str());
            if names_files || chooses {
                return Err(OptionError::ChoosesFiles(option.clone()));
            }
        }
        let line = CommandLine::new(options);
        let acc = line.flags(FlagSettings::default()).is_on(FteFlag::Acc);
        Ok(Self {
            missing: if acc {
                MissingSource::QcFiles
            } else {
                MissingSource::Nothing
            },
            defines: line
                .defines()
                .into_iter()
                .map(|(name, value)| Define { name, value })
                .collect(),
            include_dirs: line
                .include_dirs()
                .into_iter()
                .map(|dir| PathBuf::from(String::from_utf8_lossy(&dir).into_owned()))
                .collect(),
            source_dir: None,
        })
    }

    /// The module's source, `src`, or with id's `-src DIR` the `progs.src` of `DIR` beside it
    /// (`sprintf (filename, "%sprogs.src", sourcedir);`).
    pub(crate) fn source(&self, src: &Path) -> PathBuf {
        match &self.source_dir {
            Some(dir) => {
                let base = src.parent().unwrap_or_else(|| Path::new(""));
                crate::normalize(&base.join(dir).join("progs.src"))
            }
            None => src.to_path_buf(),
        }
    }
}
