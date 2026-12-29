// SPDX-License-Identifier: GPL-3.0-or-later

//! What the open project's file says of the project as a whole.

use std::path::PathBuf;

use qc_progs::Game;
use qc_project::{Loader, ModuleKind, Project};

use super::AnalysisHost;
use super::build::GameSource;

/// What the open project's file says of the project as a whole.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct ProjectFacts {
    /// The add-on of the game the open project is built on (PRJ-2.13), when it names one.
    base: Option<String>,
    /// What the open project's file gives for the mod's own files: its title (PRJ-2.15), its
    /// actions (PRJ-2.16) and the file itself.
    pub(super) mod_files: ModFiles,
    /// The GMQCC settings files the project's modules look for or read (PRJ-2.19).
    pub(super) settings_files: Vec<PathBuf>,
    /// The game the open project is for (PRJ-3.15): its first server module's, else Quake.
    pub(super) game: Game,
    /// The folder name of the open project's mod (PRJ-2.3), none with no project.
    mod_name: Option<String>,
    /// The module the open project plays when none is chosen (PRJ-2.22).
    default_module: Option<String>,
}

impl ProjectFacts {
    /// What `project`, read from a file with the text `manifest_text`, says; `games` are its
    /// modules' games.
    pub(super) fn of(
        project: Project,
        manifest_text: Vec<u8>,
        games: &[(Game, GameSource)],
    ) -> Self {
        Self {
            game: project
                .modules
                .iter()
                .zip(games)
                .find(|(module, _)| module.kind == ModuleKind::Ssqc)
                .map_or_else(Game::default, |(_, (game, _))| *game),
            settings_files: project
                .modules
                .iter()
                .flat_map(|module| module.settings_files.iter().cloned())
                .collect(),
            mod_name: Some(project.mod_name),
            default_module: project.default_module,
            mod_files: ModFiles {
                manifest: project.manifest,
                manifest_text,
                title: project.title,
                actions: project.actions,
            },
            base: project.base,
        }
    }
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

impl<L: Loader> AnalysisHost<L> {
    /// The game the open project is for (PRJ-3.15): its first server module's, which the game
    /// folder it is played over is found for; Quake with no project.
    #[must_use]
    pub const fn game(&self) -> Game {
        self.facts.game
    }

    /// The single folder name of the open project's mod (PRJ-2.3, ADR-0008), which its game is
    /// played from; none with no project.
    #[must_use]
    pub fn project_mod(&self) -> Option<&str> {
        self.facts.mod_name.as_deref()
    }

    /// The module the open project plays when none is chosen, its `default_module`
    /// (PRJ-2.22); `None` when it names none, for a bare project and with no project.
    #[must_use]
    pub fn project_default_module(&self) -> Option<&str> {
        self.facts.default_module.as_deref()
    }

    /// What the open project's file gives for the mod's own files (PRJ-2.15, PRJ-2.16); empty
    /// for a bare project and no project.
    #[must_use]
    pub const fn project_mod_files(&self) -> &ModFiles {
        &self.facts.mod_files
    }

    /// The add-on of the game the open project is built on, its `base` (PRJ-2.13); `None`
    /// for a project that names none, a bare project and no project.
    #[must_use]
    pub fn project_base(&self) -> Option<&str> {
        self.facts.base.as_deref()
    }
}
