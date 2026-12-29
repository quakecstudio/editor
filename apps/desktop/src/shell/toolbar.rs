// SPDX-License-Identifier: GPL-3.0-or-later

//! The toolbar: Play and its options, the host, the layout and search.

use std::path::Path;

use eframe::egui;
use eframe::egui::{Align, Button, Id, Layout as EguiLayout, RichText, Ui, accesskit};
use qs_layout::{GamePlace, Panel};
use qs_workbench::export::PROJECT_EXPORT;
use qs_workbench::{
    GameOptions, PAUSE, PLAY, PlayState, PreviewStatus, RELOAD, RESTART, RESUME, ReloadParams,
    SET_GAME, STEP, STOP, SetGameParams,
};

use super::Shell;
use super::area::{Area, MenuPlace, name_area};
use super::error::ShellError;
use super::workspace::Workspace;
use crate::help::Topic;
use crate::icons::Icon;
use crate::keymap;
use crate::map::feature::MapFeature;
use crate::project::ProjectFeature;
use crate::strings::Text;
use crate::theme::{Theme, Token};

/// What a click on the toolbar asked for.
#[derive(Clone, Debug, PartialEq)]
enum ToolbarAsk {
    /// Run a command of the play loop.
    Control(&'static str),
    /// Play this game from now on.
    Game(GameOptions),
    /// Build and play this module from now on.
    Module(String),
    /// Run a command of the window.
    Run(&'static str),
    /// Show or hide a dock.
    Toggle(Panel),
    /// Open the guide to the game's files.
    GameGuide,
    /// Export the mod.
    Export,
    /// Open the command palette.
    Palette,
}

impl Theme {
    /// The toolbar's play controls for the game's `state`: the command a click chose, if any.
    /// Play starts a stopped game and stops a running one; Pause pauses it and shows it paused;
    /// Resume takes Play's place while paused; Step and Restart map need a running game. A
    /// stopped game's Play is disabled while it cannot run, its tooltip `unmet`, why (UI-25).
    fn play_controls(
        &self,
        ui: &mut Ui,
        state: PlayState,
        unmet: Option<Text>,
    ) -> Option<&'static str> {
        let mut chosen = None;
        let (icon, text, id) = match state {
            PlayState::Stopped => (Icon::Play, Text::Play, PLAY),
            PlayState::Playing => (Icon::Play, Text::Playing, STOP),
            PlayState::Paused => (Icon::Play, Text::Resume, RESUME),
            // A host that does not answer can only be stopped.
            PlayState::NotAnswering => (Icon::Play, Text::Playing, STOP),
        };
        let primary = Button::new(
            RichText::new(icon.beside(text.get())).color(self.color(Token::TextOnAccent)),
        )
        .fill(self.color(Token::Accent));
        let hover = if matches!(state, PlayState::Playing | PlayState::NotAnswering) {
            Text::StopHint
        } else {
            text
        };
        let response = ui.add_enabled(unmet.is_none(), primary);
        let response = match unmet {
            Some(reason) => response.on_disabled_hover_text(reason.get()),
            None => response.on_hover_text(hover.get()),
        };
        if response.clicked() {
            chosen = Some(id);
        }
        // Step and Restart map need a host that answers.
        let running = matches!(state, PlayState::Playing | PlayState::Paused);
        let pause_text = if state == PlayState::Paused {
            Text::Paused
        } else {
            Text::Pause
        };
        let pause = Button::new(Icon::Pause.beside(pause_text.get()))
            .frame(state == PlayState::Paused)
            .selected(state == PlayState::Paused);
        if ui
            .add_enabled(state == PlayState::Playing, pause)
            .on_hover_text(Text::PauseHint.get())
            .on_disabled_hover_text(Text::PauseHint.get())
            .clicked()
        {
            chosen = Some(PAUSE);
        }
        for (icon, text, hint, id) in [
            (Icon::Step, Text::Step, Text::StepHint, STEP),
            (Icon::Restart, Text::RestartMap, Text::RestartHint, RESTART),
        ] {
            let button = Button::new(icon.beside(text.get())).frame(false);
            let response = ui
                .add_enabled(running, button)
                .on_hover_text(hint.get())
                .on_disabled_hover_text(hint.get());
            if response.clicked() {
                chosen = Some(id);
            }
        }
        chosen
    }
}

/// What the toolbar says of the game beside its play controls.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ToolbarStatus {
    /// The play loop's own status, such as the game it plays.
    Ok(String),
    /// A failure: a host that does not answer, or the last error a control met.
    Failed(String),
}

