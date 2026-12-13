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

use crate::actions::editor_diagnostics;
use crate::diagnostics::GraphDiagnostic;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use qc_engines::{BuiltinRef, Engine};
use qc_progs::Game;
use qc_project::{Dialect, Loader, ModuleKind, Project, ProjectError, Target, normalize};
use qc_sema::{Db, FileId, ModuleAnalysis, ModuleInput};
use qc_syntax::Parse;

use crate::guess::{guess_bare, guess_dialect};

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

/// One module: its files, its database and what was last derived from them.
#[derive(Debug)]
pub(crate) struct ModuleState {
    /// The module's kind, which selects the engine table (ENGT-3.11).
    pub(crate) kind: ModuleKind,
    /// The engine it targets.
    pub(crate) engine: Engine,
    /// The dialect it is read in.
    pub(crate) dialect: qc_syntax::Dialect,
    /// Its files, `FileId::new(i)` being `files[i]`, as the file graph orders them.
    pub(crate) files: Vec<PathBuf>,
    /// The files it preprocesses and compiles.
    input: ModuleInput,
    /// Whether it resolves with FTEQCC's autoprototyping (FTE-22.3).
    autoproto: bool,
    /// Where the module comes from.
    origin: Origin,
    /// Its incremental database.
    pub(crate) db: Db,
    /// What was derived from the files' current text, `None` after an edit.
    data: Option<ModuleData>,
    /// The project graph's diagnostics for the module (PRJ-6.5).
    pub(crate) graph_diagnostics: Vec<qc_project::Diagnostic>,
    /// Where a project module is built to, and the names its files are recorded by; `None`
    /// for an open file no module compiles.
    output: Option<Output>,
}

/// Where a project module's program goes (PRJ-3.7), and the directory its files are named from
/// in the progs, its `progs.src`'s (QC-25.4).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Output {
    name: String,
    path: PathBuf,
    base: PathBuf,
    named: Dialect,
    game: GameSource,
}

/// Where a project module's game comes from (PRJ-3.15): written in `quakec.toml`, or guessed;
/// `project.info` answers it as `written`, `files`, `built` or `server`.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum GameSource {
    /// Its `game` key, or the project's (PRJ-2.24, PRJ-2.21).
    Written,
    /// Its files: an output named `qwprogs.dat`, or HexenC sources.
    Files,
    /// Its built program's header, read again after each build; Quake before it is built.
    Built,
    /// The first server module's, for a client or menu module.
    Server,
}

impl GameSource {
    /// Whether the game is a guess, which `quakec.toml` may state instead (L-182).
    #[must_use]
    pub const fn is_guess(self) -> bool {
        match self {
            Self::Written => false,
            Self::Files | Self::Built | Self::Server => true,
        }
    }
}

/// One project module as the build compiles it: its name, where its program goes, its
/// database with the editor's text of each open file, what it compiles, and the name each of
/// its files is recorded by in the progs, as its `progs.src` lists it (QC-25.4).
pub struct ModuleBuild<'a> {
    /// The module's name (PRJ-2.4).
    pub name: &'a str,
    /// Where its program goes (PRJ-3.7).
    pub output: &'a Path,
    /// The directory its compiler runs in, its source's (PRJ-3.5), which a relative path its
    /// options name is under.
    pub base: &'a Path,
    /// Its database.
    pub db: &'a mut Db,
    /// The files it preprocesses and compiles.
    pub input: &'a ModuleInput,
    /// The name of each of its files, `names[i]` being `FileId::new(i)`'s.
    pub names: Vec<String>,
    /// The engine its target selects (ENGT-3.5), which its program must load (ENGT-3.12).
    pub engine: Engine,
    /// Where its game, the engine's, comes from (PRJ-3.15).
    pub game_source: GameSource,
    /// Its kind: server, client or menu QuakeC.
    pub kind: ModuleKind,
    /// The dialect it is read in.
    pub dialect: qc_syntax::Dialect,
    /// The dialect its project file names, which may read as another: PreQCC's QuakeC is read
    /// as FTEQCC's (PRJ-2.17).
    pub named_dialect: Dialect,
    /// The project graph's diagnostics (PRJ-6.5) on files the compiler does not read itself,
    /// such as a list-form `progs.src` or `quakec.toml`: an error among them stops its build as
    /// a compile error does (PRJ-6.6). One in a file it compiles, or an `#include` there, the
    /// compiler's preprocessor reports itself.
    pub graph: Vec<GraphDiagnostic>,
}

/// Where a module comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    /// A module of the project.
    Project,
    /// An open file no module of the project compiles, analysed on its own.
    Unlisted,
}

