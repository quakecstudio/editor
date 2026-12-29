// SPDX-License-Identifier: GPL-3.0-or-later

//! The centre of the window: its tabs and the one shown.

use std::path::{Path, PathBuf};

use eframe::egui;
use eframe::egui::{Button, Layout as EguiLayout, RichText, Sense, Ui, accesskit};
use qs_layout::GamePlace;
use qs_workbench::tools::PROJECT_SEARCH;
use qs_workbench::{CLOSE_FILE, CloseFileParams, OpenFile, PLAY};

use super::Shell;
use super::area::{CentreTab, FocusNow};
use crate::features::{Commands, FeatureAction};
use crate::help::{GUIDE, Topic};
use crate::project::Jump;
use crate::strings::Text;
use crate::theme::{Theme, Token};
use crate::welcome::WelcomeAction;
use crate::{keymap, welcome};

/// The margin at each end of the tab bar and the status bar, in points.
pub(super) const BAR_MARGIN: i8 = 8;

/// How far down the map tab its words stand with no map open: this part of its height.
const EMPTY_MAP_DROP: f32 = 3.0;

/// Whether any file is open in the centre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpenFiles {
    /// None is.
    None,
    /// At least one is.
    Some,
}

impl OpenFiles {
    /// The centre's tabs beside the files': the editor's own tab only when no file is open.
    const fn centre_tabs(self) -> &'static [(CentreTab, Text)] {
        if let Self::None = self {
            &[
                (CentreTab::Editor, Text::Editor),
                (CentreTab::Search, Text::ProjectSearch),
                (CentreTab::Game, Text::Game),
                (CentreTab::Map, Text::Map),
            ]
        } else {
            &[
                (CentreTab::Search, Text::ProjectSearch),
                (CentreTab::Game, Text::Game),
                (CentreTab::Map, Text::Map),
            ]
        }
    }
}

/// What a click on a file's tab asks for.
enum TabAction {
    /// Show the file in the editor.
    Show(PathBuf),
    /// Close its tab.
    Close(PathBuf),
}

/// Whether a file's text is saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Saved {
    /// It is.
    Saved,
    /// It has unsaved changes.
    Unsaved,
}

/// Whether a file's tab is the one shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Shown {
    /// It is.
    Shown,
    /// Another is, or a centre tab.
    Hidden,
}

/// Whether a file has edits waiting for review.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Review {
    /// Hunks of it wait.
    Waiting,
    /// None do.
    None,
}

impl Theme {
    /// A file's tab: its name, a dot when it is unsaved, a mark when edits of it wait for review,
    /// and a button that closes it.
    fn file_tab(
        &self,
        ui: &mut Ui,
        path: &Path,
        (saved, review): (Saved, Review),
        shown: Shown,
    ) -> Option<TabAction> {
        let name = path
            .file_name()
            .map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy());
        let mut label = name.into_owned();
        if saved == Saved::Unsaved {
            label = format!("{label} {}", Text::UnsavedMark.get());
        }
        if review == Review::Waiting {
            label = format!("{label} {}", Text::ReviewMark.get());
        }
        let mut action = None;
        let tab = ui
            .selectable_label(shown == Shown::Shown, label)
            .on_hover_text(path.to_string_lossy());
        // A screen reader says it is a tab, not one more button; the tree's row is the button.
        ui.ctx().accesskit_node_builder(tab.id, |node| {
            node.set_role(accesskit::Role::Tab);
        });
        if tab.clicked() {
            action = Some(TabAction::Show(path.to_path_buf()));
        }
        // The close button keeps its place and shows on hover, as Zed's default
        // `show_close_button: "hover"` does, so the tabs do not move under the pointer.
        let close =
            Button::new(RichText::new(Text::Remove.get()).color(egui::Color32::TRANSPARENT))
                .frame(false);
        let close = ui.add(close).on_hover_text(Text::CloseTabHint.get());
        if tab.hovered() || close.hovered() {
            ui.painter().text(
                close.rect.center(),
                egui::Align2::CENTER_CENTER,
                Text::Remove.get(),
                egui::FontId::default(),
                self.color(Token::TextMuted),
            );
        }
        if close.clicked() {
            action = Some(TabAction::Close(path.to_path_buf()));
        }
        action
    }
}

