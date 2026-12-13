// SPDX-License-Identifier: GPL-3.0-or-later

//! The New Project dialog (L-28): which game the mod is for, asked once and in plain words,
//! then the folder. The game found on this machine decides which is chosen to begin with, as
//! FTEQW takes the rerelease for a folder holding `QuakeEX.kpf` and standard Quake otherwise
//! (`engine/common/fs.c`, `gamemode_info`). With the rerelease marked, the add-ons its game
//! data holds are offered under it to build on (L-102, `docs/design/new-project.md`). Each game
//! says which install it plays from, and lets that install be changed, as TrenchBroom's game
//! list shows each game's path (L-182).

use std::path::{Path, PathBuf};

use crate::strings::Text;
use crate::theme::{Theme, Token};
use eframe::egui::{self, RichText, Ui};
use qs_install::Title;
use qs_templates::Template;
use qs_workbench::game_files::{Games, Starters};

/// What a click in the dialog asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NewProjectAction {
    /// Ask for the folder and make a project of this template there.
    Make(Template),
    /// Ask for the install folder of this title, and keep it (PRJ-3.14).
    ChooseInstall(Title),
    /// Close the dialog and make nothing.
    Close,
}

/// The install each title plays from (PRJ-3.14): the folder chosen for it, else the first
/// install found; `None` when there is neither.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Installs {
    /// Quake's: the original game's, the rerelease's and QuakeWorld's.
    pub(crate) quake: Option<PathBuf>,
    /// Hexen II's.
    pub(crate) hexen2: Option<PathBuf>,
}

impl Installs {
    /// The install `title` plays from.
    pub(crate) fn of(&self, title: Title) -> Option<&Path> {
        match title {
            Title::Quake => self.quake.as_deref(),
            Title::Hexen2 => self.hexen2.as_deref(),
        }
    }
}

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
        /// The add-on starters offered: those whose add-on the game data's rerelease holds.
        add_ons: Vec<Template>,
        /// The install each title plays from.
        installs: Installs,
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

    /// Shows the dialog for what the game data offers, `starters`, and the `installs` each
    /// title plays from: the template for its games chosen, and its add-on starters offered.
    pub(crate) fn open(&mut self, starters: Starters, installs: Installs) {
        *self = Self::Shown {
            chosen: Self::preselected(starters.games),
            add_ons: starters.add_ons,
            installs,
        };
    }

    /// Shows `installs` as the ones each title plays from, while the dialog is shown.
    pub(crate) fn set_installs(&mut self, new: Installs) {
        if let Self::Shown { installs, .. } = self {
            *installs = new;
        }
    }

    /// Draws the dialog over the app while it shows, as a modal: the window behind takes no
    /// click and no key until it is answered. Cancel, Escape, a click outside it and Choose
    /// Folder hide it; Choose Folder returns the template to make a project of, and a Change
    /// or Choose under a game the title whose install to choose, leaving it shown.
    pub(crate) fn show(&mut self, ctx: &egui::Context, theme: &Theme) -> Option<NewProjectAction> {
        let Self::Shown {
            chosen,
            add_ons,
            installs,
        } = self
        else {
            return None;
        };
        let modal = egui::Modal::new(egui::Id::unique(Text::NewProjectHeading)).show(ctx, |ui| {
            theme.heading(ui, Text::NewProjectHeading);
            ui.add_space(theme.space(1));
            theme.body(ui, chosen, add_ons, installs)
        });
        let action = if modal.should_close() {
            Some(NewProjectAction::Close)
        } else {
            modal.inner
        };
        match action? {
            NewProjectAction::Make(template) => {
                *self = Self::Hidden;
                Some(NewProjectAction::Make(template))
            }
            NewProjectAction::ChooseInstall(title) => Some(NewProjectAction::ChooseInstall(title)),
            NewProjectAction::Close => {
                *self = Self::Hidden;
                None
            }
        }
    }
}

/// The games the dialog offers, in its order: each one's starter, its name, what it starts
/// from and the title whose install it plays from.
const GAMES: [(Template, Text, Text, Title); 4] = [
    (
        Template::Id1,
        Text::GameOriginal,
        Text::GameOriginalFrom,
        Title::Quake,
    ),
    (
        Template::Rerelease,
        Text::GameRerelease,
        Text::GameRereleaseFrom,
        Title::Quake,
    ),
    (
        Template::QuakeWorld,
        Text::GameQuakeWorld,
        Text::GameQuakeWorldFrom,
        Title::Quake,
    ),
    (
        Template::Hexen2,
        Text::GameHexen2,
        Text::GameHexen2From,
        Title::Hexen2,
    ),
];

/// The game of the dialog `template` is marked under: the rerelease for its add-ons.
const fn game_of(template: Template) -> Template {
    match template {
        Template::Rerelease
        | Template::Hipnotic
        | Template::Rogue
        | Template::Mg1
        | Template::Mg3
        | Template::Ctf => Template::Rerelease,
        Template::Id1 | Template::QuakeWorld | Template::Hexen2 => template,
    }
}

impl Theme {
    /// The dialog's body: the four games, the one of `chosen` marked, each with what it starts
    /// from and the install of `installs` it plays from, with a button to change it; under the
    /// rerelease while it is marked, `add_ons` with the game alone, when there are any; and its
    /// buttons. A click on a button returns what it asks for.
    pub(crate) fn body(
        &self,
        ui: &mut Ui,
        chosen: &mut Template,
        add_ons: &[Template],
        installs: &Installs,
    ) -> Option<NewProjectAction> {
        let muted = self.color(Token::TextMuted);
        let mut action = None;
        ui.label(Text::NewProjectWhich.get());
        ui.add_space(self.space(1));
        for (game, name, from, title) in GAMES {
            // Clicking the rerelease again keeps the add-on chosen.
            if ui.radio(game_of(*chosen) == game, name.get()).clicked() && game_of(*chosen) != game
            {
                *chosen = game;
            }
            ui.indent(name.get(), |ui| {
                ui.label(RichText::new(from.get()).small().color(muted));
                ui.horizontal(|ui| {
                    let (place, button) = match installs.of(title) {
                        Some(folder) => (
                            format!("{} {}", Text::PlaysFrom.get(), folder.display()),
                            Text::ChangeInstall,
                        ),
                        None => (Text::NoInstallFound.get().to_owned(), Text::ChooseInstall),
                    };
                    ui.label(RichText::new(place).small().color(muted));
                    if ui
                        .small_button(button.get())
                        .on_hover_text(title.name())
                        .clicked()
                    {
                        action = Some(NewProjectAction::ChooseInstall(title));
                    }
                });
                if game != Template::Rerelease
                    || game_of(*chosen) != Template::Rerelease
                    || add_ons.is_empty()
                {
                    return;
                }
                ui.add_space(self.space(1));
                ui.label(Text::NewProjectBuiltOn.get());
                ui.radio_value(
                    chosen,
                    Template::Rerelease,
                    Text::built_on(Template::Rerelease).get(),
                );
                for &template in add_ons {
                    ui.radio_value(chosen, template, Text::built_on(template).get());
                }
                ui.label(RichText::new(Text::AddOnFrom.get()).small().color(muted));
            });
        }
        ui.add_space(self.space(2));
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
