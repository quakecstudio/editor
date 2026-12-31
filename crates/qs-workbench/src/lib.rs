// SPDX-License-Identifier: GPL-3.0-or-later

//! The workbench (UI-2, P2-19): the open project and the open file, what the Project, Symbols
//! and Problems panels list, and the commands that open a project or a file, so the panels,
//! the palette, the CLI and the agent open them the same way.
//!
//! The analysis is `qc-ide`'s [`AnalysisHost`]; this crate turns its answers into what a panel
//! lists: a file tree relative to the project, symbols, and each diagnostic with its line and
//! column.
//!
//! The crate's README says what each file holds, how one Play runs and where to add things.
//!
//! # Layer
//!
//! L5 commands.

mod build;
mod build_options;
mod check;
pub mod checkpoints;
mod commands;
mod editing;
pub mod entity_classes;
mod error;
pub mod export;
pub mod files_changed;
pub mod games;
pub mod git;
pub mod ids;
mod language;
mod location;
pub mod map;
mod mod_files;
pub mod model_budget;
pub mod models;
pub mod next_edit;
mod open_files;
pub mod open_paths;
pub mod precaches;
mod preview;
mod problem;
mod recent;
pub mod reference;
mod reported;
pub mod search;
pub mod sources;
pub mod sprites;
pub mod staged;
pub mod terminal;
pub mod testing;
#[cfg(test)]
mod tests;
pub mod tools;
mod tree;
pub mod vm_run;

use std::path::{Path, PathBuf};

use qc_ide::AnalysisHost;
pub use qc_ide::{Caution, ParameterHint};
pub use qc_ide::{
    Code, Completion, Config, DefKind, Diagnostic, FileEdit, FileRange, Highlight, HighlightKind,
    Hover, Modifier, Modifiers, RenameError, Severity, Span, Symbol, SymbolKind, SyntaxClass,
};
use qc_progs::{Engine, GameProfile};
pub use qc_project::{Dialect, FsLoader, Loader, Target};
// The map seam's types, for the workbench's own modules; dependants import them from
// qs_map_edit.
use qs_map_edit::{
    EntityCheck, EntityProblem, GameFolders, HasMap, LiveMap, MapEditError, MapProject, MapStore,
};

pub use crate::build::{BUILD_PROJECT, CHECK_PROJECT, ModuleBuilt};
use crate::check::BackgroundCheck;
pub use crate::check::{CheckAfterTyping, TAKE_CHECKED};
pub use crate::commands::{HasWorkbench, OPEN_PROJECT, OpenProjectParams, register};
pub use crate::editing::{
    Change, FORMAT_FILE, FileText, READ_FILE, REVERT_FILE, Reverted, SAVE_FILE, SaveFileParams,
    UPDATE_FILE, UpdateFileParams,
};
pub use crate::error::WorkbenchError;
pub use crate::language::{
    ActionInfo, AtParams, CODE_ACTIONS, CODE_FIX, COMPLETE, Candidate, CandidateKind,
    CodeActionParams, DEFINITION, HOVER, HoverInfo, INLAY_HINTS, REFERENCES, RENAME, RenameParams,
    Renamed,
};
pub use crate::location::{Beyond, Location, Place};
pub use crate::map::release::CHECKLIST as RELEASE_CHECKLIST;
use crate::open_files::OpenFiles;
pub use crate::open_files::{CLOSE_FILE, CloseFileParams, OPEN_FILE, OpenFile, OpenFileParams};
pub use crate::precaches::{CHECK_FILES, MissingFileFound};
pub use crate::preview::game_options::{
    GameMode, GameOptions, GameOptionsError, MAX_LOCAL_PLAYERS, MAX_SCOREBOARD, SET_GAME,
    SetGameParams,
};
pub use crate::preview::installed::{
    INSTALLED_GAMES, InstalledGame, InstalledPlay, PLAY_INSTALLED, PlayInstalledParams,
};
pub use crate::preview::scenario::ScenarioRunParams;
pub use crate::preview::{
    BREAKPOINT, BreakpointParams, CONSOLE, ConsoleParams, DOCK, STEP_BY, StepBy, StepByParams,
    UNWATCH, UnwatchParams, WATCH, WATCH_NAMES, WatchName, WatchParams, debug, dock, engine,
    game_files, installed, scenario,
};
pub use crate::preview::{
    CHOOSE_GAME, ChooseGameParams, ConsoleLine, FieldSet, GAME, GameStart, HasPreview, HeldEdit,
    Installs, OnLoss, PAUSE, PLAY, POLL, PickParams, PlayParams, PlayState, Preview, PreviewConfig,
    PreviewError, PreviewStatus, RELOAD, RESTART, RESUME, ReloadParams, SELECT, SET_FIELD, STEP,
    STOP, SelectParams, SelectedEntity, SendLive, SetFieldParams, Stopped, entities,
    register_preview,
};
pub use crate::problem::Problem;
pub use crate::recent::{RecentProjects, recent_path};
pub use crate::reported::{Gravity, PlaceForm, Reported};
#[cfg(test)]
pub(crate) use crate::staged::STAGED_EDITS;
pub use crate::staged::{
    ACCEPT_HUNKS, APPLY_EDIT, Decision, HunkId, REJECT_HUNKS, StagedHunk, Waiting,
};
pub use crate::terminal::{
    TASK_LIST, TASK_RUN, TERMINAL_CLOSE, TERMINAL_NEW, TERMINAL_POLL, TERMINAL_READ, TERMINAL_SEND,
};
pub use crate::testing::{RUN_TESTS, RunTestsParams, TestKind, TestResult, TestRun, Verdict};
use crate::tree::ProjectFiles;
pub use crate::tree::{EntryKind, TreeEntry};
pub use crate::vm_run::VmRunParams;
use qc_project::normalize;

