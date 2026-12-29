// SPDX-License-Identifier: GPL-3.0-or-later

//! The QuakeC preprocessor.
//!
//! Turns the source files of one `progs.src` into the token streams the parser reads: it runs
//! the directives of QC-9 (`#include`, `#define`, `#undef`, `#ifdef`, `#ifndef`, `#else`,
//! `#endif`), expands macros, and resolves frame macro references against each source file's
//! `$frame` list (QC-8). Every token produced by expansion records the macro use it came from
//! and where its text is in the definition (QC-9.7), so a diagnostic can point at either.
//!
//! id's `qcc` has no preprocessor, so for vanilla code (where no line starts with `#` and a
//! name, QC-9.1) the only change is frame macro resolution. The directive set is this
//! project's own definition; FTEQCC's pragmas come with the dialect profiles. In an FTEQCC
//! dialect the preprocessor reads FTEQCC's directives as FTEQCC's `QCC_PR_Precompiler` does,
//! as bytes, wherever FTEQCC meets one (`docs/spec/dialect-fteqcc.md`, FTEF-14.33 to FTEF-14.96,
//! `fte_directive`), and its macros as text (FTEF-14.13 to FTEF-14.74, `fte_macro`).

mod build_env;
mod build_file;
mod compiler_flags;
pub mod cond;
mod forced_crc;
mod frame_rate;
mod fte_cmdline;
mod fte_comment;
mod fte_directive;
mod fte_keywords;
mod fte_line;
mod fte_macro;
mod fte_options;
mod fte_pragma;
mod fte_print;
pub(crate) mod fte_tables;
mod fte_warning;
mod gmqcc_config;
mod gmqcc_options;
mod source;

#[cfg(test)]
mod tests;

mod frames;
mod hide;
mod macros;
mod output;
mod run;
mod token_stream;
mod vanilla_directive;
mod vanilla_macro;
mod walk;

use frames::CarriedFrame;
pub use frames::LIMIT_QCC_MAX_FRAMES;
pub use macros::DefinedMacro;
use macros::{Body, Macro, MacroTable, Variadic};
use output::Expansion;
pub use output::{Diagnostic, ExpansionId, FileOutput, PpToken};
use token_stream::Lexing;

pub use build_env::{BuildEnv, BuildTime, CRandom, GitConstant, GitSource};
pub use build_file::{BuildFile, FileKind, MergeRefusal};
pub use compiler_flags::{CompilerFlags, FlagEdit, PragmaDefault, Priorities};
pub use forced_crc::ForcedCrc;
pub use frame_rate::FrameRate;
pub use fte_cmdline::{CommandLineMessage, FTEQCC_HELP, HELP_OPTIONS};
pub use fte_comment::qcc_lex_comment;
pub use fte_directive::{
    FileStart, FteEvent, FteFileReader, ModuleState, com_parse, include_dir_name, join_paths,
    pragma_include_dir, qcc_cached_text, qcc_load_as, qcc_load_in_place, skip_script_line,
};
pub use fte_keywords::{Enabled, Keyword, KeywordEdit, Keywords};
pub use fte_line::{fte_directive_end, relex_from};
pub use fte_options::{CommandLine, Limits};
pub use fte_pragma::FlagSettings;
pub use fte_print::{MessageStyle, Verbosity};
pub use fte_tables::{FteFlag, is_opcode_name};
pub use fte_warning::{FteWarning, WarningAction, WarningSettings};
pub use gmqcc_config::{GMQCC_CONFIG_FILES, GmqccConfig, GmqccConfigMessage};
pub use gmqcc_options::{DeadCodeFolding, GmqccCodegen, GmqccReport, LogicJumps};
pub use source::TextOrigin;
pub use source::{
    FileId, FileRules, FileSpan, FsLoader, Loader, MemoryLoader, SourceFile, SourceMap,
    stored_among,
};

use qc_progs::TargetFormat;

use fte_directive::FteState;
use fte_macro::ChunkReader;
use std::collections::HashMap;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use qc_lexer::{Code, Dialect, Span};

