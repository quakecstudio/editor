// SPDX-License-Identifier: GPL-3.0-or-later

//! The open project: opening and making one, its dialogs, and the game's files.

use std::path::{Path, PathBuf};

use eframe::egui::Ui;
use qs_workbench::game_files::GameFiles;
use qs_workbench::tools::{PROJECT_INFO, ProjectInfo};
use qs_workbench::{
    CHECK_FILES, CloseFileParams, INSTALLED_GAMES, InstalledGame, InstalledPlay, MissingFileFound,
    PLAY_INSTALLED, PlayInstalledParams, PreviewStatus, REVERT_FILE, UPDATE_FILE, UpdateFileParams,
};

use super::Shell;
use super::error::ShellError;
use crate::features::Commands;
use crate::project::ProjectFeature;
use crate::strings::Text;

impl Shell {
    /// Reads the recent projects from `file`, and keeps them there.
    pub fn set_recent_file(&mut self, file: PathBuf) {
        self.features.project.set_recent_file(file);
    }

    /// Looks for the game while no project is open, so the Welcome page and Play's tooltip say
    /// what was found (UI-25); called once the settings file gave the folder chosen before and
    /// the launch's paths are open. A launch that opened a project does not wait on the search
    /// for installs.
    pub fn look_for_game(&mut self) {
        if self.session.context().workbench.root().is_some() {
            return;
        }
        self.with_project(ProjectFeature::look_for_game);
    }

    /// Chooses `path` as the game folder, read in place (`preview.choose_game`), and keeps it
    /// in the settings file when it plays, so the next start finds it (P3-44).
    pub fn choose_game_folder(&mut self, path: &Path) -> Option<GameFiles> {
        let settings = self.settings.file.clone();
        ProjectFeature::choose_game_folder(&mut self.commands(), settings.as_deref(), path, None)
    }

    /// The projects opened most recently, the latest first.
    #[must_use]
    pub fn recent_projects(&self) -> &[PathBuf] {
        self.features.project.recent_projects()
    }

    /// Asks for a project folder with the system's dialog, as Zed's Open does by default
    /// (`use_system_path_prompts`), and opens it.
    pub fn open_folder(&mut self) {
        let picked = rfd::FileDialog::new()
            .set_title(Text::OpenFolderTitle.get())
            .pick_folder();
        if let Some(folder) = picked {
            self.open_asked(&folder);
        }
    }

    /// Shows the New Project dialog (L-28), which asks which game the mod is for and then for
    /// its folder, makes the project (`project.new`, P4-17) and opens it.
    pub fn ask_new_project(&mut self) {
        self.with_project(|project, commands| project.ask_new_project(commands));
    }

    /// Shows the Play Installed Game dialog (L-247) over the games of every install found
    /// (`game.installed`); a game chosen in it plays with no project (`game.play_installed`).
    pub fn ask_play_installed(&mut self) {
        let games: Option<Vec<InstalledGame>> = self.run(INSTALLED_GAMES, &serde_json::json!({}));
        self.play_installed.open(games.unwrap_or_default());
    }

    /// The project's dialogs while they are shown: New Project, the question about the open
    /// project's games (L-182), and Play Installed Game (L-247).
    fn project_dialogs(&mut self, ui: &Ui) {
        let ctx = ui.ctx().clone();
        if let Some(play) = self.play_installed.show(&ctx, &self.theme) {
            let InstalledPlay {
                install,
                release,
                folder,
                map,
                engine,
            } = play;
            let params = PlayInstalledParams {
                install,
                release,
                folder,
                map,
                engine,
                game: None,
            };
            let _: Option<PreviewStatus> = self.run(PLAY_INSTALLED, &params);
        }
        let mut commands = Commands::new(&mut self.session, &mut self.notice);
        let settings = self.settings.file.as_deref();
        let project = &mut self.features.project;
        project.new_project_dialog(&mut commands, settings, (&ctx, &self.theme));
        project.game_question(&mut commands, (&ctx, &self.theme));
    }

    /// Exports the open project for players (`project.export`, P4-28); the status bar says
    /// where the zip is or why there is none.
    pub fn export_mod(&mut self) {
        self.with_project(ProjectFeature::export);
    }

    /// Throws away the open file's unsaved changes, its editor's unsent ones too (L-170).
    pub fn revert_file(&mut self) {
        let Some(editor) = self.features.editors.editor.as_mut() else {
            return;
        };
        let path = editor.path.clone();
        if let Some(text) = editor.unsent() {
            let _: Option<()> = self.run(
                UPDATE_FILE,
                &UpdateFileParams {
                    path: path.clone(),
                    text,
                },
            );
        }
        let _: Option<()> = self.run(REVERT_FILE, &CloseFileParams { path });
    }

    /// Opens the project in `folder`, saying why when it does not open, and asks which game
    /// each module plays when its quakec.toml does not say.
    pub(super) fn open_asked(&mut self, folder: &Path) {
        self.with_project(|project, commands| project.open(commands, folder));
        if self.features.project.error.is_none() {
            self.ask_games();
        }
    }

    /// Asks which game each module of the project the user just opened plays, when its
    /// quakec.toml does not say (L-182). Only a project the user opens is asked about: one the
    /// agent or a client over MCP opens is not, so no question stops their run.
    pub(super) fn ask_games(&mut self) {
        let info: Option<ProjectInfo> = self.run(PROJECT_INFO, &serde_json::json!({}));
        if let Some(info) = info {
            self.features.project.game_question.open(&info);
        }
    }

    /// Puts the project just opened first in the recent projects and looks up the files it
    /// precaches (L-151); the workbench chose again the module it keeps for Play (PRJ-3.13).
    pub(super) fn note_project(&mut self) {
        if self
            .features
            .project
            .note_project(self.session.context())
            .is_some()
        {
            // L-151: the Problems panel says which precached files the game will not find.
            let _: Option<Vec<MissingFileFound>> = self.run(CHECK_FILES, &serde_json::json!({}));
        }
    }

    /// Opens the project in `path`, through its command.
    ///
    /// # Errors
    ///
    /// [`ShellError`] when the command fails.
    pub fn open_project(&mut self, path: &Path) -> Result<(), ShellError> {
        ProjectFeature::open_project(&mut self.commands(), path)
    }

    /// P3-21: Play that failed for want of the game opens the guide to its files.
    pub(super) fn open_guide_to_missing_files(&mut self) {
        self.with_project(ProjectFeature::open_guide_to_missing_files);
    }

    /// Opens the guide to the game's files (P3-21), from the File menu.
    pub fn show_game_guide(&mut self) {
        self.with_project(ProjectFeature::show_game_guide);
    }

    /// The guide to the game's files while it is shown (P3-21).
    fn game_guide(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let mut commands = Commands::new(&mut self.session, &mut self.notice);
        let settings = self.settings.file.as_deref();
        self.features
            .project
            .game_guide(&mut commands, settings, (&ctx, &self.theme));
    }

    /// The windows over the window while they are shown: the guide to the game's files, the
    /// project's dialogs, About and a later release.
    pub(super) fn dialogs(&mut self, ui: &mut Ui) {
        self.game_guide(ui);
        self.project_dialogs(ui);
        self.about.show(ui.ctx(), &self.theme);
        self.update.poll();
        self.update.show(ui.ctx(), &self.theme);
    }
}
