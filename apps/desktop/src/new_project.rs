// SPDX-License-Identifier: GPL-3.0-or-later

//! The New Project dialog (L-28): which game the mod is for, asked once and in plain words,
//! then the folder. The game found on this machine decides which is chosen to begin with, as
//! FTEQW takes the rerelease for a folder holding `QuakeEX.kpf` and standard Quake otherwise
//! (`engine/common/fs.c`, `gamemode_info`). With the rerelease marked, the add-ons its game
//! data holds are offered under it to build on (L-102, `docs/design/new-project.md`).

use crate::strings::Text;
use crate::theme::{Theme, Token};
use eframe::egui::{self, RichText, Ui};
use qs_templates::Template;
use qs_workbench::game_files::Games;

/// What a click in the dialog asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NewProjectAction {
    /// Ask for the folder and make a project of this template there.
    Make(Template),
    /// Close the dialog and make nothing.
    Close,
}

/// The rerelease's add-ons a starter can be built on, by their names in the dialog, in the
/// order the dialog lists them.
const ADD_ONS: [(Template, Text); 5] = [
    (Template::Hipnotic, Text::AddOnHipnotic),
    (Template::Rogue, Text::AddOnRogue),
    (Template::Mg1, Text::AddOnMg1),
    (Template::Mg3, Text::AddOnMg3),
    (Template::Ctf, Text::AddOnCtf),
];

/// The dialog: hidden, or shown with the game chosen so far.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum NewProject {
    /// Not shown.
    #[default]
    Hidden,
    /// Shown, over the app.
    Shown {
        /// The template chosen.
        chosen: Template,
        /// The add-ons offered: those the game data's rerelease holds.
        add_ons: Vec<(Template, Text)>,
    },
}

impl NewProject {
    /// The template chosen to begin with for the `games` found: the rerelease's when the
    /// rerelease is all there is, id's otherwise.
    pub(crate) const fn preselected(games: Games) -> Template {
        match games {
            Games::Rerelease => Template::Rerelease,
            Games::None | Games::Original | Games::Both => Template::Id1,
        }
    }

    /// Shows the dialog, with the template for the `games` found chosen, offering the add-ons
    /// of the rerelease's game directories `dirs`, matched whatever their case (FS-3.7).
    pub(crate) fn open(&mut self, games: Games, dirs: &[String]) {
        let add_ons = ADD_ONS
            .into_iter()
            .filter(|(template, _)| {
                template
                    .base()
                    .is_some_and(|base| dirs.iter().any(|dir| dir.eq_ignore_ascii_case(base)))
            })
            .collect();
        *self = Self::Shown {
            chosen: Self::preselected(games),
            add_ons,
        };
    }

    /// Draws the dialog over the app while it shows, as a modal: the window behind takes no
    /// click and no key until it is answered. Cancel, Escape, a click outside it and Choose
    /// Folder hide it; Choose Folder returns the template to make a project of.
    pub(crate) fn show(&mut self, ctx: &egui::Context, theme: &Theme) -> Option<Template> {
        let Self::Shown { chosen, add_ons } = self else {
            return None;
        };
        let modal = egui::Modal::new(egui::Id::unique(Text::NewProjectHeading)).show(ctx, |ui| {
            theme.heading(ui, Text::NewProjectHeading);
            ui.add_space(theme.space(1));
            theme.body(ui, chosen, add_ons)
        });
        let action = if modal.should_close() {
            Some(NewProjectAction::Close)
        } else {
            modal.inner
        };
        match action? {
            NewProjectAction::Make(template) => {
                *self = Self::Hidden;
                Some(template)
            }
            NewProjectAction::Close => {
                *self = Self::Hidden;
                None
            }
        }
    }
}

impl Theme {
    /// The dialog's body: the two games, the rerelease marked for `chosen` built on it or on
    /// any of its add-ons; under the rerelease while it is marked, `add_ons` with the game
    /// alone, when there are any; and its buttons. A click on a button returns what it asks
    /// for.
    pub(crate) fn body(
        &self,
        ui: &mut Ui,
        chosen: &mut Template,
        add_ons: &[(Template, Text)],
    ) -> Option<NewProjectAction> {
        let muted = self.color(Token::TextMuted);
        ui.label(Text::NewProjectWhich.get());
        ui.add_space(self.space(1));
        let original = *chosen == Template::Id1;
        if ui.radio(original, Text::GameOriginal.get()).clicked() {
            *chosen = Template::Id1;
        }
        ui.indent(Text::GameOriginal.get(), |ui| {
            ui.label(
                RichText::new(Text::GameOriginalFrom.get())
                    .small()
                    .color(muted),
            );
        });
        if ui.radio(!original, Text::GameRerelease.get()).clicked() && original {
            *chosen = Template::Rerelease;
        }
        ui.indent(Text::GameRerelease.get(), |ui| {
            ui.label(
                RichText::new(Text::GameRereleaseFrom.get())
                    .small()
                    .color(muted),
            );
            if *chosen == Template::Id1 || add_ons.is_empty() {
                return;
            }
            ui.add_space(self.space(1));
            ui.label(Text::NewProjectBuiltOn.get());
            ui.radio_value(chosen, Template::Rerelease, Text::AddOnNone.get());
            for (template, name) in add_ons {
                ui.radio_value(chosen, *template, name.get());
            }
            ui.label(RichText::new(Text::AddOnFrom.get()).small().color(muted));
        });
        ui.add_space(self.space(2));
        let mut action = None;
        ui.horizontal(|ui| {
            if ui.button(Text::PaletteCancel.get()).clicked() {
                action = Some(NewProjectAction::Close);
            }
            if ui.button(Text::NewProjectChoose.get()).clicked() {
                action = Some(NewProjectAction::Make(*chosen));
            }
        });
        action
    }
}

#[cfg(test)]
mod tests;