/// The preprocessor for one `progs.src`: macros run on from one file to the next (QC-9.8).
#[derive(Debug)]
pub struct Preprocessor<L> {
    loader: L,
    dialect: Dialect,
    sources: SourceMap,
    macros: MacroTable,
    expansions: Vec<Expansion>,
    /// In an FTEQCC dialect, every frame macro defined so far (FTE-22.4).
    carried_frames: HashMap<String, CarriedFrame>,
    /// In an FTEQCC dialect, the name of the last `$modelname`, FTEQCC's
    /// `pr_framemodelname` (FTEF-18.16).
    model_name: String,
    /// Whether FTEQCC's frame macro table is full (FTEF-18.17), so the error is given once.
    frames_full: bool,
    /// In an FTEQCC dialect, what FTEQCC's directives keep from file to file.
    fte: FteState,
    /// The module's include directories, FTEQCC's `-I` options (FTEF-14.49), as FTEQCC keeps
    /// them, as bytes.
    command_line_dirs: Vec<Vec<u8>>,
    /// In an FTEQCC dialect, the command line's options that set the warnings and the compiler
    /// flags, read again each time the settings are reset (FTEF-14.72).
    command_line: CommandLine,
    /// The same directories as given, where the vanilla dialect looks for an `#include`
    /// (QC-9.20).
    include_dirs: Vec<PathBuf>,
    /// The directory the name an `#include` is joined to is opened in, FTEQCC's working
    /// directory (PRJ-6.8); empty by default, so a name is opened as it is.
    working_dir: PathBuf,
    /// How many times a macro has been defined or undefined, so a text lexed under
    /// `macroinstrings` is lexed again after it (FTEF-12.12).
    macro_edits: u64,
    /// The module's defines (PRJ-5.4), defined again at each restart.
    defines: Vec<(String, String)>,
    /// How the module's names open its files (PRJ-7).
    file_rules: FileRules,
    /// What the build reads of the machine: its time, `rand`, and `git` (FTEF-14.83 to
    /// FTEF-14.87); kept apart so a built-in constant drawn while a macro is read draws it.
    build: core::cell::RefCell<BuildEnv>,
}

/// The path with `.` removed and `..` folded into the component before it, so one file has
/// one name on the include stack.
#[must_use]
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                let parent_is_name =
                    matches!(out.components().next_back(), Some(Component::Normal(_)));
                if parent_is_name {
                    out.pop();
                } else {
                    out.push(component);
                }
            }
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                out.push(component);
            }
        }
    }
    out
}

impl<L: Loader> Preprocessor<L> {
    /// A preprocessor that reads files through `loader`, with no macros defined.
    pub fn new(loader: L) -> Self {
        Self {
            loader,
            dialect: Dialect::Vanilla,
            sources: SourceMap::default(),
            macros: MacroTable::default(),
            expansions: Vec::new(),
            carried_frames: HashMap::new(),
            model_name: String::new(),
            frames_full: false,
            fte: FteState::default(),
            command_line_dirs: Vec::new(),
            command_line: CommandLine::default(),
            include_dirs: Vec::new(),
            working_dir: PathBuf::new(),
            macro_edits: 0,
            defines: Vec::new(),
            file_rules: FileRules::Host,
            build: core::cell::RefCell::new(BuildEnv::of_machine()),
        }
    }

    /// Takes what the build reads of the machine from `build` instead of the machine
    /// (FTEF-14.83 to FTEF-14.87).
    #[must_use]
    pub fn with_build_env(self, build: BuildEnv) -> Self {
        Self {
            build: core::cell::RefCell::new(build),
            ..self
        }
    }

    /// The text of the built-in constant `name` at `line` of the file named `file`: those of the
    /// text being read, then those of the machine (FTEF-14.82 to FTEF-14.87).
    fn builtin_text(&self, name: &[u8], line: i32, file: &[u8]) -> Option<Vec<u8>> {
        fte_macro::builtin_text(name, line, file).or_else(|| {
            self.build
                .borrow_mut()
                .builtin_text(name, &self.working_dir)
        })
    }