impl ToolbarStatus {
    /// The status for a game in `state`: a host that does not answer first, since nothing it
    /// was doing before still holds; else the last `error` a control met; else the play loop's
    /// own `status`; `None` when there is nothing to say.
    fn of(state: PlayState, error: Option<&str>, status: Option<&str>) -> Option<Self> {
        match state {
            PlayState::NotAnswering => {
                Some(Self::Failed(Text::PreviewNotAnswering.get().to_owned()))
            }
            PlayState::Stopped | PlayState::Playing | PlayState::Paused => error
                .map(|error| Self::Failed(error.to_owned()))
                .or_else(|| status.map(|status| Self::Ok(status.to_owned()))),
        }
    }
}

/// A small filled circle in `colour`, before a status line.
fn status_dot(ui: &mut Ui, colour: egui::Color32) {
    let size = ui.text_style_height(&egui::TextStyle::Small);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    ui.painter()
        .circle_filled(rect.center(), size / STATUS_DOT_PARTS, colour);
}

/// How many panel toggles the toolbar ends with: the left, bottom and right panels'.
const PANEL_TOGGLES: f32 = 3.0;

/// A status dot's radius as a part of the line's height: a quarter.
const STATUS_DOT_PARTS: f32 = 4.0;

impl Shell {
    /// Draws the toolbar, left to right, and does what a click on it asked for.
    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        let unmet = self.toolbar_reasons();
        let mut asks = Vec::new();
        egui::Panel::top(Id::unique(Area::Toolbar))
            .exact_size(self.theme.size.toolbar)
            .frame(
                egui::Frame::NONE
                    .fill(self.theme.color(Token::SurfaceToolbar))
                    .inner_margin(self.theme.space(1)),
            )
            .show(ui, |ui| {
                name_area(ui, accesskit::Role::Toolbar, Text::Toolbar);
                ui.horizontal_centered(|ui| {
                    self.play_ui(ui, unmet, &mut asks);
                    Topic::Toolbar.button(ui, &self.theme);
                    ui.separator();
                    self.host_ui(ui, &mut asks);
                    self.notice_ui(ui);
                    ui.with_layout(EguiLayout::right_to_left(Align::Center), |ui| {
                        self.panel_toggles(ui, &mut asks);
                        if self.menu == MenuPlace::InWindow {
                            self.menu_items(ui, &mut asks);
                        }
                        self.search_button(ui, &mut asks);
                    });
                });
            });
        for ask in asks {
            self.answer_toolbar(ask);
        }
    }

    /// Does what a click on the toolbar asked for.
    fn answer_toolbar(&mut self, ask: ToolbarAsk) {
        match ask {
            ToolbarAsk::Control(id) => self.control(id),
            // L-86, L-88: the game Play and Play from here play, and the map's issues check for.
            ToolbarAsk::Game(game) => self.choose_game(game),
            ToolbarAsk::Module(module) => self.choose_module(module),
            ToolbarAsk::Run(id) => self.run_chosen(id),
            ToolbarAsk::Toggle(panel) => {
                if let Err(error) = self.toggle(panel) {
                    tracing::warn!(%error, "panel toggle failed");
                }
            }
            ToolbarAsk::GameGuide => self.show_game_guide(),
            ToolbarAsk::Export => self.export_mod(),
            ToolbarAsk::Palette => self.open_palette(),
        }
    }

    /// Play and its options, and the module it builds when the project has several.
    fn play_ui(&self, ui: &mut Ui, unmet: Option<Text>, asks: &mut Vec<ToolbarAsk>) {
        let Workspace {
            workbench, preview, ..
        } = self.session.context();
        let control = self.theme.play_controls(ui, preview.state(), unmet);
        asks.extend(control.map(ToolbarAsk::Control));
        let mut game = workbench.game();
        if self.theme.play_options(ui, &mut game, unmet) {
            asks.push(ToolbarAsk::Game(game));
        }
        let module = self.theme.module_choice(
            ui,
            &workbench.module_games(),
            workbench.played_module().as_deref(),
        );
        asks.extend(module.map(ToolbarAsk::Module));
    }

    /// Where a game runs, or a Play would start one, with the buttons that pop it out of the
    /// Game tab and fill the screen when that is this window (L-73).
    fn host_ui(&self, ui: &mut Ui, asks: &mut Vec<ToolbarAsk>) {
        let Workspace {
            layout, preview, ..
        } = self.session.context();
        // L-167: where the game plays, in the Game tab while Stage Manager keeps it there.
        let place = layout.game_place_played();
        // In this window when the layout puts it here and the window has a device to draw on,
        // else in the preview host's window.
        let here = preview.is_embedded()
            || (preview.state() == PlayState::Stopped && self.game.slot.shows());
        let docked = if here && place == GamePlace::Popped && self.game.slot.runs() {
            Text::PreviewPoppedOut
        } else if here && place == GamePlace::Popped {
            Text::PreviewPopsOut
        } else if here {
            Text::PreviewInTab
        } else if preview.docks() {
            Text::PreviewDocked
        } else {
            Text::PreviewOwnWindow
        };
        ui.label(Text::PreviewHost.get());
        let muted = self.theme.color(Token::TextMuted);
        ui.label(RichText::new(docked.get()).small().color(muted));
        if !here {
            return;
        }
        let (text, id) = if place == GamePlace::Popped {
            (Text::PopIn, qs_layout::POP_IN_GAME)
        } else {
            (Text::PopOut, qs_layout::POP_OUT_GAME)
        };
        // Framed, so it reads as a button and not as the label beside it.
        let pop = Button::new(RichText::new(text.get()).small());
        if ui.add(pop).on_hover_text(Text::PopOutHint.get()).clicked() {
            asks.push(ToolbarAsk::Run(id));
        }
        let full = Button::new(RichText::new(Text::FullScreen.get()).small());
        if ui
            .add(full)
            .on_hover_text(Text::FullScreenHint.get())
            .clicked()
        {
            asks.push(ToolbarAsk::Run(qs_layout::TOGGLE_GAME_FULL_SCREEN));
        }
    }

    /// What the toolbar says of the game: its status, or the last error a control met.
    fn notice_ui(&self, ui: &mut Ui) {
        let preview = &self.session.context().preview;
        let shown = ToolbarStatus::of(preview.state(), self.notice.as_deref(), preview.status());
        let (status, colour) = match &shown {
            Some(ToolbarStatus::Ok(status)) => (status, Token::StatusOk),
            Some(ToolbarStatus::Failed(status)) => (status, Token::StatusError),
            None => return,
        };
        let colour = self.theme.color(colour);
        status_dot(ui, colour);
        // L-168: cut short to leave room for the panel toggles, and whole on hover.
        let toggles = (ui.spacing().interact_size.x + ui.spacing().item_spacing.x) * PANEL_TOGGLES;
        ui.scope(|ui| {
            ui.set_max_width((ui.available_width() - toggles).max(0.0));
            ui.add(egui::Label::new(RichText::new(status.as_str()).color(colour)).truncate())
                .on_hover_text(status.as_str());
        });
    }

    /// The buttons that show and hide the docks, from the right.
    fn panel_toggles(&self, ui: &mut Ui, asks: &mut Vec<ToolbarAsk>) {
        for (panel, icon, text) in [
            (Panel::Right, Icon::PanelRight, Text::ToggleRightPanel),
            (Panel::Bottom, Icon::PanelBottom, Text::ToggleBottomPanel),
            (Panel::Left, Icon::PanelLeft, Text::ToggleLeftPanel),
        ] {
            let button = Button::new(icon.char().to_string())
                .frame(false)
                .selected(self.layout().panel(panel).visible);
            let response = ui.add(button).on_hover_text(text.get());
            // The icon is the button's text; its name is the tooltip's. The button said
            // whether it is selected.
            if response.accessible_name(text.get()).clicked() {
                asks.push(ToolbarAsk::Toggle(panel));
            }
        }
    }

    /// The menu items the toolbar has where the system has no menu bar (P3-44).
    fn menu_items(&self, ui: &mut Ui, asks: &mut Vec<ToolbarAsk>) {
        let muted = self.theme.color(Token::TextMuted);
        let files = Button::new(RichText::new(Text::GameFilesMenu.get()).color(muted));
        if ui.add(files).clicked() {
            asks.push(ToolbarAsk::GameGuide);
        }
        let export = Button::new(RichText::new(Text::ExportModMenu.get()).color(muted));
        let unmet = self.unmet_precondition(PROJECT_EXPORT);
        let response = ui.add_enabled(unmet.is_none(), export);
        let response = match unmet {
            Some(precondition) => response.on_disabled_hover_text(Text::unmet(precondition).get()),
            None => response,
        };
        if response.clicked() {
            asks.push(ToolbarAsk::Export);
        }
    }

    /// The button that opens the command palette.
    fn search_button(&self, ui: &mut Ui, asks: &mut Vec<ToolbarAsk>) {
        let label = Icon::Search.beside(Text::SearchCommands.get());
        let search = Button::new(RichText::new(label).color(self.theme.color(Token::TextMuted)));
        let shortcut = ui.ctx().format_shortcut(&keymap::OPEN_PALETTE);
        let response = ui.add(search).on_hover_text(shortcut);
        if response
            .accessible_name(Text::SearchCommands.get())
            .clicked()
        {
            asks.push(ToolbarAsk::Palette);
        }
    }

    /// Below the toolbar while a reload waits (P3-10, design doc "State honesty"): what it
    /// would reset, and the choice of reloading all the same or restarting the map on the new
    /// program.
    pub(super) fn reset_notice(&mut self, ui: &mut Ui) {
        let lost = self.session.context().preview.would_reset();
        if lost.is_empty() {
            return;
        }
        let theme = &self.theme;
        let warn = theme.color(Token::StatusWarn);
        let list = lost.join(", ");
        let mut chosen = None;
        egui::Panel::top(Id::unique(Area::ResetNotice))
            .frame(
                egui::Frame::NONE
                    .fill(theme.color(Token::SurfaceToolbar))
                    .inner_margin(theme.space(1)),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(Icon::Warning.beside(Text::WouldReset.get())).color(warn),
                    );
                    ui.label(list);
                    if ui.button(Text::ReloadAnyway.get()).clicked() {
                        chosen = Some(false);
                    }
                    if ui
                        .button(Icon::Restart.beside(Text::RestartMap.get()))
                        .clicked()
                    {
                        chosen = Some(true);
                    }
                });
            });
        let Some(restart) = chosen else {
            return;
        };
        let reloaded: Option<PreviewStatus> = self.run(RELOAD, &ReloadParams::default());
        if reloaded.is_none() {
            self.notice = Some(Text::ReloadFailed.get().to_owned());
        } else if restart {
            let _: Option<PreviewStatus> = self.run(RESTART, &serde_json::json!({}));
        }
    }

    /// Keeps `game` as the one Play and Play from here play (L-86), and checks the open map's
    /// starts again for it (START-3).
    fn choose_game(&mut self, game: GameOptions) {
        let set = serde_json::to_value(SetGameParams { game })
            .map_err(ShellError::from)
            .and_then(|params| Ok(self.session.execute(SET_GAME, params)?));
        match set {
            Ok(_) if self.session.context().workbench.map().is_some() => {
                if let Err(error) = self.with_map(MapFeature::check_map_issues) {
                    tracing::warn!(%error, "the map's issues were not checked again");
                }
            }
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "the play options were not kept"),
        }
    }

    /// Makes `picked`, the module the toolbar's choice picked, the one Play builds and runs,
    /// and keeps it in the project's settings (L-152).
    fn choose_module(&mut self, picked: String) {
        let Some(root) = self.workbench().root().map(Path::to_path_buf) else {
            return;
        };
        let settings = self.settings.file.clone();
        ProjectFeature::choose_module(&mut self.commands(), (settings.as_deref(), &root), picked);
    }
}

