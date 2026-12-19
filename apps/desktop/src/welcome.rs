// SPDX-License-Identifier: GPL-3.0-or-later

//! The Welcome page: what the centre shows while no project is open, as Zed's welcome tab and
//! TrenchBroom's welcome window do. It gives the three steps from a first launch to a running
//! mod: Quake's files, a project, Play.

use std::path::PathBuf;

use eframe::egui::{self, RichText, Ui};
use qs_workbench::game_files::GameFiles;

use crate::features::LeftAction;
use crate::game_guide;
use crate::project;
use crate::strings::Text;
use crate::theme::{Theme, Token};

/// The widest the page's column is drawn, in points.
const PAGE_WIDTH: f32 = 520.0;
/// The side the app's icon is drawn at, in points.
const ICON_SIDE: f32 = 56.0;
/// The step of the spacing scale between the page's parts.
const GAP: usize = 4;
/// The share of the room left beside the column that goes to each side.
const HALF: f32 = 0.5;

/// What a click on the page asks for.
pub(crate) enum WelcomeAction {
    /// Open the guide to the game's files.
    GameFiles,
    /// Open the Play Installed Game dialog (L-247).
    PlayInstalled,
    /// Open or make a project, as the Project panel does.
    Project(LeftAction),
    /// Open the command palette.
    Palette,
    /// Open the user guide on the website.
    UserGuide,
}

/// What the page draws from.
pub(crate) struct Page<'a> {
    /// The app's icon, when it decoded.
    pub(crate) icon: Option<egui::TextureId>,
    /// What the game folder, or the first install found, holds; `None` before it was looked
    /// for.
    pub(crate) files: Option<&'a GameFiles>,
    /// The projects opened most recently, the latest first.
    pub(crate) recent: &'a [PathBuf],
    /// Why the project last asked for did not open or was not made.
    pub(crate) error: Option<&'a str>,
    /// Play's key, as the system writes it; `None` when it has none.
    pub(crate) play_key: Option<String>,
    /// The command palette's key, as the system writes it.
    pub(crate) palette_key: String,
}

/// A label a screen reader reads as a heading, by its text, as the panels' headings are.
fn heading(ui: &mut Ui, text: Text, rich: RichText) {
    let response = ui.label(rich);
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_role(egui::accesskit::Role::Heading);
        node.set_label(text.get());
    });
}

impl Theme {
    /// A step's number and title.
    fn step(&self, ui: &mut Ui, number: Text, title: Text) {
        ui.add_space(self.space(GAP));
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(number.get())
                    .strong()
                    .color(self.color(Token::Accent)),
            );
            heading(ui, title, RichText::new(title.get()).strong());
        });
    }

    /// The first step: what was found of the game, the way to its guide, and the way to play
    /// an install with no project.
    fn game_step(&self, ui: &mut Ui, files: Option<&GameFiles>) -> Option<WelcomeAction> {
        self.step(ui, Text::WelcomeFirst, Text::WelcomeGame);
        let muted = self.color(Token::TextMuted);
        if let Some(files) = files {
            let colour = if files.state.plays() {
                self.color(Token::StatusOk)
            } else {
                self.color(Token::StatusWarn)
            };
            ui.label(RichText::new(game_guide::summary(files.state).get()).color(colour));
            if let Some(folder) = &files.folder {
                ui.label(
                    RichText::new(folder.display().to_string())
                        .small()
                        .color(muted),
                );
            }
            ui.label(RichText::new(Text::GameInPlace.get()).small().color(muted));
        } else {
            ui.label(RichText::new(Text::WelcomeGameWhy.get()).color(muted));
        }
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button(Text::WelcomeGameButton.get()).clicked() {
                action = Some(WelcomeAction::GameFiles);
            }
            if ui.button(Text::PlayInstalledMenu.get()).clicked() {
                action = Some(WelcomeAction::PlayInstalled);
            }
        });
        action
    }
}

impl Page<'_> {
    /// The second step: a new project, a folder to open, why the last one asked
    /// for did not open, and the recent projects.
    fn project_step(&self, ui: &mut Ui, theme: &Theme) -> Option<WelcomeAction> {
        let recent = self.recent;
        theme.step(ui, Text::WelcomeSecond, Text::WelcomeProject);
        let muted = theme.color(Token::TextMuted);
        ui.label(RichText::new(Text::WelcomeProjectHow.get()).color(muted));
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button(Text::NewProjectMenu.get()).clicked() {
                action = Some(LeftAction::New);
            }
            if ui.button(Text::OpenFolderButton.get()).clicked() {
                action = Some(LeftAction::OpenFolder);
            }
        });
        if let Some(error) = self.error {
            ui.add(
                egui::Label::new(RichText::new(error).color(theme.color(Token::StatusError)))
                    .wrap(),
            );
        }
        if !recent.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(Text::RecentProjects.get())
                        .small()
                        .color(muted),
                );
                for folder in recent {
                    if let Some(chosen) = project::recent_row(ui, folder) {
                        action = Some(chosen);
                    }
                }
            });
        }
        action.map(WelcomeAction::Project)
    }

    /// The page's column; a click returns what it asks for.
    fn column(&self, ui: &mut Ui, theme: &Theme) -> Option<WelcomeAction> {
        let muted = theme.color(Token::TextMuted);
        ui.horizontal(|ui| {
            if let Some(icon) = self.icon {
                let side = egui::Vec2::splat(ICON_SIDE);
                ui.add(egui::Image::new((icon, side)).alt_text(Text::AboutIcon.get()));
            }
            ui.vertical(|ui| {
                heading(
                    ui,
                    Text::WelcomeTitle,
                    RichText::new(Text::WelcomeTitle.get()).heading(),
                );
                ui.label(RichText::new(Text::WelcomeTagline.get()).color(muted));
            });
        });
        let mut action = theme.game_step(ui, self.files);
        action = self.project_step(ui, theme).or(action);
        theme.step(ui, Text::WelcomeThird, Text::WelcomePlay);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(Text::WelcomePlayHow.get()).color(muted));
            if let Some(key) = &self.play_key {
                ui.label(RichText::new(key).monospace());
            }
        });
        ui.add_space(theme.space(GAP));
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.link(Text::WelcomePalette.get()).clicked() {
                action = Some(WelcomeAction::Palette);
            }
            ui.label(RichText::new(&self.palette_key).monospace().color(muted));
            ui.add_space(theme.space(GAP));
            if ui.link(Text::WelcomeGuide.get()).clicked() {
                action = Some(WelcomeAction::UserGuide);
            }
        });
        action
    }

    /// The page, its column centred in the room it is given and scrolled when that is too short;
    /// a click returns what it asks for.
    pub(crate) fn page(&self, ui: &mut Ui, theme: &Theme) -> Option<WelcomeAction> {
        let mut action = None;
        egui::Frame::NONE
            .fill(theme.color(Token::SurfaceEditor))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let room = ui.available_rect_before_wrap();
                        let width = PAGE_WIDTH.min(room.width());
                        let corner = egui::pos2(
                            room.left() + (room.width() - width) * HALF,
                            room.top() + theme.space(GAP),
                        );
                        let size = egui::vec2(width, room.height());
                        let mut inside = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(egui::Rect::from_min_size(corner, size))
                                .layout(egui::Layout::top_down(egui::Align::Min)),
                        );
                        action = self.column(&mut inside, theme);
                        ui.advance_cursor_after_rect(inside.min_rect());
                    });
            });
        action
    }
}

#[cfg(test)]
mod tests;
