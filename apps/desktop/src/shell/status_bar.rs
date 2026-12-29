// SPDX-License-Identifier: GPL-3.0-or-later

//! The status bar: the panels' buttons, the counts of problems, the edits waiting for review and the
//! game's state.

use super::centre::BAR_MARGIN;
use eframe::egui;
use eframe::egui::{Button, Id, RichText, Ui, accesskit};
use qs_commands::Precondition;
use qs_layout::{DockPanel, Docks, MovePanelParams, Panel, ShowPanelParams, WhenShown};
use qs_workbench::PlayState;

use super::Shell;
use super::area::{Area, CentreTab, name_area};
use crate::features::{ShellRequest, panel_command, panel_icon, panel_topic};
use crate::icons::{Icon, Toggled};
use crate::map::feature::MapFeature;
use crate::project;
use crate::strings::{Text, icon_hint, panel_button, review_waiting};
use crate::theme::Token;

/// What a click in the status bar asked for (P7-15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StatusAsk {
    /// Show this panel, or hide its dock when it shows already.
    Show(DockPanel),
    /// Move this panel to that dock.
    Move(DockPanel, Panel),
    /// Open the first edit waiting for review (P7-18).
    Review,
    /// Show the Problems panel, which lists what the counts count (L-44).
    Problems,
    /// Show the later release and how to get it (P4-19).
    Update,
}

/// Writes `text` in the status bar. What the bar says is read, not typed in or copied: the
/// pointer over it is the arrow, not the text cursor (L-44).
fn say(ui: &mut Ui, text: &str, colour: egui::Color32) {
    ui.add(egui::Label::new(RichText::new(text).small().color(colour)).selectable(false));
}

impl Shell {
    /// Does what a click on the status bar asked for.
    pub(super) fn answer_status(&mut self, asked: Option<StatusAsk>) {
        match asked {
            Some(StatusAsk::Show(panel)) => {
                let params = ShowPanelParams {
                    panel,
                    when_shown: WhenShown::Hide,
                };
                let _: Option<Docks> = self.run(qs_layout::SHOW_PANEL, &params);
            }
            Some(StatusAsk::Move(panel, dock)) => {
                let params = MovePanelParams { panel, dock };
                let _: Option<Docks> = self.run(qs_layout::MOVE_PANEL, &params);
            }
            Some(StatusAsk::Review) => self.open_review(),
            Some(StatusAsk::Problems) => {
                // Shown, and kept when it shows already: the counts are no toggle.
                let params = ShowPanelParams {
                    panel: DockPanel::Problems,
                    when_shown: WhenShown::Keep,
                };
                let _: Option<Docks> = self.run(qs_layout::SHOW_PANEL, &params);
            }
            Some(StatusAsk::Update) => self.update.open(),
            None => {}
        }
    }