/// What the features read of one module, derived once per edit.
#[derive(Debug)]
pub(crate) struct ModuleData {
    /// The module read as the compiler reads it, shared with the database's memo.
    pub(crate) analysis: Rc<ModuleAnalysis>,
    /// Each file's tree as written, `parses[i]` being `FileId::new(i)`'s.
    pub(crate) parses: Vec<Parse>,
    /// The builtin each global name is declared as (ENGT-4.12, ENGT-4.17).
    pub(crate) builtins: HashMap<String, BuiltinRef>,
    /// The `W0311` warnings for the module's target engine (ENGT-4).
    pub(crate) missing: Vec<qc_sema::FileDiagnostic>,
    /// The editor's own diagnostics: unused locals and missing precaches (QCD-7.115,
    /// QCD-7.125).
    pub(crate) editor: Vec<qc_sema::FileDiagnostic>,
}

impl ModuleState {
    /// The id of `path` in this module, if the module has it.
    pub(crate) fn file_id(&self, path: &Path) -> Option<FileId> {
        self.files.iter().position(|p| p == path).map(FileId::new)
    }

    /// The path of file `file`.
    pub(crate) fn path(&self, file: FileId) -> Option<&Path> {
        self.files.get(file.index()).map(PathBuf::as_path)
    }

    /// The derived data, computed if an edit invalidated it.
    fn ensure(&mut self) -> &ModuleData {
        let data = self.data.take().unwrap_or_else(|| {
            let analysis = self.db.analyze_module(&self.input);
            let parses: Vec<Parse> = (0..self.files.len())
                .map(|index| self.db.parse(FileId::new(index)))
                .collect();
            let builtins = qc_engines::declared_builtins(&parses, self.dialect);
            let files: Vec<(FileId, &Parse)> = parses
                .iter()
                .enumerate()
                .map(|(index, parse)| (FileId::new(index), parse))
                .collect();
            let missing =
                self.engine
                    .missing_builtins(self.kind, &files, &analysis.index, self.dialect);
            let editor = editor_diagnostics(&analysis.index, &parses);
            ModuleData {
                analysis,
                parses,
                builtins,
                missing,
                editor,
            }
        });
        self.data.insert(data)
    }

    /// The derived data, if computed since the last edit.
    pub(crate) fn data(&self) -> Option<&ModuleData> {
        self.data.as_ref()
    }

    /// The files it preprocesses and compiles.
    pub(crate) const fn input(&self) -> &ModuleInput {
        &self.input
    }

    /// Whether it resolves with FTEQCC's autoprototyping (FTE-22.3).
    pub(crate) const fn autoproto(&self) -> bool {
        self.autoproto
    }

    /// Sets the text of `file`, invalidating what was derived.
    fn set_text(&mut self, file: FileId, text: Vec<u8>) {
        if let Some(path) = self.path(file).map(Path::to_path_buf) {
            self.db.set_file(file, path, text);
            self.data = None;
        }
    }
}

/// What [`AnalysisHost::read_again`] keeps when the project no longer opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keep {
    /// Nothing: the host has no project modules, as after a bad project file.
    Nothing,
    /// The modules as they were: an edit to a QuakeC file leaves the analysis alone.
    OnError,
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
    /// The add-on of the game the open project is built on (PRJ-2.13), when it names one.
    base: Option<String>,
    /// What the open project's file gives for the mod's own files: its title (PRJ-2.15), its
    /// actions (PRJ-2.16) and the file itself.
    mod_files: ModFiles,
    /// The GMQCC settings files the project's modules look for or read (PRJ-2.19).
    settings_files: Vec<PathBuf>,
    /// The game the open project is for (PRJ-3.15): its first server module's, else Quake.
    game: Game,
    /// The folder name of the open project's mod (PRJ-2.3), none with no project.
    mod_name: Option<String>,
    /// The module the open project plays when none is chosen (PRJ-2.22).
    default_module: Option<String>,
    /// The dialect guessed for the project directory with no `quakec.toml` last opened, and
    /// that directory (PRJ-1.8): guessed once when it opens, not again as it is edited.
    guess: Option<(PathBuf, Dialect)>,
}

/// What a project's `quakec.toml` gives for the files a mod ships beside its programs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModFiles {
    /// The project's `quakec.toml`; none for a bare project.
    pub manifest: Option<PathBuf>,
    /// Its text as the project was read from it, the editor's when the file is open, which
    /// the actions' lines count in.
    pub manifest_text: Vec<u8>,
    /// The mod's name in the engines' Mods menu (PRJ-2.15).
    pub title: Option<String>,
    /// The mod's actions for the engines' key setup menu, in the order declared (PRJ-2.16).
    pub actions: Vec<qc_project::Action>,
}