    /// Gives the module's defines, `NAME` and its body, defined before the first file and again
    /// before the second autoprototyping pass (PRJ-5.4), as FTEQCC's `-D` options are. Each is a
    /// macro of no file; under FTEQCC its body is the text, else the text's tokens.
    #[must_use]
    pub fn with_defines(mut self, defines: &[(String, String)]) -> Self {
        self.defines = defines.to_vec();
        self.define_module_names();
        self
    }

    /// Defines [`Self::with_defines`]'s names (PRJ-5.4).
    fn define_module_names(&mut self) {
        let nowhere = FileId::new(u32::MAX);
        // GMQ-30: under GMQCC `ftepp_create`'s macros come first.
        let mut defines = if self.dialect == Dialect::Gmqcc {
            gmqcc_options::GmqccOptions::new(&self.command_line).predefined()
        } else {
            Vec::new()
        };
        defines.extend(self.defines.iter().cloned());
        for (name, value) in defines {
            let body = if self.dialect.has_fteqcc_extensions() {
                let at = FileSpan {
                    file: nowhere,
                    span: Span::new(0, 0),
                };
                Body::Text(Rc::new(fte_macro::Text::made(value.as_bytes(), at)))
            } else {
                let tokens = qc_lexer::lex(value.as_bytes()).tokens;
                Body::Tokens(tokens.into_iter().map(|t| (nowhere, t)).collect())
            };
            let mac = Macro {
                params: None,
                variadic: Variadic::No,
                body,
                file: nowhere,
                name_span: Span::new(0, 0),
                evil: false,
                spelled: Some(value.as_str().into()),
            };
            self.macros.insert_module(name, Rc::new(mac));
        }
        self.macros_changed();
    }

    /// Fixes the module's names `fixed` (PRJ-5.19): each keeps the value
    /// [`Self::with_defines`] gives it, or stays undefined when that gives none, and no
    /// `#define`, `#append` or `#undef` of it in the module's files changes it.
    #[must_use]
    pub fn with_fixed(mut self, fixed: &[String]) -> Self {
        self.macros.fixed = fixed.iter().cloned().collect();
        self
    }

    /// Opens the module's files as `rules` says (PRJ-7.1, PRJ-7.4); as the host does by
    /// default.
    #[must_use]
    pub fn with_file_rules(mut self, rules: FileRules) -> Self {
        self.file_rules = rules;
        self
    }