    /// The status bar: the panels' buttons, as Zed's, and the problems and the game's state;
    /// what a click on a panel's button, or its menu, asked for.
    pub(super) fn status_bar(&self, ui: &mut Ui) -> Option<StatusAsk> {
        let theme = &self.theme;
        let mut asked = None;
        egui::Panel::bottom(Id::unique(Area::StatusBar))
            .exact_size(theme.size.status_bar)
            .frame(
                egui::Frame::NONE
                    .fill(theme.color(Token::SurfaceChrome))
                    .inner_margin(egui::Margin::symmetric(BAR_MARGIN, 0)),
            )
            .show(ui, |ui| {
                name_area(ui, accesskit::Role::Status, Text::StatusBar);
                ui.horizontal_centered(|ui| {
                    // Zed's order: the left dock's panels first, the right and bottom docks'
                    // at the far end.
                    asked = self.panel_buttons(ui, Panel::Left);
                    ui.separator();
                    asked = self.problem_counts(ui).or(asked);
                    asked = self.review_item(ui).or(asked);
                    self.game_state(ui);
                    self.export_item(ui);
                    if self.update.status_item(ui, theme) {
                        asked = Some(StatusAsk::Update);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        for dock in [Panel::Right, Panel::Bottom] {
                            // Drawn whatever was asked already: the call draws the buttons.
                            let buttons = self.panel_buttons(ui, dock);
                            asked = asked.or(buttons);
                        }
                    });
                });
            });
        asked
    }

    /// How many errors and warnings the project has, each a button, as Zed's and VS Code's
    /// counts are: it shows the problems.
    fn problem_counts(&self, ui: &mut Ui) -> Option<StatusAsk> {
        let mut asked = None;
        let muted = self.theme.color(Token::TextMuted);
        let (errors, warnings) = project::counts(self.workbench().problems());
        for (icon, value, name) in [
            (Icon::Error, errors, Text::ErrorCount),
            (Icon::Warning, warnings, Text::WarningCount),
        ] {
            let text = RichText::new(icon.beside(&value.to_string()))
                .small()
                .color(muted);
            // Read as its name and number, not the icon's character.
            let response = ui
                .add(Button::new(text).frame(false))
                .on_hover_text(name.get())
                .accessible_name(format!("{} {value}", name.get()));
            if response.clicked() {
                asked = Some(StatusAsk::Problems);
            }
        }
        asked
    }

    /// How many edits wait for review, while any does (P7-18).
    fn review_item(&self, ui: &mut Ui) -> Option<StatusAsk> {
        let waiting = self.workbench().waiting();
        let in_map = self.features.map.map_editor.review().waiting();
        let edits = waiting.hunks.saturating_add(in_map);
        if edits == 0 {
            return None;
        }
        let files = waiting.files.saturating_add(usize::from(in_map > 0));
        let text = RichText::new(review_waiting(edits, files))
            .small()
            .color(self.theme.color(Token::Accent));
        let item = ui
            .add(Button::new(text).frame(false))
            .on_hover_text(Text::ReviewWaitingHint.get());
        item.clicked().then_some(StatusAsk::Review)
    }

    /// Whether the game runs.
    fn game_state(&self, ui: &mut Ui) {
        let running = match self.session.context().preview.state() {
            PlayState::Stopped => Text::PreviewStopped,
            PlayState::Playing => Text::PreviewRunning,
            PlayState::Paused => Text::PreviewPaused,
            PlayState::NotAnswering => Text::PreviewNotAnswering,
        };
        say(ui, running.get(), self.theme.color(Token::TextMuted));
    }

    /// Where the last export's zip is, or why there is none.
    fn export_item(&self, ui: &mut Ui) {
        match &self.features.project.export_note {
            Some(Ok(path)) => {
                let text = format!("{} {}", Text::ExportedTo.get(), path.display());
                say(ui, &text, self.theme.color(Token::TextMuted));
            }
            Some(Err(why)) => say(ui, why, self.theme.color(Token::StatusError)),
            None => {}
        }
    }

    /// Opens the first edit waiting for review (P7-18): the file of the first staged hunk at
    /// its line, or the map view when only the open map's edits wait.
    fn open_review(&mut self) {
        if let Some((path, line)) = self.session.context().workbench.waiting().first {
            let line = u32::try_from(line).unwrap_or(u32::MAX);
            self.request(ShellRequest::ShowLine { path, line });
        } else if self.features.map.map_editor.review().waiting() > 0 {
            self.centre_tab = CentreTab::Map;
        }
    }

    /// Opens the first edit waiting for review when edits begin to wait and the built-in
    /// agent, whose panel lists its own, is not at work: another agent's, staged through the
    /// app's socket, which a person would otherwise not know of (P7-18).
    pub(super) fn follow_review(&mut self) {
        // The open map's edits are read here too: the Map tab reads them only while it shows.
        if self.centre_tab != CentreTab::Map {
            self.with_map(MapFeature::refresh_map_review);
        }
        let waiting = self.session.context().workbench.waiting().hunks;
        let waiting = waiting.saturating_add(self.features.map.map_editor.review().waiting());
        let began = self.review_seen == 0 && waiting > 0;
        self.review_seen = waiting;
        // A game being played in its tab is not taken from its player: the count says so.
        let playing = self.centre_tab == CentreTab::Game;
        if began && !playing && self.features.agent.panel.running() == 0 {
            self.open_review();
        }
    }

    /// The status-bar buttons of `dock`'s panels, each on while its panel shows; a click shows
    /// the panel or hides the dock, and its menu moves it to another dock (P7-15).
    fn panel_buttons(&self, ui: &mut Ui, dock: Panel) -> Option<StatusAsk> {
        let layout = self.layout();
        let docks = layout.docks;
        let open = layout.panel(dock).visible;
        let mut asked = None;
        for panel in docks.panels(dock) {
            let (title, _) = panel_topic(panel);
            let state = if open && docks.shown(dock) == Some(panel) {
                Toggled::On
            } else {
                Toggled::Off
            };
            let name = panel_button(title.get());
            // A panel whose command needs a project waits for one (L-116); one that needs the
            // game opens, to say so and keep its breakpoints. A panel shown already, from a
            // saved layout, stays a click away from hiding its dock.
            let needs_project = panel_command(panel)
                .and_then(|id| self.unmet_precondition(id))
                .filter(|&unmet| unmet == Precondition::Project && state == Toggled::Off);
            let response = ui
                .add_enabled_ui(needs_project.is_none(), |ui| {
                    panel_icon(panel).toggle_named(ui, state, &name, Text::PanelButtonHint.get())
                })
                .inner;
            let response = match needs_project {
                Some(unmet) => {
                    response.on_disabled_hover_text(icon_hint(&name, Text::unmet(unmet).get()))
                }
                None => response,
            };
            if response.clicked() {
                asked = Some(StatusAsk::Show(panel));
            }
            response.context_menu(|ui| {
                for (to, text) in [
                    (Panel::Left, Text::MoveToLeftDock),
                    (Panel::Right, Text::MoveToRightDock),
                    (Panel::Bottom, Text::MoveToBottomDock),
                ] {
                    if to != dock && ui.button(text.get()).clicked() {
                        asked = Some(StatusAsk::Move(panel, to));
                        ui.close();
                    }
                }
            });
        }
        asked
    }
}