/// A loader that reads an open file's text before the disk.
struct OverlayLoader<'a, L> {
    overlays: &'a HashMap<PathBuf, Vec<u8>>,
    inner: &'a mut L,
}

impl<L: Loader> Loader for OverlayLoader<'_, L> {
    fn load(&mut self, path: &Path) -> io::Result<Vec<u8>> {
        match self.overlays.get(&normalize(path)) {
            Some(text) => Ok(text.clone()),
            None => self.inner.load(path),
        }
    }

    fn stored_name(&mut self, path: &Path) -> Option<std::ffi::OsString> {
        self.inner.stored_name(path)
    }

    fn file_names(&mut self, dir: &Path) -> Vec<std::ffi::OsString> {
        self.inner.file_names(dir)
    }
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
            base: None,
            mod_files: ModFiles::default(),
            settings_files: Vec::new(),
            game: Game::default(),
            mod_name: None,
            default_module: None,
            guess: None,
        }
    }

    /// The game the open project is for (PRJ-3.15): its first server module's, which the game
    /// folder it is played over is found for; Quake with no project.
    #[must_use]
    pub const fn game(&self) -> Game {
        self.game
    }

    /// The single folder name of the open project's mod (PRJ-2.3, ADR-0008), which its game is
    /// played from; none with no project.
    #[must_use]
    pub fn project_mod(&self) -> Option<&str> {
        self.mod_name.as_deref()
    }

    /// The module the open project plays when none is chosen, its `default_module`
    /// (PRJ-2.22); `None` when it names none, for a bare project and with no project.
    #[must_use]
    pub fn project_default_module(&self) -> Option<&str> {
        self.default_module.as_deref()
    }

    /// Reads each server module's game again from its built program when its files name none
    /// (PRJ-3.15), as after a build wrote it; a game that changed reads the project again, so
    /// each module is checked against its game's engine (ENGT-3.15).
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
                    .then(|| (output.path.clone(), state.engine.game()))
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

    /// What the open project's file gives for the mod's own files (PRJ-2.15, PRJ-2.16); empty
    /// for a bare project and no project.
    #[must_use]
    pub const fn project_mod_files(&self) -> &ModFiles {
        &self.mod_files
    }

    /// The add-on of the game the open project is built on, its `base` (PRJ-2.13); `None`
    /// for a project that names none, a bare project and no project.
    #[must_use]
    pub fn project_base(&self) -> Option<&str> {
        self.base.as_deref()
    }

    /// Replaces what the editor says over the project; it takes effect when the project is
    /// next opened or read again.
    pub fn set_config(&mut self, config: Config) {
        self.config = config;
    }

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

    /// The open project read from its files, the editor's text where it has some, with the
    /// project file's text it was read from (empty for a bare project); `None` with no project.
    fn read_project(&mut self) -> Result<Option<(Project, Vec<u8>)>, ProjectError> {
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
            &self.mod_files.manifest,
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

    /// [`AnalysisHost::reload`]; with [`Keep::OnError`] a project that no longer opens leaves the
    /// modules as they were, so an edit to a QuakeC file never loses the analysis.
    fn read_again(&mut self, keep: Keep) -> Result<(), ProjectError> {
        let opened = self.read_project();
        if keep == Keep::OnError && opened.is_err() {
            return Ok(());
        }
        let mut old = std::mem::take(&mut self.modules);
        self.settings_files.clear();
        let result = match opened {
            Ok(Some((project, manifest_text))) => {
                let games = self.games_of(&project);
                self.game = project
                    .modules
                    .iter()
                    .zip(&games)
                    .find(|(module, _)| module.kind == ModuleKind::Ssqc)
                    .map_or_else(Game::default, |(_, (game, _))| *game);
                self.add_project(&project, &games, &mut old);
                self.mod_name = Some(project.mod_name.clone());
                self.default_module.clone_from(&project.default_module);
                self.settings_files = project
                    .modules
                    .iter()
                    .flat_map(|module| module.settings_files.iter().cloned())
                    .collect();
                self.mod_files = ModFiles {
                    manifest: project.manifest,
                    manifest_text,
                    title: project.title,
                    actions: project.actions,
                };
                self.base = project.base;
                Ok(())
            }
            Ok(None) => {
                self.base = None;
                self.mod_files = ModFiles::default();
                self.game = Game::default();
                self.mod_name = None;
                self.default_module = None;
                Ok(())
            }
            Err(err) => {
                self.base = None;
                self.mod_files = ModFiles::default();
                self.game = Game::default();
                self.mod_name = None;
                self.default_module = None;
                Err(err)
            }
        };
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
            let engine = Engine::of(target, game);
            let same = old.iter().position(|m| {
                m.origin == Origin::Project
                    && m.kind == module.kind
                    && m.engine == engine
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
                    self.module_state(module.kind, dialect, engine, files, input, Origin::Project)
                }
            };
            state
                .graph_diagnostics
                .clone_from(&module.graph.diagnostics);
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
    fn add_orphan(&mut self, path: PathBuf) {
        if !may_be_quakec(&path) {
            return;
        }
        let dialect = self.config.dialect.unwrap_or(Dialect::Vanilla);
        let target = self.config.target.unwrap_or(Target::Quake);
        let input = ModuleInput {
            compiled: vec![FileId::new(0)],
            ..ModuleInput::default()
        };
        let engine = Engine::of(target, self.game);
        let state = self.module_state(
            ModuleKind::Ssqc,
            dialect,
            engine,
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
        engine: Engine,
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
            engine,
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
    fn shapes_project(&self, path: &Path) -> bool {
        is_project_file(path) || self.settings_files.iter().any(|file| file == path)
    }

    /// Whether a project module compiles `path`.
    fn is_compiled(&self, path: &Path) -> bool {
        self.modules
            .iter()
            .any(|m| m.origin == Origin::Project && m.file_id(path).is_some())
    }

    /// Sets the text of the open file `path`, which replaces its text on disk. Editing a
    /// project file or a `progs.src`, or a line of a QuakeC file that may be a directive
    /// (PRJ-5.1), such as an `#include`, reads the project again, so the module's file graph
    /// follows the text being typed.
    ///
    /// # Errors
    ///
    /// As [`AnalysisHost::reload`], when `path` is a project file whose new text does not
    /// open.
    pub fn set_overlay(&mut self, path: &Path, text: &[u8]) -> Result<(), ProjectError> {
        let path = normalize(path);
        let before = self.overlays.insert(path.clone(), text.to_vec());
        if self.shapes_project(&path) {
            return self.reload();
        }
        let before = before.or_else(|| self.loader.load(&path).ok());
        let Some(before) = before else {
            // A file with no text until now may be one a module names, which could not be read
            // when the project was (PRJ-4.5): read the project again, so the module compiles it.
            self.read_again(Keep::OnError)?;
            // A project that does not open as it stands was not read again: the file is then
            // analysed on its own, as any file no module holds.
            if !self.modules.iter().any(|m| m.file_id(&path).is_some()) {
                self.add_orphan(path);
            }
            return Ok(());
        };
        if directive_lines(&before) != directive_lines(text) {
            return self.read_again(Keep::OnError);
        }
        let mut found = false;
        for module in &mut self.modules {
            if let Some(file) = module.file_id(&path) {
                module.set_text(file, text.to_vec());
                found = true;
            }
        }
        if !found {
            self.add_orphan(path);
        }
        Ok(())
    }

    /// Forgets the open text of `path`: the file is read from disk again, and a file no module
    /// compiles is no longer analysed.
    ///
    /// # Errors
    ///
    /// As [`AnalysisHost::reload`], when `path` is a project file whose text on disk does not
    /// open.
    pub fn remove_overlay(&mut self, path: &Path) -> Result<(), ProjectError> {
        let path = normalize(path);
        if self.overlays.remove(&path).is_none() {
            return Ok(());
        }
        self.modules
            .retain(|m| !(m.origin == Origin::Unlisted && m.files.first() == Some(&path)));
        if self.shapes_project(&path) {
            return self.reload();
        }
        let text = self.loader.load(&path).unwrap_or_default();
        // The open text the modules still hold, now the overlay is gone.
        let open = self.text(&path);
        if open.is_some_and(|open| directive_lines(&open) != directive_lines(&text)) {
            return self.read_again(Keep::OnError);
        }
        for module in &mut self.modules {
            if let Some(file) = module.file_id(&path) {
                module.set_text(file, text.clone());
            }
        }
        Ok(())
    }

    /// The current text of `path`: its open text, else its text in a module, else what the
    /// loader reads; `None` when none of them has it.
    pub fn text(&mut self, path: &Path) -> Option<Vec<u8>> {
        let path = normalize(path);
        if let Some(text) = self.overlays.get(&path) {
            return Some(text.clone());
        }
        for module in &self.modules {
            if let Some(file) = module.file_id(&path) {
                return Some(module.db.file_text(file).to_vec());
            }
        }
        self.loader.load(&path).ok()
    }

    /// The names of the project's modules that build a program, in the order declared or
    /// found, as [`Self::project_modules`] gives them.
    pub fn module_names(&self) -> impl Iterator<Item = &str> {
        self.modules
            .iter()
            .filter_map(|module| module.output.as_ref().map(|output| output.name.as_str()))
    }

    /// The project's modules' names, in the order declared or found, each with the engine it
    /// is checked against, whose game it plays, and where that game comes from (PRJ-3.15).
    pub fn module_games(&self) -> impl Iterator<Item = (&str, Engine, GameSource)> {
        self.modules.iter().filter_map(|module| {
            module
                .output
                .as_ref()
                .map(|output| (output.name.as_str(), module.engine, output.game))
        })
    }

    /// The project's modules, in the order declared or found, each as the build compiles it.
    pub fn project_modules(&mut self) -> Vec<ModuleBuild<'_>> {
        let mut graphs = Vec::with_capacity(self.modules.len());
        for index in 0..self.modules.len() {
            let found: Vec<qc_project::Diagnostic> =
                self.modules.get(index).map_or_default(|module| {
                    module
                        .graph_diagnostics
                        .iter()
                        .filter(|d| !module.files.contains(&normalize(&d.file)))
                        .cloned()
                        .collect()
                });
            let mut placed = Vec::with_capacity(found.len());
            for d in &found {
                placed.push(self.graph_diagnostic(d));
            }
            graphs.push(placed);
        }
        let mut builds = Vec::new();
        for (module, graph) in self.modules.iter_mut().zip(graphs) {
            let Some(output) = &module.output else {
                continue;
            };
            let names = module
                .files
                .iter()
                .map(|path| {
                    path.strip_prefix(&output.base)
                        .unwrap_or(path)
                        .to_string_lossy()
                        .replace('\\', "/")
                })
                .collect();
            builds.push(ModuleBuild {
                name: &output.name,
                output: &output.path,
                base: &output.base,
                db: &mut module.db,
                input: &module.input,
                names,
                engine: module.engine,
                game_source: output.game,
                kind: module.kind,
                dialect: module.dialect,
                named_dialect: output.named,
                graph,
            });
        }
        builds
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

/// Whether editing `path` changes the project's modules or their files: a `quakec.toml` or a
/// `.src` file (PRJ-1.1, PRJ-4).
fn is_project_file(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "quakec.toml")
        || path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("src"))
}

/// The endings of the files that may hold QuakeC: sources, and the headers and included
/// files a source names.
const QUAKEC_ENDINGS: [&str; 4] = ["qc", "qh", "h", "inc"];

/// Whether `path` may hold QuakeC, by its ending: only such a file is analysed on its own
/// when no module compiles it (QC-12.5).
fn may_be_quakec(path: &Path) -> bool {
    path.extension().is_some_and(|ending| {
        QUAKEC_ENDINGS
            .iter()
            .any(|quakec| ending.eq_ignore_ascii_case(quakec))
    })
}

/// The UTF-8 byte order mark a file may start with, which the graph skips (PRJ-5.1).
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// The lines of `text` that may choose a module's files (PRJ-5.1, PRJ-5.3): each logical line,
/// a `\` at a line's end joining the next, whose first byte that is not white space is `#`,
/// after a byte order mark at the start; and every line between an `#includelist` and its
/// `#endlist`, each a list of files. An `#include`, a list's entries and the `#ifdef` and
/// `#define` lines that choose between them are all among them.
pub(crate) fn directive_lines(text: &[u8]) -> Vec<Vec<u8>> {
    let text = text.strip_prefix(UTF8_BOM).unwrap_or(text);
    let mut lines = Vec::new();
    let mut logical: Vec<u8> = Vec::new();
    let mut in_list = false;
    for raw in text.split(|&b| b == b'\n') {
        let raw = raw.trim_ascii_end();
        if let Some(head) = raw.strip_suffix(b"\\") {
            logical.extend_from_slice(head);
            continue;
        }
        logical.extend_from_slice(raw);
        let line = core::mem::take(&mut logical);
        let word = line.trim_ascii_start();
        if word.starts_with(b"#includelist") {
            in_list = true;
        } else if word.starts_with(b"#endlist") {
            in_list = false;
        }
        if in_list || word.first() == Some(&b'#') {
            lines.push(line);
        }
    }
    lines.push(logical);
    lines
}
