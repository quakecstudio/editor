// SPDX-License-Identifier: GPL-3.0-or-later

//! The running game: where it is shown, and what the panels read of it.

use crate::game_view::GameSlot;
use eframe::egui;
use eframe::egui::Ui;
use eframe::egui_wgpu::RenderState;
use qs_layout::{GamePlace, GameScreen};
use qs_map_edit::{GameFile, GameFileKind, GameFilesParams, MAP_GAME_FILES};
use qs_workbench::POLL;
use qs_workbench::dock::DockFrame;
use qs_workbench::tools::{FunctionFound, PROJECT_FUNCTIONS};
use qs_workbench::{
    DOCK, FieldSet, PlayState, PreviewStatus, SELECT, SET_FIELD, STOP, SelectParams,
    SelectedEntity, SetFieldParams, WATCH_NAMES, WatchName,
};

use super::Shell;
use super::area::{Area, CentreTab};
use crate::entities::EntityAction;
use crate::keymap::Platform;
use crate::project::Jump;
use crate::strings::Text;

/// macOS's own full-screen key, Ctrl+Cmd+F, also taken in the popped-out game's window (L-73).
const MAC_FULL_SCREEN: egui::KeyboardShortcut = egui::KeyboardShortcut::new(
    egui::Modifiers {
        alt: false,
        ctrl: true,
        shift: false,
        mac_cmd: true,
        command: true,
    },
    egui::Key::F,
);

/// The size of a popped-out game's window when it opens, in points: the preview host's own.
const POPPED_GAME_SIZE: [f32; 2] = [1280.0, 800.0];

/// How often a frame reads the running host's events.
pub(crate) const PREVIEW_POLL: std::time::Duration = std::time::Duration::from_millis(50);

/// The game that runs in this window (ENG-10, ADR-0028), and what the window last saw of it.
#[derive(Debug)]
pub(super) struct GameWindow {
    /// The game, drawn in the Game tab or popped out.
    pub(super) slot: GameSlot,
    /// Whether the Game tab was shown for the game that runs in it, once for each Play.
    shown: bool,
    /// Where the game was shown last frame, so a game put back from its own window is shown in
    /// the Game tab (L-73).
    place_seen: GamePlace,
    /// Whether the popped-out game's window said it was full screen last frame: a change the
    /// window makes itself, through its own controls, is followed (L-73).
    full_seen: Option<bool>,
    /// The IDE's window as last given to `preview.dock`.
    dock_frame: Option<DockFrame>,
}

impl GameWindow {
    /// The window's part of the game `slot` runs.
    pub(super) fn new(slot: GameSlot) -> Self {
        Self {
            slot,
            shown: false,
            place_seen: GamePlace::default(),
            full_seen: None,
            dock_frame: None,
        }
    }
}

impl Shell {
    /// Tells the preview where the IDE's window is and whether it has the focus, through
    /// `preview.dock`, when that changed: the game's window follows it (ENG-9).
    pub(super) fn dock(&mut self, ui: &Ui) {
        let frame = ui.input(|input| {
            let viewport = input.viewport();
            viewport.outer_rect.map(|outer| DockFrame {
                x: outer.left(),
                y: outer.top(),
                width: outer.width(),
                height: outer.height(),
                screen_width: viewport.monitor_size.map(|size| size.x),
                focused: viewport.focused.unwrap_or(true),
            })
        });
        let Some(frame) = frame else {
            return;
        };
        if self.game.dock_frame == Some(frame) {
            return;
        }
        self.game.dock_frame = Some(frame);
        let _: Option<PreviewStatus> = self.run(DOCK, &frame);
    }

    /// Gives the shell the window's wgpu device and formats, which the map view draws with.
    pub fn set_render_state(&mut self, state: Option<RenderState>) {
        self.game.slot.set_render_state(state.clone());
        self.render_state = state;
    }