/// The open project: its analysis, its files, the open map and what Play plays. What the panels
/// list is worked out when the project or a file is opened, so a frame only reads it.
///
/// Each field is used by the file named after it, which is where to read about it.
#[derive(Debug)]
pub struct Workbench<L> {
    /// What answers every question about the project's code.
    host: AnalysisHost<L>,
    /// The project directory, once a project is open.
    root: Option<PathBuf>,
    /// The project's files, as the Project panel draws them.
    files: ProjectFiles,
    problems: Vec<Problem>,
    symbols: Vec<Symbol>,
    /// The files open in the editor.
    open_files: OpenFiles,
    /// The check after typing (P3-35).
    background: BackgroundCheck,
    /// The staged edits waiting for a decision (P4-04).
    staged: staged::Staged,
    /// The edits the editor's last one implies (P4-11).
    next_edits: next_edit::NextEdits,
    /// The terminal tabs (P4-36).
    terminals: terminal::Terminals,
    /// What the last `paths.open` opened, until the window takes it.
    opened_paths: Option<open_paths::PathsOpened>,
    /// The map open in the map view (P5-06).
    maps: MapStore,
    /// What was compiled of the open map and found out about it.
    map_work: map::MapWork,
    /// What Play plays.
    play: preview::PlayChoice,
}

impl<L: Loader> Workbench<L> {
    /// The game Play plays and the open map is checked for (L-86, L-88).
    #[must_use]
    pub const fn game(&self) -> GameOptions {
        self.play.game
    }

    /// Chooses the game Play plays and the open map is checked for (L-88).
    pub(crate) const fn set_game(&mut self, game: GameOptions) {
        self.play.game = game;
    }

    /// A workbench with no project, reading files through `loader` and analysing them as
    /// `config` says over the project file.
    pub fn new(loader: L, config: Config) -> Self {
        Self {
            host: AnalysisHost::new(loader, config),
            root: None,
            files: ProjectFiles::default(),
            problems: Vec::new(),
            symbols: Vec::new(),
            open_files: OpenFiles::default(),
            background: BackgroundCheck::default(),
            staged: staged::Staged::default(),
            next_edits: next_edit::NextEdits::default(),
            terminals: terminal::Terminals::default(),
            opened_paths: None,
            maps: MapStore::default(),
            map_work: map::MapWork::default(),
            play: preview::PlayChoice::default(),
        }
    }

    /// Replaces what the editor says over the project file; it takes effect when a project is
    /// next opened.
    pub fn set_config(&mut self, config: Config) {
        if let Some(checker) = &self.background.checker {
            checker.config(config.clone());
        }
        self.host.set_config(config);
    }

