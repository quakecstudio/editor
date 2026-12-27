// SPDX-License-Identifier: GPL-3.0-or-later

//! QuakeC projects.
//!
//! A project is a set of modules (server, client and menu QuakeC), each a separate program
//! with its own `progs.src`, dialect, target engine and output path. A project is declared in
//! `quakec.toml`, or opened bare from a directory or a `progs.src` (PRJ-1, PRJ-2). Each
//! module's file graph is the ordered list of files it compiles (PRJ-6), read from its
//! `progs.src` in id's list form or FTEQCC's source form (PRJ-4) by following the
//! directives that decide which files are read (PRJ-5).
//!
//! Written from `docs/spec/project-file.md` and QC-23 of `docs/spec/language.md`, not ported.

mod graph;
mod manifest;
mod options;
mod stating;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use graph::PRJ_MAX_DEPTH;
pub use graph::{
    Define, Diagnostic, FileGraph, Form, GraphFile, GraphIndex, MissingSource, ModuleRules,
    PRJ_MAX_FILES, Via, build_graph,
};
pub use manifest::{Action, ActionFault, Binding, Impulse, ManifestError, Task, tasks};
use options::{CompilerOptions, OptionError};
pub use qc_lexer::Code;
use qc_preproc::GmqccConfig;
pub use qc_preproc::{FileRules, FsLoader, Loader, MemoryLoader, normalize};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
pub use stating::StatingError;

use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use qc_progs::Game;

/// The project file's name (PRJ-1.1).
pub const PRJ_MANIFEST: &str = "quakec.toml";
/// The extension of Hexen II's QuakeC, HexenC, whose files make a module Hexen II's (PRJ-3.15).
const HEXEN_C: &str = "hc";
/// The server QuakeC output file's name (PRJ-3.7).
pub(crate) const PRJ_SSQC_OUTPUT: &str = "progs.dat";
/// The client QuakeC output file's name (PRJ-3.7).
pub(crate) const PRJ_CSQC_OUTPUT: &str = "csprogs.dat";
/// The menu QuakeC output file's name (PRJ-3.7).
pub(crate) const PRJ_MENUQC_OUTPUT: &str = "menu.dat";
/// The directory, in the project, that build output goes in (PRJ-3.7, ADR-0008).
pub(crate) const PRJ_BUILD_DIR: &str = "build";

/// The QuakeC dialect a module is written in (PRJ-2.17).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Dialect {
    /// id's QuakeC, as id's `qcc` accepts it.
    Vanilla,
    /// FTEQCC's QuakeC.
    Fteqcc,
    /// GMQCC's QuakeC.
    Gmqcc,
    /// PreQCC, which Team Fortress 2.5 and 2.82 are built with: FTEQCC's QuakeC as `-std=preqcc`
    /// reads it, from a `PREPROGS.SRC` (PRJ-2.17).
    Preqcc,
}

impl Dialect {
    /// Every dialect, in the order the editor offers them.
    pub const ALL: [Self; 4] = [Self::Vanilla, Self::Fteqcc, Self::Gmqcc, Self::Preqcc];

    /// What the editor calls it.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Vanilla => "id's QuakeC",
            Self::Fteqcc => "FTEQCC",
            Self::Gmqcc => "GMQCC",
            Self::Preqcc => "PreQCC",
        }
    }

    /// The dialect as `quakec.toml` writes it (PRJ-2.17).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Vanilla => "vanilla",
            Self::Fteqcc => "fteqcc",
            Self::Gmqcc => "gmqcc",
            Self::Preqcc => "preqcc",
        }
    }

    /// How a module of the dialect opens and reads its files: as DOS did for PreQCC, as the
    /// host does for the others (PRJ-7.1, PRJ-7.4).
    #[must_use]
    pub const fn file_rules(self) -> FileRules {
        match self {
            Self::Preqcc => FileRules::Dos,
            Self::Vanilla | Self::Fteqcc | Self::Gmqcc => FileRules::Host,
        }
    }
}

