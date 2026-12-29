// SPDX-License-Identifier: GPL-3.0-or-later

//! The analysis host: a project's modules, each in its own semantic database, and the text of
//! the files an editor has open.
//!
//! rust-analyzer's `AnalysisHost` holds one salsa database for a whole workspace. A QuakeC
//! project is a set of modules (`progs.src` and `csprogs.src`, PRJ-2.4), each compiled on its
//! own in its own order (QC-23.3), and a file such as a shared `defs.qc` may be compiled by
//! several. So the host keeps one [`Db`] per module, keyed by the module's file graph, and a
//! file is in every module whose graph lists it. An open file's text replaces the text on disk
//! in every module that compiles it; a file no module compiles is analysed as a module of its
//! own, so a scratch file still gets answers.

mod build;
mod facts;
mod module;
mod open;
pub(crate) mod overlay;

pub use build::{GameSource, ModuleBuild};
pub use facts::ModFiles;
use facts::ProjectFacts;
pub(crate) use module::{ModuleData, ModuleState};
use overlay::OverlayLoader;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use qc_progs::Game;
use qc_project::{Dialect, Loader, ProjectError, Target, normalize};
use qc_sema::FileId;

use crate::guess::guess_dialect;

/// What the editor or the user says about the project where its files say nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    /// The dialect a project with no `quakec.toml` is read in, vanilla otherwise as
    /// `qc_project::open` gives it, and an open file no module compiles; a project file's
    /// dialect, vanilla when it names none, wins (PRJ-2.17).
    pub dialect: Option<Dialect>,
    /// The engine a project with no `quakec.toml` targets, and an open file no module
    /// compiles: the engine whose builtin table the hover and `W0311` read; a project file's
    /// target wins (PRJ-2.9).
    pub target: Option<Target>,
    /// Whether modules resolve with FTEQCC's autoprototyping, `-Fautoproto` (FTE-22.3), which
    /// a project file cannot say.
    pub autoproto: bool,
    /// The compiler options every module is built with after its own (PRJ-2.18), as
    /// `quakec-ide build` gives them.
    pub options: Vec<String>,
}

/// Why [`AnalysisHost::stating_games`] wrote nothing.
#[derive(Debug)]
pub enum StateGamesError {
    /// No project is open.
    NoProject,
    /// The project no longer opens.
    Project(ProjectError),
    /// A module it does not have, or a project file that does not declare its modules.
    Games(qc_project::StatingError),
}

impl std::fmt::Display for StateGamesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoProject => f.write_str("no project is open"),
            Self::Project(error) => error.fmt(f),
            Self::Games(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for StateGamesError {}

/// The analysis host. Open a project with [`AnalysisHost::open`], give it the text of the files
/// an editor has open with [`AnalysisHost::set_overlay`], and ask it questions; each feature is
/// a method in its own module of this crate.
#[derive(Debug)]
pub struct AnalysisHost<L> {
    /// Reads files that are not open.
    loader: L,
    /// What the editor says over the project.
    config: Config,
    /// The project directory, once opened.
    root: Option<PathBuf>,
    /// The project's modules, then a module for each open file no module compiles.
    pub(crate) modules: Vec<ModuleState>,
    /// The text of each open file, by normalized path.
    overlays: HashMap<PathBuf, Vec<u8>>,
    /// What the open project's file says; its default with no project.
    facts: ProjectFacts,
    /// The dialect guessed for the project directory with no `quakec.toml` last opened, and
    /// that directory (PRJ-1.8): guessed once when it opens, not again as it is edited.
    guess: Option<(PathBuf, Dialect)>,
}

impl<L: Loader> AnalysisHost<L> {
    /// A host with no project, reading files through `loader`.
    pub fn new(loader: L, config: Config) -> Self {
        Self {
            loader,
            config,
            root: None,
            modules: Vec::new(),
            overlays: HashMap::new(),
            facts: ProjectFacts::default(),
            guess: None,
        }
    }

    /// Replaces what the editor says over the project; it takes effect when the project is
    /// next opened or read again.
    pub fn set_config(&mut self, config: Config) {
        self.config = config;
    }

    /// The open project's file with each module named in `games` stating its game (PRJ-2.23):
    /// where it is, and its new text, the editor's text with the `game` keys set, and with
    /// `dialect` the project's dialect (PRJ-1.8); for a bare project, a new `quakec.toml` beside
    /// its `progs.src`.
    ///
    /// # Errors
    ///
    /// [`StateGamesError::NoProject`] with no project, [`StateGamesError::Project`] when it no
    /// longer opens, and [`StateGamesError::Games`] as [`Project::stating_games`].
    pub fn stating_games(
        &mut self,
        games: &[(String, Game)],
        dialect: Option<Dialect>,
    ) -> Result<(PathBuf, String), StateGamesError> {
        let (project, text) = self
            .read_project()
            .map_err(StateGamesError::Project)?
            .ok_or(StateGamesError::NoProject)?;
        let path = project
            .manifest
            .clone()
            .unwrap_or_else(|| project.root.join(qc_project::PRJ_MANIFEST));
        let text = String::from_utf8_lossy(&text);
        let current = project.manifest.is_some().then_some(text.as_ref());
        let written = project
            .stating_games(current, games, dialect)
            .map_err(StateGamesError::Games)?;
        Ok((path, written))
    }

    /// The dialect guessed for the open project (PRJ-1.8), which it is read in: `None` when it
    /// has a `quakec.toml`, which says its dialect, or the editor gives one.
    #[must_use]
    pub fn guessed_dialect(&self) -> Option<Dialect> {
        let (Some(root), Some((at, dialect)), None, None) = (
            &self.root,
            &self.guess,
            self.config.dialect,
            &self.facts.mod_files.manifest,
        ) else {
            return None;
        };
        (root == at).then_some(*dialect)
    }

    /// The dialect the open project's module called `name` seems written in when it is not the
    /// vanilla dialect it is read in (PRJ-1.9): FTEQCC's when its files have fewer errors read
    /// in it; `None` otherwise, for a module read in another dialect and with no such module.
    pub fn needed_dialect(&mut self, name: &str) -> Option<Dialect> {
        let (project, _) = self.read_project().ok()??;
        let module = project.modules.iter().find(|module| module.name == name)?;
        if module.dialect != Dialect::Vanilla {
            return None;
        }
        let mut loader = OverlayLoader {
            overlays: &self.overlays,
            inner: &mut self.loader,
        };
        Some(guess_dialect(&mut loader, module)).filter(|dialect| *dialect != Dialect::Vanilla)
    }

    /// Every file some module reads, once each, in module and then graph order.
    #[must_use]
    pub fn files(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        for module in &self.modules {
            for path in &module.files {
                if !out.contains(path) {
                    out.push(path.clone());
                }
            }
        }
        out
    }

    /// The modules that read `path`, each with the file's id there; every module's data is
    /// computed.
    pub(crate) fn modules_of(&mut self, path: &Path) -> Vec<(usize, FileId)> {
        let path = normalize(path);
        let mut out = Vec::new();
        for (index, module) in self.modules.iter_mut().enumerate() {
            if let Some(file) = module.file_id(&path) {
                module.ensure();
                out.push((index, file));
            }
        }
        out
    }

    /// Computes every module's data.
    pub(crate) fn ensure_all(&mut self) {
        for module in &mut self.modules {
            module.ensure();
        }
    }

    /// Module `index` and its data, once computed.
    pub(crate) fn module(&self, index: usize) -> Option<(&ModuleState, &ModuleData)> {
        let module = self.modules.get(index)?;
        Some((module, module.data()?))
    }
}