impl Shell {
    /// Draws the Search tab: the multibuffer, and does what it asked for (P4-33).
    fn search_tab(&mut self, ui: &mut Ui) {
        let theme = &self.theme;
        let root = self
            .session
            .context()
            .workbench
            .root()
            .map(Path::to_path_buf);
        let asked = egui::Frame::NONE
            .fill(theme.color(Token::SurfaceEditor))
            .inner_margin(theme.space(2))
            .show(ui, |ui| {
                self.features
                    .editors
                    .multibuffer
                    .multibuffer_ui(ui, theme, root.as_deref())
            })
            .inner;
        if let Some(action) = asked {
            self.multibuffer_action(action);
            ui.ctx().request_repaint();
        }
    }

    /// Draws the centre: its tabs and the one shown. When `focus` says to take it, the editor
    /// takes the keyboard, or the shown tab when no file is open or another tab is shown.
    pub(super) fn centre(&mut self, ui: &mut Ui, focus: FocusNow) {
        self.sync_editor();
        // ADR-0028: the game goes on while another tab is shown; popped out, its own window
        // runs it (L-73).
        if self.centre_tab != CentreTab::Game && self.layout().game_place != GamePlace::Popped {
            self.game.slot.run_hidden(ui);
        }
        self.follow_map(ui.ctx());
        self.cover_characters(ui.ctx());
        self.tab_bar(ui, focus);
        self.editor_request(ui.ctx());
        self.refresh_inlays();
        self.outline_panel(ui);
        self.second_pane(ui);
        let shown = match self.centre_tab {
            CentreTab::Editor => self.code_editor(ui) || self.welcome(ui),
            CentreTab::Map => self.map_tab(ui) || self.compiled_map(ui),
            CentreTab::Search => {
                self.search_tab(ui);
                true
            }
            CentreTab::Game => {
                self.layout().game_place != GamePlace::Popped && self.game.slot.ui(ui)
            }
        };
        if !shown {
            self.empty_tab(ui);
        }
    }

    /// The tabs above the centre: each open file's, then the editor's while no file is open,
    /// Search, Game and Map; and what a click on one asks for.
    fn tab_bar(&mut self, ui: &mut Ui, focus: FocusNow) {
        let editor_shown =
            self.centre_tab == CentreTab::Editor && self.features.editors.editor.is_some();
        let refocus = std::mem::take(&mut self.features.editors.multibuffer.refocus);
        if (focus == FocusNow::Take || refocus) && editor_shown {
            self.focus_editor(ui.ctx());
        }
        // The shown tab takes the keyboard where the editor does not.
        let focus = if editor_shown { FocusNow::Leave } else { focus };
        let mut chosen = None;
        egui::Frame::NONE
            .fill(self.theme.color(Token::SurfaceTabs))
            .inner_margin(egui::Margin::symmetric(BAR_MARGIN, 0))
            .show(ui, |ui| {
                ui.set_height(self.theme.size.tabs);
                ui.horizontal_centered(|ui| {
                    chosen = self.file_tabs(ui);
                    self.centre_tabs(ui, focus);
                    let topic = match self.centre_tab {
                        CentreTab::Editor => Topic::Editor,
                        CentreTab::Search => Topic::Search,
                        CentreTab::Game => Topic::Game,
                        CentreTab::Map => Topic::MapView,
                    };
                    topic.button(ui, &self.theme);
                });
            });
        match chosen {
            Some(TabAction::Show(path)) => {
                let offset = self.caret_in(&path);
                self.jump(Jump { path, offset });
            }
            Some(TabAction::Close(path)) => {
                let _: Option<()> = self.run(CLOSE_FILE, &CloseFileParams { path });
            }
            None => return,
        }
        self.sync_editor();
    }

    /// A tab for each open file; what a click on one asked for.
    fn file_tabs(&self, ui: &mut Ui) -> Option<TabAction> {
        let workbench = self.workbench();
        let open = workbench.open().map(OpenFile::path);
        let editing = self.centre_tab == CentreTab::Editor;
        let mut chosen = None;
        for path in workbench.tabs() {
            let shown = if editing && open == Some(path.as_path()) {
                Shown::Shown
            } else {
                Shown::Hidden
            };
            let saved = if workbench.is_unsaved(path) {
                Saved::Unsaved
            } else {
                Saved::Saved
            };
            let review = if workbench.awaits_review(path) {
                Review::Waiting
            } else {
                Review::None
            };
            let asked = self.theme.file_tab(ui, path, (saved, review), shown);
            chosen = asked.or(chosen);
        }
        chosen
    }