impl From<qc_lexer::Dialect> for Dialect {
    /// The project dialect that is read in this lexer dialect: PreQCC, which is read as
    /// FTEQCC's, is never one.
    fn from(dialect: qc_lexer::Dialect) -> Self {
        match dialect {
            qc_lexer::Dialect::Vanilla => Self::Vanilla,
            qc_lexer::Dialect::Fteqcc => Self::Fteqcc,
            qc_lexer::Dialect::Gmqcc => Self::Gmqcc,
        }
    }
}

impl From<Dialect> for qc_lexer::Dialect {
    /// The lexer and parser dialect this project dialect selects. The names match one for
    /// one; the two types are separate only so this crate can deserialise it from a project
    /// file without the lexer depending on `serde`.
    fn from(dialect: Dialect) -> Self {
        match dialect {
            Dialect::Vanilla => Self::Vanilla,
            Dialect::Fteqcc | Dialect::Preqcc => Self::Fteqcc,
            Dialect::Gmqcc => Self::Gmqcc,
        }
    }
}

/// The engine a module is built for (PRJ-2.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    /// id's engine, which the preview host follows.
    Quake,
    /// QuakeSpasm, written `quakespasm`.
    QuakeSpasm,
    /// Ironwail.
    Ironwail,
    /// vkQuake, written `vkquake`.
    VkQuake,
    /// The 2021 KEX rerelease engine, a compile target only (ENG-8).
    Rerelease,
    /// FTE.
    Fte,
    /// `DarkPlaces`.
    Dp,
}

impl Target {
    /// Every target, in the order PRJ-2.9 lists them.
    pub const ALL: [Self; 7] = [
        Self::Quake,
        Self::QuakeSpasm,
        Self::Ironwail,
        Self::VkQuake,
        Self::Rerelease,
        Self::Fte,
        Self::Dp,
    ];
}

/// What a module is (PRJ-3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum ModuleKind {
    /// Server QuakeC.
    Ssqc,
    /// Client QuakeC.
    Csqc,
    /// Menu QuakeC.
    Menuqc,
}

impl ModuleKind {
    /// The kind as `quakec.toml` writes it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ssqc => "ssqc",
            Self::Csqc => "csqc",
            Self::Menuqc => "menuqc",
        }
    }

    /// The output file name of this kind in `game` (PRJ-3.7): server QuakeC's the first
    /// program file the game's server tries (QW-1.1).
    #[must_use]
    pub(crate) fn output_file(self, game: Game) -> &'static str {
        match self {
            Self::Ssqc => game
                .progs_files()
                .first()
                .copied()
                .unwrap_or(PRJ_SSQC_OUTPUT),
            Self::Csqc => PRJ_CSQC_OUTPUT,
            Self::Menuqc => PRJ_MENUQC_OUTPUT,
        }
    }

    /// The kind a bare project gives a module that declares `output` (PRJ-3.3).
    #[must_use]
    pub(crate) fn from_declared_output(output: Option<&Path>) -> Self {
        let name = output
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().to_ascii_lowercase());
        match name.as_deref() {
            Some(PRJ_CSQC_OUTPUT) => Self::Csqc,
            Some(PRJ_MENUQC_OUTPUT) => Self::Menuqc,
            _ => Self::Ssqc,
        }
    }
}

