// SPDX-License-Identifier: GPL-3.0-or-later

//! The question asked when a project opens whose `quakec.toml` does not say which game a
//! module plays (L-182): each such module with the editor's guess chosen, answered once and
//! written into `quakec.toml` (`project.state_games`, PRJ-2.23), as TrenchBroom asks for the
//! game of a map it cannot tell and keeps the answer in the map.

use std::path::{Path, PathBuf};

use eframe::egui;
use qs_workbench::games::{ModuleGameChoice, StatedGame};
use qs_workbench::tools::ProjectInfo;

use crate::strings::Text;
use crate::theme::Theme;

/// The question: hidden, or shown with the game chosen for each module.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum GameQuestion {
    /// Not shown.
    #[default]
    Hidden,
    /// Shown, over the app.
    Shown {
        /// The folder of the project asked about.
        root: PathBuf,
        /// Each module whose game is guessed, by name, with the game chosen for it.
        modules: Vec<ModuleGameChoice>,
    },
}

impl GameQuestion {
    /// Shows the question for the modules of `info` whose game is guessed, each with its guess
    /// chosen; stays hidden when quakec.toml states every module's game.
    pub(crate) fn open(&mut self, info: &ProjectInfo) {
        let modules: Vec<ModuleGameChoice> = info
            .modules
            .iter()
            .filter(|module| module.game_from.is_guess())
            .map(|module| ModuleGameChoice {
                module: module.name.clone(),
                game: StatedGame::of(module.game),
            })
            .collect();
        *self = if modules.is_empty() {
            Self::Hidden
        } else {
            Self::Shown {
                root: info.root.clone(),
                modules,
            }
        };
    }

    /// Hides the question when the project open, at `open`, is not the one it asks about, so
    /// an answer is never written into another project's quakec.toml.
    pub(crate) fn follow(&mut self, open: Option<&Path>) {
        if let Self::Shown { root, .. } = self
            && open != Some(root.as_path())
        {
            *self = Self::Hidden;
        }
    }

    /// Draws the question over the app while it shows, as a modal. Save returns the games
    /// chosen and hides it; Not Now, Escape and a click outside it hide it and write nothing,
    /// so it is asked again when the project next opens.
    pub(crate) fn show(
        &mut self,
        ctx: &egui::Context,
        theme: &Theme,
    ) -> Option<Vec<ModuleGameChoice>> {
        let Self::Shown { modules, .. } = self else {
            return None;
        };
        let modal = egui::Modal::new(egui::Id::unique(Text::GameQuestionHeading)).show(ctx, |ui| {
            theme.heading(ui, Text::GameQuestionHeading);
            ui.add_space(theme.space(1));
            ui.label(Text::GameQuestionWhy.get());
            ui.add_space(theme.space(1));
            for module in modules.iter_mut() {
                ui.strong(module.module.as_str());
                ui.horizontal(|ui| {
                    for game in StatedGame::ALL {
                        ui.radio_value(&mut module.game, game, game.label());
                    }
                });
            }
            ui.add_space(theme.space(2));
            ui.horizontal(|ui| {
                let later = ui.button(Text::NotNow.get()).clicked();
                let save = ui.button(Text::GameQuestionSave.get()).clicked();
                (later, save)
            })
            .inner
        });
        let (later, save) = modal.inner;
        if save {
            let chosen = modules.clone();
            *self = Self::Hidden;
            return Some(chosen);
        }
        if later || modal.should_close() {
            *self = Self::Hidden;
        }
        None
    }
}

#[cfg(test)]
mod tests;