    /// How a text is lexed from here: in the dialect and, under FTEQCC, with the compiler flags
    /// in force and the macros defined (FTEF-12.12).
    pub(crate) fn lexing(&self) -> Lexing<'_> {
        if !self.dialect.has_fteqcc_extensions() {
            return Lexing::plain(self.dialect);
        }
        Lexing {
            dialect: self.dialect,
            flags: self.fte.flags.lex_flags(),
            macros: Some(&self.macros),
            edits: self.macro_edits,
        }
    }

    /// Notes that a macro was defined or undefined (FTEF-12.12).
    pub(crate) fn macros_changed(&mut self) {
        self.macro_edits = self.macro_edits.wrapping_add(1);
    }

    /// Starts FTEQCC's second autoprototyping pass, `-Fautoproto` (FTE-22.3, FTE-22.4): every
    /// `#define` is forgotten, as FTEQCC's `QCC_SetDefaultProperties` makes a new macro table
    /// between the passes, and the frame macros of the first pass are kept, since nothing
    /// between the passes clears them. In an FTEQCC dialect it also clears the include
    /// directories but the module's, the `#pragma once` marks and F303's setting
    /// (`QCC_PR_CloseProcessor`), keeping the count of open sides, and under FTEQCC, not GMQCC,
    /// defines `FTEQCC` and `__FTEQCC__` again (FTEF-14.48, FTEF-14.49, PRJ-5.15). The module's
    /// defines are defined again in every dialect (PRJ-5.4).
    /// The files are then preprocessed again in order.
    pub fn restart(&mut self) {
        self.macros.clear();
        self.macros_changed();
        if self.dialect.has_fteqcc_extensions() {
            self.fte_default_properties();
        }
        self.define_module_names();
    }

    /// `qcc_targetformat` as the files read so far leave it: the command line's, then each
    /// `#pragma TARGET`'s (FTEF-20.4), which `QCC_PR_FinishCompilation` reads once every file is
    /// compiled (FTEF-22.5).
    #[must_use]
    pub const fn target(&self) -> TargetFormat {
        self.fte.target
    }

    /// Sets the dialect this preprocessor accepts (PRJ-2.17). In an FTEQCC dialect the
    /// FTEQCC `#pragma` directive (FTE-16) is accepted rather than reported as an unknown
    /// directive (QC-9.9), and under FTEQCC, not GMQCC, `FTEQCC` and `__FTEQCC__` are defined
    /// (FTEF-14.48, PRJ-5.15). Vanilla is the default.
    #[must_use]
    pub fn with_dialect(mut self, dialect: Dialect) -> Self {
        self.dialect = dialect;
        if dialect.has_fteqcc_extensions() {
            self.fte_default_properties();
        }
        self
    }

    /// Gives FTEQCC's command line, whose `-W`, `-F` and `-K` options set the warnings and the
    /// compiler flags (FTEF-14.72), after the dialect: they hold from the first file, and are
    /// read again each time `QCC_SetDefaultProperties` resets the settings. Under the vanilla
    /// dialect they change nothing.
    #[must_use]
    pub fn with_command_line(mut self, command_line: CommandLine) -> Self {
        self.command_line = command_line;
        if self.dialect.has_fteqcc_extensions() {
            self.fte.warnings = self.command_line.warnings(WarningSettings::default());
            self.fte.flags = self.command_line.flags(self.fte.flags);
            // FTEF-14.73: `pHash_Get = &Hash_GetInsensitive;` searches the macro table in any case.
            self.macros
                .set_any_case(self.fte.flags.is_on(FteFlag::Caseinsensitive));
            // FTEF-21.4: `QCC_PR_BeginCompilation` calls `QCC_PrioritiseOpcodes` once the
            // command line is read.
            self.fte.flags.prioritise();
            self.fte.target = self.command_line.target();
            self.fte.opcodes = self.command_line.opcode_target();
            self.fte.frame_rate = self.command_line.frame_rate();
        }
        self
    }

    /// Gives the module's include directories, FTEQCC's `-I` options (PRJ-5.2). In an FTEQCC
    /// dialect they are the first include directories, before any `#pragma includedir` one,
    /// and are given again before the second autoprototyping pass (FTEF-14.49); in the vanilla
    /// dialect an `#include` not found beside the file holding it is looked for in them, in
    /// order (QC-9.20).
    #[must_use]
    pub fn with_include_dirs(mut self, dirs: &[PathBuf]) -> Self {
        self.include_dirs = dirs.to_vec();
        self.command_line_dirs = dirs
            .iter()
            .map(|dir| dir.as_os_str().as_encoded_bytes().to_vec())
            .collect();
        if self.dialect.has_fteqcc_extensions() {
            // FTEF-14.91: FTEQCC prints a `-I` option's warning against no file, "cmdline".
            for dir in &self.command_line_dirs {
                let _ = self.fte.add_include_dir(dir);
            }
        }
        self
    }

    /// Gives the directory the name of an `#include`d file is opened in, FTEQCC's working
    /// directory (PRJ-6.8): FTEQCC opens a name with `fopen(fname, "rb")` (`QCC_FileSize`,
    /// `qcctui.c`), so a relative name is the file of that name in the directory it runs in, `\`
    /// a separator only where the host's is. The name `__FILE__` writes is still the name as
    /// joined (FTEF-14.74). Empty by default, so a name is opened as it is.
    #[must_use]
    pub fn with_working_dir(mut self, dir: &Path) -> Self {
        self.working_dir = dir.to_path_buf();
        self
    }

    /// The path of the file named `name`: in the working directory, normalized
    /// ([`Self::with_working_dir`], FTEF-14.75).
    pub(crate) fn open_path(&self, name: &Path) -> PathBuf {
        normalize(&self.working_dir.join(name))
    }

    /// Every file read so far.
    #[must_use]
    pub const fn sources(&self) -> &SourceMap {
        &self.sources
    }

    /// The macros the files defined that are defined now (FTEF-21.41).
    #[must_use]
    pub fn defined_macros(&self) -> Vec<DefinedMacro> {
        self.macros.defined()
    }

    /// Every expansion made so far, indexed by [`ExpansionId`]; the tests read it.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn expansions(&self) -> &[Expansion] {
        &self.expansions
    }

    /// Whether `name` is a defined macro now.
    #[must_use]
    pub fn is_defined(&self, name: &str) -> bool {
        self.macros.contains_key(name)
    }

    /// Where a token stands in the file being compiled: its own span for an ordinary token,
    /// the outermost macro use for a token produced by expansion (QC-9.7).
    #[must_use]
    pub fn origin(&self, token: &PpToken) -> FileSpan {
        let mut span = token.span;
        let mut next = token.expansion;
        while let Some(id) = next.map(ExpansionId::index) {
            let Some(expansion) = self.expansions.get(id) else {
                break;
            };
            span = expansion.use_span;
            next = expansion.parent;
        }
        span
    }

    /// Preprocesses one source file of `progs.src`, after the ones before it (QC-23.3).
    ///
    /// Implements QC-9 and the frame macro rules of QC-8: the frame list starts empty for
    /// each call (QC-8.3), macros carry over (QC-9.8). In an FTEQCC dialect the frame macros
    /// carry over too (FTE-22.4).
    ///
    /// # Errors
    ///
    /// The loader's error when the file itself cannot be read; a project reports that as
    /// QCD-5.2. Every other problem is a diagnostic in the output.
    ///
    /// Under FTEQCC the file's name, which `__FILE__` writes (FTEF-14.74), is `path` as given,
    /// so a caller gives it as `progs.src` wrote it.
    pub fn preprocess_file(&mut self, path: &Path) -> io::Result<FileOutput> {
        let name = path.as_os_str().as_encoded_bytes().to_vec();
        self.preprocess(path, name, FileStart::Compiled)
    }

    /// [`Self::preprocess_file`] of the file at `path` named `name`, the name FTEQCC gives it,
    /// which `__FILE__` writes and an `#include` is joined to (FTEF-14.74, FTEF-14.75).
    ///
    /// # Errors
    ///
    /// The loader's error when the file itself cannot be read, as [`Self::preprocess_file`].
    pub fn preprocess_file_named(&mut self, path: &Path, name: &[u8]) -> io::Result<FileOutput> {
        self.preprocess(path, name.to_vec(), FileStart::Compiled)
    }

    /// Preprocesses a module's source in source form, the `progs.src` that is itself QuakeC
    /// (PRJ-4.4), as [`Self::preprocess_file`] does, but in an FTEQCC dialect with a first line
    /// that starts with `#!` passed over, as FTEQCC's `QCC_main` passes over it (PRJ-4.10).
    ///
    /// # Errors
    ///
    /// The loader's error when the file itself cannot be read, as [`Self::preprocess_file`].
    pub fn preprocess_source(&mut self, path: &Path) -> io::Result<FileOutput> {
        let name = path.as_os_str().as_encoded_bytes().to_vec();
        self.preprocess(path, name, FileStart::Source)
    }

    /// [`Self::preprocess_source`] of the source at `path` named `name`, as
    /// [`Self::preprocess_file_named`] names a file.
    ///
    /// # Errors
    ///
    /// The loader's error when the file itself cannot be read, as [`Self::preprocess_file`].
    pub fn preprocess_source_named(&mut self, path: &Path, name: &[u8]) -> io::Result<FileOutput> {
        self.preprocess(path, name.to_vec(), FileStart::Source)
    }
}