/// One program of a project (PRJ-3.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    /// Its name, unique in the project (PRJ-2.4, PRJ-1.4).
    pub name: String,
    /// What it is.
    pub kind: ModuleKind,
    /// Its `progs.src` or root source file.
    pub src: PathBuf,
    /// Its dialect.
    pub dialect: Dialect,
    /// Its target engine.
    pub target: Target,
    /// Where the IDE writes it (PRJ-3.7).
    pub output: PathBuf,
    /// The game `quakec.toml` names for it (PRJ-2.21); none when it names none, and in a bare
    /// project.
    pub game: Option<Game>,
    /// Macros defined before its first file.
    pub defines: Vec<Define>,
    /// Directories searched for included files, after the including file's own.
    pub include_dirs: Vec<PathBuf>,
    /// Names whose value only [`Self::defines`] sets, which no `#define` or `#undef` in its
    /// files changes (PRJ-5.19).
    pub fixed: Vec<String>,
    /// The compiler's command line options it is built with, after those `-D` and `-I` gave to
    /// [`Self::defines`] and [`Self::include_dirs`] (PRJ-2.18).
    pub options: Vec<String>,
    /// The files it compiles, in order.
    pub graph: FileGraph,
    /// Under GMQCC, each settings file it looks for or reads (PRJ-2.19): editing one changes
    /// its options.
    pub settings_files: Vec<PathBuf>,
}

impl Module {
    /// The game it is stated to be for (PRJ-3.15): its own `game` (PRJ-2.21); else `project`,
    /// the project's `game` (PRJ-2.24); else what its own files say.
    #[must_use]
    pub fn stated_game(&self, project: Option<Game>) -> Option<Game> {
        self.game.or(project).or_else(|| self.files_game())
    }

    /// The game its own files say it is for (PRJ-3.15): QuakeWorld when its output, or the output
    /// its `progs.src` declares, is the file QuakeWorld's server loads, `qwprogs.dat` (QW-1.1);
    /// else Hexen II when it compiles HexenC, files named `.hc` (H2-1); `None` when neither says,
    /// which leaves its built program's header to say.
    fn files_game(&self) -> Option<Game> {
        let quake_world = Game::QuakeWorld.progs_files().first();
        let named_quake_world = |path: &Path| {
            path.file_name()
                .zip(quake_world)
                .is_some_and(|(name, first)| name.eq_ignore_ascii_case(first))
        };
        if named_quake_world(&self.output)
            || self
                .graph
                .declared_output
                .as_deref()
                .is_some_and(named_quake_world)
        {
            return Some(Game::QuakeWorld);
        }
        let hexen_c = self.graph.files.iter().any(|file| {
            file.path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case(HEXEN_C))
        });
        hexen_c.then_some(Game::Hexen2)
    }

    /// GMQ-35, PRJ-2.19: under GMQCC, the settings file GMQCC reads in its source's directory,
    /// where it runs, after its command line: each setting an option after the module's own, and
    /// GMQCC's message of the file a warning at its line.
    fn read_gmqcc_config<L: Loader>(&mut self, loader: &mut L) {
        if self.dialect != Dialect::Gmqcc {
            return;
        }
        let dir = self
            .src
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .to_path_buf();
        let mut looked = Vec::new();
        let found = GmqccConfig::file_of(&self.options)
            .into_iter()
            .find_map(|name| {
                let path = normalize(&dir.join(&name));
                let text = loader.load(&path);
                looked.push(path);
                Some((name, text.ok()?))
            });
        let Some((name, text)) = found else {
            self.settings_files = looked;
            return;
        };
        let mut open = |file: &str| {
            let path = normalize(&dir.join(file));
            let text = loader.load(&path).ok();
            looked.push(path);
            text
        };
        let config = GmqccConfig::read(&name, &text, &mut open);
        self.settings_files = looked;
        self.options.extend(config.options);
        if let Some(message) = config.message {
            self.graph.diagnostics.push(Diagnostic {
                code: Code::W0403,
                message: message.text,
                file: normalize(&dir.join(message.file)),
                line: u32::try_from(message.line).unwrap_or(u32::MAX),
            });
        }
    }
}