    /// The centre's own tabs beside the files'.
    fn centre_tabs(&mut self, ui: &mut Ui, focus: FocusNow) {
        // Search waits for a project, as `project.search` does (L-116).
        let search_unmet = self.unmet_precondition(PROJECT_SEARCH).map(Text::unmet);
        let files = if self.workbench().tabs().is_empty() {
            OpenFiles::None
        } else {
            OpenFiles::Some
        };
        for &(tab, text) in files.centre_tabs() {
            let unmet = search_unmet.filter(|_| tab == CentreTab::Search);
            let response = ui
                .add_enabled_ui(unmet.is_none(), |ui| {
                    ui.selectable_value(&mut self.centre_tab, tab, text.get())
                })
                .inner;
            let response = match unmet {
                Some(unmet) => response.on_disabled_hover_text(unmet.get()),
                None => response,
            };
            if focus == FocusNow::Take && self.centre_tab == tab {
                response.request_focus();
            }
        }
    }

    /// What a tab says when it has nothing to show; with a project open, the Map tab offers a
    /// level made for it (L-48).
    fn empty_tab(&mut self, ui: &mut Ui) {
        let popped = self.layout().game_place == GamePlace::Popped;
        let (fill, message) = match self.centre_tab {
            CentreTab::Editor => (Token::SurfaceEditor, Text::NoFileOpen),
            CentreTab::Game if popped && self.game.slot.runs() => {
                (Token::SurfaceViewport, Text::GamePoppedOut)
            }
            CentreTab::Game => (Token::SurfaceViewport, Text::GameStopped),
            CentreTab::Map => (Token::SurfaceViewport, Text::NoMap),
            CentreTab::Search => (Token::SurfaceEditor, Text::NoSearchMatch),
        };
        let offers_map = self.centre_tab == CentreTab::Map && self.workbench().root().is_some();
        let theme = &self.theme;
        let mut random_map = false;
        egui::Frame::NONE.fill(theme.color(fill)).show(ui, |ui| {
            let size = ui.available_size();
            let muted = theme.color(Token::TextMuted);
            if offers_map {
                ui.allocate_ui_with_layout(size, EguiLayout::top_down(egui::Align::Center), |ui| {
                    ui.add_space(size.y / EMPTY_MAP_DROP);
                    ui.label(RichText::new(message.get()).color(muted));
                    ui.add_space(theme.space(1));
                    random_map = ui.button(Text::NewRandomMapMenu.get()).clicked();
                    ui.label(
                        RichText::new(Text::NewRandomMapHow.get())
                            .small()
                            .color(muted),
                    );
                });
            } else {
                ui.allocate_ui_with_layout(
                    size,
                    EguiLayout::centered_and_justified(egui::Direction::TopDown),
                    |ui| {
                        ui.label(RichText::new(message.get()).color(muted));
                    },
                );
            }
            ui.allocate_response(egui::Vec2::ZERO, Sense::hover());
        });
        if random_map {
            self.new_random_map();
        }
    }

    /// The Welcome page, which the editor's tab shows while no project is open, and what a
    /// click on it asks for; false, with nothing drawn, while one is.
    fn welcome(&mut self, ui: &mut Ui) -> bool {
        if self.workbench().root().is_some() {
            return false;
        }
        let ctx = ui.ctx().clone();
        let icon = self.about.icon(&ctx).map(egui::TextureHandle::id);
        let play_key = self
            .settings
            .keymap
            .shortcut(PLAY)
            .map(|key| ctx.format_shortcut(&key));
        let mut commands = Commands::new(&mut self.session, &mut self.notice);
        let project = &mut self.features.project;
        let files = project.game_found(&mut commands).cloned();
        let page = welcome::Page {
            icon,
            files: files.as_ref(),
            recent: project.recent_projects(),
            error: project.error.as_deref(),
            play_key,
            palette_key: ctx.format_shortcut(&keymap::OPEN_PALETTE),
        };
        match page.page(ui, &self.theme) {
            Some(WelcomeAction::GameFiles) => self.show_game_guide(),
            Some(WelcomeAction::PlayInstalled) => self.ask_play_installed(),
            Some(WelcomeAction::Project(asked)) => self.apply(FeatureAction::Left(asked), &ctx),
            Some(WelcomeAction::Palette) => self.open_palette(),
            Some(WelcomeAction::UserGuide) => ctx.open_url(egui::OpenUrl::new_tab(GUIDE)),
            None => {}
        }
        true
    }
}
