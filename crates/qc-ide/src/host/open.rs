// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading the project, and reading it again when a file that shapes it changes.

use std::path::{Path, PathBuf};

use qc_diag::Code;
use qc_progs::{Game, GameProfile};
use qc_project::{Dialect, Loader, ModuleKind, Project, ProjectError, Target, normalize};
use qc_sema::{Db, FileId, ModuleInput};

use super::AnalysisHost;
use super::build::GameSource;
use super::facts::ProjectFacts;
use super::module::{ModuleState, Origin, Output};
use super::overlay::{OverlayLoader, is_project_file, may_be_quakec};
use crate::guess::guess_bare;

/// What [`AnalysisHost::read_again`] keeps when the project no longer opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Keep {
    /// Nothing: the host has no project modules, as after a bad project file.
    Nothing,
    /// The modules as they were: an edit to a QuakeC file leaves the analysis alone.
    OnError,
}

impl<L: Loader> AnalysisHost<L> {
    /// Opens the project in directory `root` (PRJ-1.1, PRJ-1.2): its `quakec.toml`, or a bare
    /// `progs.src` and `csprogs.src`. A directory that holds neither is no error: the host then
    /// analyses each open file on its own.
    ///
    /// # Errors
    ///
    /// [`ProjectError`] when the project file cannot be read or is invalid. The host then has
    /// no project modules, and keeps the open files' text.
    pub fn open(&mut self, root: &Path) -> Result<(), ProjectError> {
        let root = normalize(root);
        // A project opened is guessed again (PRJ-1.8): its `quakec.toml` may have come or gone.
        self.guess = None;
        if self.root.as_ref() == Some(&root) {
            return self.reload();
        }
        // Another project's open files are not this one's: their text is dropped once it opens
        // (L-149), and kept when it does not.
        self.root = Some(root);
        let overlays = std::mem::take(&mut self.overlays);
        let opened = self.reload();
        if opened.is_err() {
            self.overlays = overlays;
        }
        opened
    }

    /// Reads the project again, as after a project file, a `progs.src` or an `#include` line
    /// changed, keeping the open files' text.
    ///
    /// # Errors
    ///
    /// As [`AnalysisHost::open`].
    ///
    /// A module whose files and settings are unchanged keeps its database, with the text of each
    /// file that is not open read again, so only what changed on disk is analysed again.
    pub fn reload(&mut self) -> Result<(), ProjectError> {
        self.read_again(Keep::Nothing)
    }

    /// Reads each server module's game again from its built program when its files name none
    /// (PRJ-3.15), as after a build wrote it; a game that changed reads the project again, so
    /// each module is checked as that game (ENGT-3.17).
    ///
    /// # Errors
    ///
    /// As [`AnalysisHost::open`], when the project is read again.
    pub fn refresh_game(&mut self) -> Result<(), ProjectError> {
        let built: Vec<(PathBuf, Game)> = self
            .modules
            .iter()
            .filter(|state| state.kind == ModuleKind::Ssqc)
            .filter_map(|state| {
                let output = state.output.as_ref()?;
                (output.game == GameSource::Built)
                    .then(|| (output.path.clone(), state.profile.game()))
            })
            .collect();
        let changed = built
            .iter()
            .any(|(path, game)| self.built_game(path).is_some_and(|built| built != *game));
        if changed {
            self.read_again(Keep::OnError)
        } else {
            Ok(())
        }
    }

    /// The game the server program at `output` was built for, from its header (PRJ-3.15); none
    /// before it is built.
    fn built_game(&mut self, output: &Path) -> Option<Game> {
        self.loader
            .load(output)
            .ok()
            .and_then(|bytes| Game::of_program(&bytes))
    }