/// An opened project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    /// The project directory.
    pub root: PathBuf,
    /// Its `quakec.toml`, or `None` for a bare project.
    pub manifest: Option<PathBuf>,
    /// Its name.
    pub name: String,
    /// The single directory name its build output goes in (PRJ-2.3, ADR-0008).
    pub mod_name: String,
    /// The add-on of the game the mod is built on, a directory of the install beside `id1`
    /// (PRJ-2.13); none for a mod built on the game alone.
    pub base: Option<String>,
    /// The project's dialect; a module may override it.
    pub dialect: Dialect,
    /// The project's target engine; a module may override it.
    pub target: Target,
    /// Its modules, in the order declared or found.
    pub modules: Vec<Module>,
    /// Its tasks, in the order declared (PRJ-2.10); none for a bare project.
    pub tasks: Vec<Task>,
    /// The mod's name in the engines' Mods menu, written to `descript.ion` (PRJ-2.15); none
    /// when `quakec.toml` gives none, and for a bare project.
    pub title: Option<String>,
    /// The mod's actions for the engines' key setup menu, in the order declared, written to
    /// `bindlist.lst` (PRJ-2.16); none for a bare project.
    pub actions: Vec<Action>,
    /// The game `quakec.toml` names (PRJ-2.24); none when it names none, and for a bare
    /// project.
    pub game: Option<Game>,
    /// The module played when none is chosen (PRJ-2.22); none when `quakec.toml` names none,
    /// and for a bare project.
    pub default_module: Option<String>,
}

impl Project {
    /// Puts each module whose output `quakec.toml` does not give at its default path, the
    /// file name of its kind in its own game as the project and its files state it (PRJ-3.7,
    /// PRJ-3.15): `defaulted` says, module by module, which ones.
    fn place_default_outputs(&mut self, defaulted: &[bool]) {
        for (module, _) in self
            .modules
            .iter_mut()
            .zip(defaulted)
            .filter(|(_, defaulted)| **defaulted)
        {
            let game = module.stated_game(self.game).unwrap_or_default();
            module.output = default_output(&self.root, &self.mod_name, module.kind, game);
        }
    }
}

/// Why a project did not open.
#[derive(Debug)]
pub enum ProjectError {
    /// A file could not be read.
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// `quakec.toml` is not valid (PRJ-2.1).
    Manifest {
        /// The file.
        path: PathBuf,
        /// What is wrong.
        error: ManifestError,
    },
    /// A directory with neither `quakec.toml` nor `progs.src` (PRJ-1.2).
    NoProject {
        /// The directory.
        dir: PathBuf,
    },
    /// An option given to a project with no `quakec.toml` chooses the files or the output,
    /// which its `progs.src` and the build directory give (PRJ-2.18).
    BadOption {
        /// The option.
        option: String,
    },
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Manifest { path, error } => write!(f, "{}: {error}", path.display()),
            Self::NoProject { dir } => {
                write!(f, "{}: no {PRJ_MANIFEST} and no progs.src", dir.display())
            }
            Self::BadOption { option } => write!(
                f,
                "option \"{option}\" chooses the files or the output, which progs.src and the \
                 build directory give"
            ),
        }
    }
}

impl std::error::Error for ProjectError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            Self::Manifest { error, .. } => Some(error),
            Self::NoProject { .. } | Self::BadOption { .. } => None,
        }
    }
}

/// Opens the project at `path`, a directory or a file, from the file system (PRJ-1).
///
/// # Errors
///
/// [`ProjectError`] when the project cannot be opened. Problems in the file graphs are
/// diagnostics in each module's graph, not errors.
pub fn open(path: &Path) -> Result<Project, ProjectError> {
    let path = std::path::absolute(path).map_err(|source| ProjectError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    let path = normalize(&path);
    if path.is_dir() {
        open_dir(&mut FsLoader, &path)
    } else {
        open_file(&mut FsLoader, &path)
    }
}

/// Opens the project in directory `dir` (PRJ-1.1, PRJ-1.2).
///
/// # Errors
///
/// [`ProjectError`] when `quakec.toml` cannot be read or is invalid, or when the directory has
/// neither it nor `progs.src`.
pub fn open_dir<L: Loader>(loader: &mut L, dir: &Path) -> Result<Project, ProjectError> {
    Opening::default().open_dir(loader, dir)
}

/// What the editor or `quakec-ide` says of how a project is read, beyond its directory.
#[derive(Clone, Copy, Debug)]
pub struct Opening<'a> {
    /// The compiler options each module is built with after its own (PRJ-2.18).
    pub options: &'a [String],
    /// The dialect a project with no `quakec.toml` is read in (PRJ-2.17).
    pub bare_dialect: Dialect,
}

