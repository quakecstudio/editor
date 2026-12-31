// SPDX-License-Identifier: GPL-3.0-or-later

//! The Play Installed Game dialog (L-247): each install of Quake, the Quake rerelease and
//! Hexen II found on this machine, and under each its game folders by name, the base game,
//! the mission packs and add-ons, then the other mods. A click plays one with no project,
//! through `game.play_installed`, where Play's game runs (ADR-0028). Steam and GOG Galaxy start
//! an owned game in one click; the rerelease's Add-Ons menu and Quake Injector list the game
//! folders an install holds and start one.

use eframe::egui::{self, RichText, Ui};
use qc_progs::Engine;
use qs_workbench::installed::FolderKind;
use qs_workbench::{InstalledGame, InstalledPlay};

use crate::strings::Text;
use crate::theme::{Theme, Token};

/// The dialog: hidden, or shown with the games found and the map typed so far.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum PlayInstalled {
    /// Not shown.
    #[default]
    Hidden,
    /// Shown, over the app.
    Shown {
        /// The games of every install found.
        games: Vec<InstalledGame>,
        /// How the game clicked starts.
        start: Start,
    },
}

/// How a game clicked in the dialog starts, as its fields say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Start {
    /// The map to start on; the game's own first map when empty.
    pub(crate) map: String,
    /// The engine to play it as; the one its program was made for when `None` (ENGT-6).
    pub(crate) engine: Option<Engine>,
}

impl Start {
    /// Draws the engine picker, with each engine that one of `games` offers (ENGT-6.8).
    fn engine_picker(&mut self, ui: &mut Ui, games: &[InstalledGame]) {
        let label = Text::PlayInstalledEngine.get();
        ui.label(label);
        let made_for = Text::PlayInstalledEngineMadeFor.get();
        let picker = egui::ComboBox::from_id_salt(Text::PlayInstalledEngine)
            .selected_text(self.engine.map_or(made_for, Engine::name))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.engine, None, made_for);
                for engine in Engine::ALL {
                    if games.iter().any(|game| game.offers(engine)) {
                        ui.selectable_value(&mut self.engine, Some(engine), engine.name());
                    }
                }
            });
        picker.response.accessible_name(label);
    }
}

impl PlayInstalled {
    /// Shows the dialog for `games`, the games of every install found.
    pub(crate) fn open(&mut self, games: Vec<InstalledGame>) {
        *self = Self::Shown {
            games,
            start: Start::default(),
        };
    }

    /// Draws the dialog over the app while it shows, as a modal. A click on a game hides it and
    /// returns what to play; Cancel, Escape and a click outside it hide it.
    pub(crate) fn show(&mut self, ctx: &egui::Context, theme: &Theme) -> Option<InstalledPlay> {
        let Self::Shown { games, start } = self else {
            return None;
        };
        let modal =
            egui::Modal::new(egui::Id::unique(Text::PlayInstalledHeading)).show(ctx, |ui| {
                theme.heading(ui, Text::PlayInstalledHeading);
                ui.add_space(theme.space(1));
                theme.installed_body(ui, games, start)
            });
        let chosen = match modal.inner {
            Some(Chosen::Play(play)) => Some(play),
            Some(Chosen::Close) => None,
            None if modal.should_close() => None,
            None => return None,
        };
        *self = Self::Hidden;
        chosen
    }
}

/// What a click in the dialog's body asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Chosen {
    /// Play this.
    Play(InstalledPlay),
    /// Close the dialog and play nothing.
    Close,
}

impl Theme {
    /// The dialog's body: why it is there, then each of `games` by name with its base
    /// directory, a button for the game itself, one for each mission pack and add-on, named as
    /// published, and one for each other mod, by its folder's name; the map to start on; the
    /// engine to play it as; and Cancel. A game that does not offer the engine chosen has its
    /// buttons disabled. A click on a button returns what it asks for.
    pub(crate) fn installed_body(
        &self,
        ui: &mut Ui,
        games: &[InstalledGame],
        start: &mut Start,
    ) -> Option<Chosen> {
        let muted = self.color(Token::TextMuted);
        let mut chosen = None;
        ui.label(RichText::new(Text::PlayInstalledWhy.get()).color(muted));
        if games.is_empty() {
            ui.add_space(self.space(1));
            ui.label(Text::PlayInstalledNone.get());
        }
        let play = |game: &InstalledGame, folder: Option<&str>, start: &Start| {
            Chosen::Play(InstalledPlay {
                install: game.install.clone(),
                release: game.release,
                folder: folder.map(str::to_owned),
                map: Some(start.map.trim())
                    .filter(|map| !map.is_empty())
                    .map(str::to_owned),
                engine: start.engine,
            })
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            for game in games {
                ui.add_space(self.space(1));
                ui.label(RichText::new(Text::release(game.release).get()).strong());
                ui.label(
                    RichText::new(game.base.display().to_string())
                        .small()
                        .color(muted),
                );
                let playable = start.engine.is_none_or(|engine| game.offers(engine));
                ui.push_id(&game.base, |ui| {
                    if !playable {
                        ui.disable();
                    }
                    ui.indent("folders", |ui| {
                        if ui.button(Text::PlayInstalledBase.get()).clicked() {
                            chosen = Some(play(game, None, start));
                        }
                        for (kind, heading) in [
                            (FolderKind::AddOn, Text::PlayInstalledAddOns),
                            (FolderKind::Mod, Text::PlayInstalledMods),
                        ] {
                            let mut folders = game
                                .folders
                                .iter()
                                .filter(|folder| folder.kind == kind)
                                .peekable();
                            if folders.peek().is_none() {
                                continue;
                            }
                            ui.label(RichText::new(heading.get()).small().color(muted));
                            ui.horizontal_wrapped(|ui| {
                                for folder in folders {
                                    let name = Text::add_on(&folder.name)
                                        .filter(|_| kind == FolderKind::AddOn)
                                        .map_or(folder.name.as_str(), |text| text.get());
                                    if ui.button(name).on_hover_text(&folder.name).clicked() {
                                        chosen = Some(play(game, Some(&folder.name), start));
                                    }
                                }
                            });
                        }
                    });
                });
            }
        });
        ui.add_space(self.space(2));
        ui.horizontal(|ui| {
            ui.label(Text::PlayInstalledMap.get());
            ui.add(
                egui::TextEdit::singleline(&mut start.map)
                    .hint_text(Text::PlayInstalledMapHint.get()),
            );
        });
        ui.horizontal(|ui| start.engine_picker(ui, games));
        ui.add_space(self.space(1));
        if ui.button(Text::PaletteCancel.get()).clicked() {
            chosen = Some(Chosen::Close);
        }
        chosen
    }
}

#[cfg(test)]
mod tests;