#[cfg(test)]
mod toolbar_tests {
    use qs_workbench::PlayState;

    use super::ToolbarStatus;
    use crate::strings::Text;

    // No spec statement: L-72: a host that does not answer is shown as a failure beside the play
    // controls, above an error a control met before, and not as the game it was playing
    #[test]
    fn a_host_that_does_not_answer_is_shown_as_failing() {
        let playing = Some(Text::PreviewRunning.get());
        let error = Text::ReloadFailed.get();
        let not_answering = Some(ToolbarStatus::Failed(
            Text::PreviewNotAnswering.get().to_owned(),
        ));
        assert_eq!(
            ToolbarStatus::of(PlayState::Playing, None, playing),
            Some(ToolbarStatus::Ok(Text::PreviewRunning.get().to_owned()))
        );
        assert_eq!(
            ToolbarStatus::of(PlayState::Playing, Some(error), playing),
            Some(ToolbarStatus::Failed(error.to_owned()))
        );
        assert_eq!(
            ToolbarStatus::of(PlayState::NotAnswering, None, playing),
            not_answering
        );
        assert_eq!(
            ToolbarStatus::of(PlayState::NotAnswering, Some(error), playing),
            not_answering
        );
        assert_eq!(ToolbarStatus::of(PlayState::Stopped, None, None), None);
    }
}