impl Default for Opening<'_> {
    fn default() -> Self {
        Self {
            options: &[],
            bare_dialect: Dialect::Vanilla,
        }
    }
}

impl Opening<'_> {
    /// Opens the project in directory `dir` as [`open_dir`] does, as this says: each module
    /// built with its options after its own (PRJ-2.18), and a bare project read in its dialect.
    ///
    /// # Errors
    ///
    /// As [`open_dir`]; [`ManifestError::BadOption`], or for a bare project
    /// [`ProjectError::BadOption`], for an option that chooses the files or the output.
    pub fn open_dir<L: Loader>(&self, loader: &mut L, dir: &Path) -> Result<Project, ProjectError> {
        let opening = self;
        let manifest = dir.join(PRJ_MANIFEST);
        match loader.load(&manifest) {
            Ok(bytes) => from_manifest(loader, dir, &manifest, &bytes, opening.options),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                let given = CompilerOptions::read(opening.bare_dialect, opening.options).map_err(
                    |OptionError::ChoosesFiles(option)| ProjectError::BadOption { option },
                )?;
                let progs = given.source(&dir.join("progs.src"));
                if let Err(err) = loader.load(&progs) {
                    return Err(if err.kind() == io::ErrorKind::NotFound {
                        ProjectError::NoProject {
                            dir: dir.to_path_buf(),
                        }
                    } else {
                        ProjectError::Read {
                            path: progs,
                            source: err,
                        }
                    });
                }
                let mut sources = vec![progs];
                let csprogs = dir.join("csprogs.src");
                if loader.load(&csprogs).is_ok() {
                    sources.push(csprogs);
                }
                Ok(bare(loader, dir, &sources, (opening, &given)))
            }
            Err(source) => Err(ProjectError::Read {
                path: manifest,
                source,
            }),
        }
    }
}

/// The project directory a file belongs to (PRJ-1.6): the nearest directory holding
/// `quakec.toml` or `progs.src`, from the file's own up to the root; `None` when there is none.
pub fn enclosing<L: Loader>(loader: &mut L, file: &Path) -> Option<PathBuf> {
    file.ancestors().skip(1).find_map(|dir| {
        let is_project = [PRJ_MANIFEST, "progs.src"]
            .iter()
            .any(|name| loader.load(&dir.join(name)).is_ok());
        is_project.then(|| dir.to_path_buf())
    })
}

/// Opens the project of file `file`: a `quakec.toml`, or any other file as a bare project
/// (PRJ-1.1, PRJ-1.3).
///
/// # Errors
///
/// [`ProjectError`] when `file` is a `quakec.toml` that cannot be read or is invalid. Any
/// other file opens, and a source that cannot be read is a diagnostic (PRJ-4.5).
pub fn open_file<L: Loader>(loader: &mut L, file: &Path) -> Result<Project, ProjectError> {
    let dir = file.parent().map_or_default(Path::to_path_buf);
    if file.file_name().is_some_and(|n| n == PRJ_MANIFEST) {
        let bytes = loader.load(file).map_err(|source| ProjectError::Read {
            path: file.to_path_buf(),
            source,
        })?;
        return from_manifest(loader, &dir, file, &bytes, &[]);
    }
    let opening = Opening::default();
    let given = CompilerOptions::default();
    Ok(bare(
        loader,
        &dir,
        &[file.to_path_buf()],
        (&opening, &given),
    ))
}