    /// Opens the project in directory `root`, as [`AnalysisHost::open`] does, works out its
    /// tree, problems and symbols, and closes the open file.
    ///
    /// # Errors
    ///
    /// [`WorkbenchError::UnsavedChanges`] for another project while the open one has unsaved
    /// changes, before anything is read; [`WorkbenchError::Project`] when the project file
    /// cannot be read or is invalid. The project open before, if any, is then read again, so
    /// the workbench stays as it was.
    pub fn open_project(&mut self, root: &Path) -> Result<(), WorkbenchError> {
        // L-149: another project never takes the place of unsaved changes.
        let same = self.is_open_project(root);
        if !same && !self.open_files.unsaved.is_empty() {
            let paths = self.open_files.unsaved.iter().cloned().collect();
            return Err(WorkbenchError::UnsavedChanges { paths });
        }
        if let Err(error) = self.host.open(root) {
            if let Some(previous) = &self.root
                && let Err(again) = self.host.open(previous)
            {
                tracing::warn!(%again, "the project open before could not be read again");
            }
            return Err(WorkbenchError::Project(error));
        }
        let root = normalize(root);
        if let Some(checker) = &self.background.checker {
            checker.open(&root);
        }
        let settings = qs_settings::project_settings_path(&root);
        self.root = Some(root);
        self.list_project_again();
        self.open_files.close_all();
        if !same {
            // PRJ-3.13: the module the user chose last for this project, kept in its settings.
            self.play.module = qs_settings::SettingsFile::load(&settings)
                .ok()
                .and_then(|settings| settings.game.module)
                .filter(|name| self.known_module(name).is_ok());
        }
        Ok(())
    }

    /// The terminal tabs (P4-36).
    #[must_use]
    pub const fn terminals(&self) -> &terminal::Terminals {
        &self.terminals
    }

    /// The terminal tabs, to poll or write to.
    pub(crate) const fn terminals_mut(&mut self) -> &mut terminal::Terminals {
        &mut self.terminals
    }

    /// The project directory, once a project is open.
    #[must_use]
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// The QuakeC files the project compiles, as a tree under the project directory:
    /// directories before files, each by name. A file outside the project directory is placed
    /// by its whole path.
    #[must_use]
    pub fn tree(&self) -> &[TreeEntry] {
        &self.files.tree
    }

    /// Every problem in the project: each file's diagnostics, the files by path and each
    /// file's in source order.
    #[must_use]
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// The symbols every file of the project defines.
    #[must_use]
    pub fn project_symbols(&self) -> &[Symbol] {
        &self.symbols
    }

    /// The server module a map of the project spawns with, its name, its game and its engine
    /// (PRJ-3.13, ENGT-3.17): the one played, else the first of the server's; `None` with none.
    pub(crate) fn spawned_module(&self) -> Option<(&str, GameProfile)> {
        let played = self.played_module();
        self.host
            .server_modules()
            .min_by_key(|(name, _)| played.as_deref() != Some(*name))
    }

    /// The game and the engine of the project: its [`Self::spawned_module`]'s, else its first
    /// module's; `None` with no project.
    pub(crate) fn project_profile(&self) -> Option<GameProfile> {
        self.spawned_module()
            .map(|(_, profile)| profile)
            .or_else(|| {
                let (_, profile, _) = self.host.module_games().next()?;
                Some(profile)
            })
    }

    /// The engines a budget is made for: the project's, then id's when it is another
    /// (BUDGET-1.2).
    pub(crate) fn budget_engines(&self) -> Vec<Engine> {
        let mut engines: Vec<Engine> = self
            .project_profile()
            .map(GameProfile::engine)
            .into_iter()
            .chain([Engine::Vanilla])
            .collect();
        engines.dedup();
        engines
    }

    /// The map open in the map view.
    #[must_use]
    pub const fn map(&self) -> Option<&qs_map_edit::MapDocument> {
        self.maps.map()
    }

    /// The store of the map open in the map view, to open, change or save it.
    pub const fn maps_mut(&mut self) -> &mut MapStore {
        &mut self.maps
    }
}