    /// The game of each of `project`'s modules, in order, and where each came from (PRJ-3.15):
    /// the module's own `game`, else the project's, else its files' (`Module::stated_game`); else, for a
    /// server module, its built program's header; else the first server module's game, and
    /// Quake when that is none either.
    fn games_of(&mut self, project: &Project) -> Vec<(Game, GameSource)> {
        let own: Vec<(Option<Game>, GameSource)> = project
            .modules
            .iter()
            .map(|module| {
                if let Some(game) = module.game.or(project.game) {
                    return (Some(game), GameSource::Written);
                }
                match module.stated_game(None) {
                    Some(game) => (Some(game), GameSource::Files),
                    None => match module.kind {
                        ModuleKind::Ssqc => (self.built_game(&module.output), GameSource::Built),
                        ModuleKind::Csqc | ModuleKind::Menuqc => (None, GameSource::Server),
                    },
                }
            })
            .collect();
        let first = project
            .modules
            .iter()
            .zip(&own)
            .find(|(module, _)| module.kind == ModuleKind::Ssqc)
            .and_then(|(_, (game, _))| *game)
            .unwrap_or_default();
        own.into_iter()
            .map(|(game, source)| (game.unwrap_or(first), source))
            .collect()
    }

    /// The open project read from its files, the editor's text where it has some, with the
    /// project file's text it was read from (empty for a bare project); `None` with no project.
    pub(super) fn read_project(&mut self) -> Result<Option<(Project, Vec<u8>)>, ProjectError> {
        let Some(root) = self.root.clone() else {
            return Ok(None);
        };
        let mut loader = OverlayLoader {
            overlays: &self.overlays,
            inner: &mut self.loader,
        };
        let bare_dialect = match (self.config.dialect, &self.guess) {
            (Some(dialect), _) => dialect,
            (None, Some((at, dialect))) if *at == root => *dialect,
            (None, Some(_) | None) => {
                let guess = guess_bare(&mut loader, &root, &self.config.options);
                self.guess = guess.map(|guess| (root.clone(), guess));
                guess.unwrap_or(Dialect::Vanilla)
            }
        };
        let opening = qc_project::Opening {
            options: &self.config.options,
            bare_dialect,
        };
        match opening.open_dir(&mut loader, &root) {
            // The project file's text as the project was read from it, the editor's when it is
            // open, which its actions' lines count in.
            Ok(project) => {
                let text = project
                    .manifest
                    .as_ref()
                    .and_then(|manifest| loader.load(manifest).ok())
                    .unwrap_or_default();
                Ok(Some((project, text)))
            }
            Err(ProjectError::NoProject { .. }) => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// [`AnalysisHost::reload`]; with [`Keep::OnError`] a project that no longer opens leaves the
    /// modules as they were, so an edit to a QuakeC file never loses the analysis.
    pub(super) fn read_again(&mut self, keep: Keep) -> Result<(), ProjectError> {
        let opened = self.read_project();
        if keep == Keep::OnError && opened.is_err() {
            return Ok(());
        }
        let mut old = std::mem::take(&mut self.modules);
        self.facts = ProjectFacts::default();
        let result = opened.map(|opened| {
            if let Some((project, manifest_text)) = opened {
                let games = self.games_of(&project);
                self.add_project(&project, &games, &mut old);
                self.facts = ProjectFacts::of(project, manifest_text, &games);
            }
        });
        let orphans: Vec<PathBuf> = self
            .overlays
            .keys()
            .filter(|path| !self.shapes_project(path) && !self.is_compiled(path))
            .cloned()
            .collect();
        for path in orphans {
            self.add_orphan(path);
        }
        result
    }

    /// Adds a module for each of `project`'s modules, taking from `old` the state of a module
    /// that is the same.
    fn add_project(
        &mut self,
        project: &Project,
        games: &[(Game, GameSource)],
        old: &mut Vec<ModuleState>,
    ) {
        // A project file says the dialect and the target, its defaults when it names neither;
        // the editor's say them only for a project with none.
        let bare = project.manifest.is_none();
        for (module, &(game, source)) in project.modules.iter().zip(games) {
            let dialect = match self.config.dialect {
                Some(dialect) if bare => dialect,
                Some(_) | None => module.dialect,
            };
            let target = match self.config.target {
                Some(target) if bare => target,
                Some(_) | None => module.target,
            };
            let files: Vec<PathBuf> = module
                .graph
                .files
                .iter()
                .map(|f| normalize(&f.path))
                .collect();
            let input = ModuleInput::from_module(module);
            let profile = target.profile(game);
            let same = old.iter().position(|m| {
                m.origin == Origin::Project
                    && m.kind == module.kind
                    && m.profile == profile
                    && m.dialect == qc_syntax::Dialect::from(dialect)
                    && m.autoproto == self.config.autoproto
                    && m.files == files
                    && m.input == input
            });
            let mut state = match same {
                Some(at) => {
                    let mut state = old.swap_remove(at);
                    self.refresh(&mut state);
                    state
                }
                None => {
                    self.module_state(module.kind, dialect, profile, files, input, Origin::Project)
                }
            };
            state
                .graph_diagnostics
                .clone_from(&module.graph.diagnostics);
            if let Some(manifest) = &project.manifest
                && let Some(why) = target.not_played(game)
            {
                state.graph_diagnostics.push(qc_project::Diagnostic {
                    code: Code::W0404,
                    message: format!(
                        "{why}; the {} engine is used instead",
                        profile.engine().name()
                    ),
                    file: manifest.clone(),
                    line: 0,
                });
            }
            state.output = Some(Output {
                name: module.name.clone(),
                path: module.output.clone(),
                base: module.src.parent().map_or_else(PathBuf::new, normalize),
                named: dialect,
                game: source,
            });
            self.modules.push(state);
        }
    }

    /// Adds the one-file module of `path`, a file no project module compiles; nothing for a
    /// file that is no QuakeC, whose text is the editor's and no more.
    pub(super) fn add_orphan(&mut self, path: PathBuf) {
        if !may_be_quakec(&path) {
            return;
        }
        let dialect = self.config.dialect.unwrap_or(Dialect::Vanilla);
        let target = self.config.target.unwrap_or(Target::Quake);
        let input = ModuleInput {
            compiled: vec![FileId::new(0)],
            ..ModuleInput::default()
        };
        let profile = target.profile(self.facts.game);
        let state = self.module_state(
            ModuleKind::Ssqc,
            dialect,
            profile,
            vec![path],
            input,
            Origin::Unlisted,
        );
        self.modules.push(state);
    }

    /// Reads again the text of each of a kept module's files that is not open, setting only
    /// what changed.
    fn refresh(&mut self, state: &mut ModuleState) {
        for index in 0..state.files.len() {
            let file = FileId::new(index);
            let Some(path) = state.path(file).map(Path::to_path_buf) else {
                continue;
            };
            let text = match self.overlays.get(&path) {
                Some(text) => text.clone(),
                None => self.loader.load(&path).unwrap_or_default(),
            };
            if state.db.file_text(file) != text.as_slice() {
                state.set_text(file, text);
            }
        }
    }

    /// A module's state with every file's text set, from an overlay or the loader.
    fn module_state(
        &mut self,
        kind: ModuleKind,
        dialect: Dialect,
        profile: GameProfile,
        files: Vec<PathBuf>,
        input: ModuleInput,
        origin: Origin,
    ) -> ModuleState {
        let mut db = Db::new();
        db.set_dialect(dialect.into());
        db.set_autoproto(self.config.autoproto);
        for (index, path) in files.iter().enumerate() {
            let text = match self.overlays.get(path) {
                Some(text) => Some(text.clone()),
                None => self.loader.load(path).ok(),
            };
            if let Some(text) = text {
                db.set_file(FileId::new(index), path.clone(), text);
            }
        }
        ModuleState {
            kind,
            profile,
            dialect: dialect.into(),
            files,
            input,
            autoproto: self.config.autoproto,
            origin,
            db,
            data: None,
            graph_diagnostics: Vec::new(),
            output: None,
        }
    }

    /// Whether editing `path` changes the project's modules, their files or their options: a
    /// project file, or a module's GMQCC settings file (PRJ-2.19).
    pub(super) fn shapes_project(&self, path: &Path) -> bool {
        is_project_file(path) || self.facts.settings_files.iter().any(|file| file == path)
    }

    /// Whether a project module compiles `path`.
    fn is_compiled(&self, path: &Path) -> bool {
        self.modules
            .iter()
            .any(|m| m.origin == Origin::Project && m.file_id(path).is_some())
    }
}