/// The directory's own name, if it has one.
fn dir_name(dir: &Path) -> Option<String> {
    dir.file_name().map(|n| n.to_string_lossy().into_owned())
}

/// The mod name of a project directory with no `mod` given (PRJ-1.4).
fn default_mod_name(dir: &Path) -> String {
    dir_name(dir)
        .filter(|n| manifest::valid_mod_name(n))
        .unwrap_or_else(|| "mod".to_owned())
}

fn from_manifest<L: Loader>(
    loader: &mut L,
    root: &Path,
    path: &Path,
    bytes: &[u8],
    extra_options: &[String],
) -> Result<Project, ProjectError> {
    let text = String::from_utf8_lossy(bytes);
    let manifest::Parsed {
        project,
        modules,
        tasks,
        actions,
    } = manifest::parse(&text).map_err(|error| ProjectError::Manifest {
        path: path.to_path_buf(),
        error,
    })?;
    let mod_name = project.mod_name.unwrap_or_else(|| default_mod_name(root));
    // PRJ-2.13: the base is not the mod's own directory, whether named or the default.
    if let Some(base) = &project.base
        && !manifest::valid_base(base, Some(&mod_name))
    {
        return Err(ProjectError::Manifest {
            path: path.to_path_buf(),
            error: ManifestError::BadBase(base.clone()),
        });
    }
    let dialect = project.dialect.unwrap_or(Dialect::Vanilla);
    let target = project.target.unwrap_or(Target::Quake);
    let mut out = Vec::new();
    let mut defaulted = Vec::new();
    for module in modules {
        defaulted.push(module.output.is_none());
        let module_dialect = module.dialect.unwrap_or(dialect);
        let mut options = module.options;
        options.extend_from_slice(extra_options);
        let given = CompilerOptions::read(module_dialect, &options).map_err(
            |OptionError::ChoosesFiles(option)| ProjectError::Manifest {
                path: path.to_path_buf(),
                error: ManifestError::BadOption {
                    module: module.name.clone(),
                    option,
                },
            },
        )?;
        let src = given.source(&normalize(&root.join(&module.src)));
        let mut include_dirs: Vec<PathBuf> = module
            .include_dirs
            .iter()
            .map(|d| normalize(&root.join(d)))
            .collect();
        // PRJ-2.18: FTEQCC runs in the source's directory, so an `-I` is under it.
        let src_dir = src.parent().unwrap_or_else(|| Path::new(""));
        include_dirs.extend(
            given
                .include_dirs
                .iter()
                .map(|d| normalize(&src_dir.join(d))),
        );
        let mut defines = module.defines;
        defines.extend(given.defines);
        let output = module.output.map_or_else(
            || default_output(root, &mod_name, module.kind, Game::default()),
            |o| normalize(&root.join(o)),
        );
        let mut graph = build_graph(
            loader,
            &src,
            &defines,
            &include_dirs,
            module_dialect.into(),
            ModuleRules {
                files: module_dialect.file_rules(),
                fixed: &module.fixed,
                missing: given.missing,
            },
        );
        // PRJ-2.12: a module whose source cannot be read is the manifest's problem, named by
        // the module that declares it.
        for d in &mut graph.diagnostics {
            if d.code == Code::E0402 && d.line == 0 && d.file == src {
                d.file = path.to_path_buf();
                d.message = format!("module {}: {}", module.name, d.message);
            }
        }
        out.push(Module {
            name: module.name,
            kind: module.kind,
            src,
            dialect: module_dialect,
            target: module.target.unwrap_or(target),
            output,
            game: module.game,
            defines,
            include_dirs,
            fixed: module.fixed,
            options,
            graph,
            settings_files: Vec::new(),
        });
        if let Some(module) = out.last_mut() {
            module.read_gmqcc_config(loader);
        }
    }
    let mut opened = Project {
        root: root.to_path_buf(),
        manifest: Some(path.to_path_buf()),
        name: project
            .name
            .or_else(|| dir_name(root))
            .unwrap_or_else(|| "project".to_owned()),
        mod_name,
        base: project.base,
        dialect,
        target,
        modules: out,
        tasks,
        title: project.title,
        actions,
        game: project.game,
        default_module: project.default_module,
    };
    opened.place_default_outputs(&defaulted);
    Ok(opened)
}