    /// Follows where the layout puts the game (ADR-0028): the next Play starts it there, a
    /// game that runs in the other place is stopped, and a game started in the Game tab is
    /// shown.
    fn follow_game_place(&mut self, ctx: &egui::Context) {
        let place = self.layout().game_place_played();
        self.game.slot.set_place(place);
        if self.game.place_seen == GamePlace::Popped
            && place == GamePlace::Tab
            && self.game.slot.runs()
        {
            self.centre_tab = CentreTab::Game;
        }
        self.game.place_seen = place;
        self.game.slot.follow(ctx, self.centre_tab);
        let preview = &self.session.context().preview;
        if preview.state() == PlayState::Stopped {
            self.game.shown = false;
            return;
        }
        let embedded = preview.is_embedded();
        // The place a Play would start it in now: the tab only with a device to draw on.
        if embedded != self.game.slot.shows() {
            let _stopped: Option<serde_json::Value> = self.run(STOP, &serde_json::json!({}));
            return;
        }
        if embedded && !self.game.shown {
            self.game.shown = true;
            self.centre_tab = CentreTab::Game;
        }
    }

    /// Draws a game popped out of the Game tab in a window of its own (L-73), a viewport of
    /// this process, full screen when the layout says so. Closing the window puts the game back
    /// in the tab; leaving full screen through the window's own controls is followed.
    fn popped_game(&mut self, ctx: &egui::Context) {
        let layout = self.layout();
        if layout.game_place != GamePlace::Popped || !self.game.slot.runs() {
            return;
        }
        let full = layout.game_screen == GameScreen::Full;
        let builder = egui::ViewportBuilder::default()
            .with_title(Text::PoppedGameTitle.get())
            .with_inner_size(POPPED_GAME_SIZE)
            .with_fullscreen(full);
        let game = self.game.slot.clone();
        let keys: Vec<egui::KeyboardShortcut> = self
            .settings
            .keymap
            .in_match_order()
            .into_iter()
            .filter(|binding| binding.command == qs_layout::TOGGLE_GAME_FULL_SCREEN)
            .map(|binding| binding.shortcut)
            .chain((Platform::HERE == Platform::Mac).then_some(MAC_FULL_SCREEN))
            .collect();
        let mut closed = false;
        let mut asked_full = false;
        let mut shown_full = None;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of(Area::PoppedGame),
            builder,
            |ctx, _| {
                // The full-screen keys are taken from the game here, where the main window's
                // keymap does not reach; nothing else leaves borderless full screen.
                asked_full = ctx.input_mut(|input| {
                    keys.iter().any(|shortcut| input.consume_shortcut(shortcut))
                });
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        game.ui(ui);
                    });
                closed = ctx.input(|input| input.viewport().close_requested());
                shown_full = ctx.input(|input| input.viewport().fullscreen);
            },
        );
        // Only a change the window reports since the last frame is its own; a mismatch while it
        // carries out the layout's request is not.
        let changed_by_window = shown_full.is_some()
            && self.game.full_seen.is_some()
            && shown_full != self.game.full_seen
            && shown_full != Some(full);
        self.game.full_seen = shown_full;
        if closed {
            self.game.full_seen = None;
            self.run_chosen(qs_layout::POP_IN_GAME);
        } else if asked_full || changed_by_window {
            self.run_chosen(qs_layout::TOGGLE_GAME_FULL_SCREEN);
        }
    }

    /// Reads what a watch may read each time the game stops somewhere else (UI-24).
    fn follow_watch_names(&mut self) {
        let stopped = self
            .session
            .context()
            .preview
            .debugger()
            .stopped()
            .map(|(_, location)| location.clone());
        if !self
            .features
            .debugger
            .input
            .watch_names_stale(stopped.as_ref())
        {
            return;
        }
        let names: Option<Vec<WatchName>> = match stopped {
            Some(_) => self.run(WATCH_NAMES, &serde_json::json!({})),
            None => None,
        };
        let input = &mut self.features.debugger.input;
        input.set_watch_names(stopped, names.unwrap_or_default());
    }

    /// Reads the levels the console's `map` and `changelevel` offer once a game runs, and
    /// forgets them when it stops, so the next game reads a level compiled since (UI-24).
    fn follow_console_levels(&mut self, game: PlayState) {
        let input = &mut self.features.debugger.input;
        match game {
            PlayState::Stopped => input.set_levels(None),
            PlayState::Playing | PlayState::Paused | PlayState::NotAnswering
                if input.levels_unread() =>
            {
                let params = GameFilesParams {
                    kind: Some(GameFileKind::Level),
                };
                let files: Option<Vec<GameFile>> = self.run(MAP_GAME_FILES, &params);
                let levels = files.unwrap_or_default().into_iter().map(|file| file.name);
                self.features
                    .debugger
                    .input
                    .set_levels(Some(levels.collect()));
            }
            PlayState::Playing | PlayState::Paused | PlayState::NotAnswering => {}
        }
    }

    /// Runs what the outliner or the Properties panel asked for: a selection or a field's new
    /// value through its command, or the definition of a function opened.
    pub(super) fn entity_action(&mut self, action: EntityAction, ctx: &egui::Context) {
        let result = match action {
            EntityAction::Ask(edict) => {
                // UI-9: the thread starts with the entity's state as the game has it now.
                if self
                    .run::<_, SelectedEntity>(SELECT, &SelectParams { edict })
                    .is_none()
                {
                    return;
                }
                if let Some(entity) = self.session.context().live().entity {
                    let started = self.ask_about(&entity, ctx);
                    self.features.agent.panel.set_error(started.err());
                }
                return;
            }
            EntityAction::Select(edict) => {
                self.run::<_, SelectedEntity>(SELECT, &SelectParams { edict })
            }
            EntityAction::SetField { field, value } => self
                .run::<_, FieldSet>(SET_FIELD, &SetFieldParams { field, value })
                .map(|set| set.entity),
            EntityAction::Open(name) => {
                let place = self
                    .session
                    .context()
                    .workbench
                    .project_symbols()
                    .iter()
                    .find(|symbol| symbol.name.eq_ignore_ascii_case(&name))
                    .map(|symbol| Jump {
                        path: symbol.range.path.clone(),
                        offset: symbol.range.span.start,
                    });
                if let Some(place) = place {
                    self.jump(place);
                }
                return;
            }
        };
        if result.is_none() {
            self.notice = Some(Text::EditFailed.get().to_owned());
        }
    }

    /// Takes the editor to where the game stopped, once for each stop.
    fn follow_stop(&mut self) {
        self.with_editors(|editors, commands| editors.follow_stop(commands));
    }

    /// Reads what the running game said since the last frame, and brings the panels that show
    /// its state up to date.
    pub(super) fn follow_game(&mut self, ctx: &egui::Context) {
        if self.session.context().preview.state() != PlayState::Stopped {
            let polled: Option<PreviewStatus> = self.run(POLL, &serde_json::json!({}));
            // BRIDGE-3.5: a click in the paused game picked an edict; open its spawn function.
            if let Some(classname) = polled.and_then(|status| status.picked) {
                self.entity_action(EntityAction::Open(classname), ctx);
            }
        }
        self.follow_stop();
        self.follow_game_place(ctx);
        self.popped_game(ctx);
        // The Properties panel's boxes are for one pause of one edict, drawn or not.
        let preview = &self.session.context().preview;
        let selected = preview.entities().selected().map(|selected| selected.edict);
        let game = preview.state();
        self.features.map.properties.follow(selected, game);
        // UI-24: a function field offers the server's functions, read once a pause.
        if self.features.map.properties.functions_unread(game) {
            let functions: Option<Vec<FunctionFound>> =
                self.run(PROJECT_FUNCTIONS, &serde_json::json!({}));
            let properties = &mut self.features.map.properties;
            properties.set_functions(functions.unwrap_or_default());
        }
        self.follow_console_levels(game);
        self.follow_watch_names();
        if game != PlayState::Stopped {
            // The host's events are read each frame; a running game asks for frames.
            ctx.request_repaint_after(PREVIEW_POLL);
        }
    }
}