/// `build/<mod>/<file of the kind in game>` in the project (PRJ-3.7).
fn default_output(root: &Path, mod_name: &str, kind: ModuleKind, game: Game) -> PathBuf {
    root.join(PRJ_BUILD_DIR)
        .join(mod_name)
        .join(kind.output_file(game))
}

/// A bare project's name for the module whose source is `src` (PRJ-1.4).
fn bare_module_name(root: &Path, src: &Path) -> String {
    let relative = src.strip_prefix(root).unwrap_or(src);
    let is_src = relative
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("src"));
    let relative = if is_src {
        relative.with_extension("")
    } else {
        relative.to_path_buf()
    };
    relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// A bare project of `sources` and every source file they register (PRJ-1.2 to PRJ-1.5), each
/// module read in the opening's dialect with its options' defines and include directories
/// (PRJ-2.18).
fn bare<L: Loader>(
    loader: &mut L,
    root: &Path,
    sources: &[PathBuf],
    (opening, given): (&Opening<'_>, &CompilerOptions),
) -> Project {
    let mod_name = default_mod_name(root);
    let dialect = opening.bare_dialect;
    let mut queue: VecDeque<PathBuf> = sources.iter().map(|s| normalize(s)).collect();
    let mut seen: Vec<PathBuf> = queue.iter().cloned().collect();
    let mut modules: Vec<Module> = Vec::new();
    while let Some(src) = queue.pop_front() {
        // PRJ-2.18: FTEQCC runs in the source's directory, so an `-I` is under it.
        let src_dir = src.parent().unwrap_or_else(|| Path::new(""));
        let include_dirs: Vec<PathBuf> = given
            .include_dirs
            .iter()
            .map(|d| normalize(&src_dir.join(d)))
            .collect();
        let graph = build_graph(
            loader,
            &src,
            &given.defines,
            &include_dirs,
            dialect.into(),
            ModuleRules {
                files: dialect.file_rules(),
                fixed: &[],
                missing: given.missing,
            },
        );
        for registered in &graph.sourcefiles {
            if !seen.contains(registered) {
                seen.push(registered.clone());
                queue.push_back(registered.clone());
            }
        }
        if graph.is_program_list() {
            continue;
        }
        let kind = ModuleKind::from_declared_output(graph.declared_output.as_deref());
        let mut name = bare_module_name(root, &src);
        if modules.iter().any(|m| m.name == name) {
            name = src.to_string_lossy().into_owned();
        }
        modules.push(Module {
            name,
            kind,
            output: default_output(root, &mod_name, kind, Game::default()),
            game: None,
            src,
            dialect,
            target: Target::Quake,
            defines: given.defines.clone(),
            include_dirs,
            fixed: Vec::new(),
            options: opening.options.to_vec(),
            graph,
            settings_files: Vec::new(),
        });
        if let Some(module) = modules.last_mut() {
            module.read_gmqcc_config(loader);
        }
    }
    let defaulted = vec![true; modules.len()];
    let mut opened = Project {
        root: root.to_path_buf(),
        manifest: None,
        name: dir_name(root).unwrap_or_else(|| "project".to_owned()),
        mod_name,
        base: None,
        dialect,
        target: Target::Quake,
        modules,
        tasks: Vec::new(),
        title: None,
        actions: Vec::new(),
        game: None,
        default_module: None,
    };
    opened.place_default_outputs(&defaulted);
    opened
}
