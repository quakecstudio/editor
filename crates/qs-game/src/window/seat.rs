// SPDX-License-Identifier: GPL-3.0-or-later

//! A window for each local player after the first (L-86, ADR-0031): its own keys and mouse,
//! the move they make sent through its loopback connection, and the view its own client
//! reads, drawn by the same renderer as the first player's. The console and the menus are the
//! first player's; a key here runs its binding as this player's console line (NET-7.12).

use eframe::egui;
use qs_client::{
    Client, Console, ConsoleFont, EffectSettings, Event, KeyDest, Models, Random, Scores,
};
use qs_render::{MapMesh, Play};
use qs_sim::ClientCommand;
use qs_sim::input::{Input, MoveSettings};
use qs_sim::keys::Bindings;

use super::{Click, Pointer, Shell, layer_size, pixel_size};
use crate::contents::contents_at;
use crate::game::Game;
use crate::keys::{keynum, modifier_keys, mouse_key, runs_binding, wheel_key};
use crate::load::GameFiles;
use crate::map_bsp::MapBsp;
use crate::rsshot::RemoteShot;
use crate::screenshot::Drawer;
use crate::seats::Seat;
use crate::settings::HostSettings;

/// A player's window's size when it opens, in points: half the first window's.
const SEAT_SIZE: [f32; 2] = [640.0, 400.0];

/// Whether a player's window is still open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SeatWindow {
    /// It is open, and the player plays on.
    Open,
    /// The player closed it, and leaves the game.
    Closed,
}

/// What a player's window shares with the first player's: the game, the map and what draws
/// it, and the keys' bindings.
pub(super) struct Shared<'a> {
    pub(super) game: &'a mut Game,
    pub(super) play: &'a mut Play,
    pub(super) mesh: &'a mut MapMesh,
    pub(super) bsp: &'a MapBsp,
    pub(super) bindings: &'a Bindings,
    pub(super) shell: Shell,
    /// Draws a `snap`'s frame offscreen on the window's device (QW-18.4).
    pub(super) drawer: Option<&'a mut Drawer>,
    /// The search path, which `skins` reads (QW-25.4).
    pub(super) files: &'a mut GameFiles,
}

/// A local player after the first, and its window.
pub(super) struct SeatView {
    seat: Seat,
    /// The buttons and the impulse its keys hold (INPUT-2).
    input: Input,
    /// The mouse's motion since its last move (INPUT-2.4).
    motion: [f32; 2],
    /// Whether its window holds the mouse.
    pointer: Pointer,
    /// The modifier keys as its last frame saw them (INPUT-3.1).
    modifiers: egui::Modifiers,
    /// Its notify lines, what the server printed to it (CON-2).
    console: Console,
    /// A `snap` waiting for its next frame drawn (QW-18.7).
    remote_shot: RemoteShot,
}

impl SeatView {
    /// The window of `seat`, not yet holding the mouse, its notify lines laid out with the
    /// first player's console's text size (CON-5.6) and the game's console font (H2-24.7).
    pub(super) fn new(seat: Seat, text_size: usize, font: ConsoleFont) -> Self {
        let mut console = Console::with_text_size(text_size);
        console.set_font(font);
        Self {
            seat,
            input: Input::new(),
            motion: [0.0; 2],
            pointer: Pointer::Free,
            modifiers: egui::Modifiers::NONE,
            console,
            remote_shot: RemoteShot::Idle,
        }
    }

    /// The player's seat on the next level, a new client for its new signon; the buttons it
    /// holds are kept as the first player's are.
    pub(super) fn rejoined(&mut self, seat: Seat) {
        self.seat = seat;
    }

    /// Its seat and the keys it holds, as a checkpoint copies them (AGPLAY-3.5).
    pub(super) fn copy(&self) -> (Seat, Input) {
        (self.seat.clone(), self.input.clone())
    }

    /// Its seat and keys put back from a copy (AGPLAY-3.6).
    pub(super) fn put_back(&mut self, (seat, input): (Seat, Input)) {
        self.seat = seat;
        self.input = input;
    }

    /// The player's seat on a level that kept its client (QW-22.4), as [`Seat::keep`].
    pub(super) fn kept(&mut self, first: &Client) {
        self.seat.keep(first);
    }

    /// Its seat.
    pub(super) const fn seat(&self) -> &Seat {
        &self.seat
    }

    /// Its client's frame of `frametime` seconds, or for a QuakeWorld client of the host's
    /// `seconds` (QW-14.9), what the server printed to it put on its notify lines at
    /// `realtime`. What the server sent.
    pub(super) fn read(
        &mut self,
        game: &mut Game,
        times: (f32, f64),
        readers: (&mut dyn Models, &mut dyn Random),
        realtime: f64,
    ) -> Vec<Event> {
        match self.seat.read(game.world_mut(), times, readers) {
            Ok(events) => {
                // QW-18.1: the server's `cmd snap`.
                self.remote_shot.ask_for(&events);
                self.print(&events, realtime);
                events
            }
            Err(error) => {
                tracing::warn!(%error, player = self.seat.player().number, "client");
                Vec::new()
            }
        }
    }

    /// Shows its window for a frame of `seconds`: its keys and mouse, its move for the next
    /// server frame, and its view; whether the player closed it.
    pub(super) fn show(
        &mut self,
        ctx: &egui::Context,
        shared: &mut Shared<'_>,
        seconds: f32,
        realtime: f64,
    ) -> SeatWindow {
        let number = self.seat.player().number;
        let id = egui::ViewportId::from_hash_of(("player", number));
        let builder = egui::ViewportBuilder::default()
            .with_title(format!("QuakeC Studio preview: player {number}"))
            .with_inner_size(SEAT_SIZE);
        ctx.show_viewport_immediate(id, builder, |ui, _class| {
            if ui.input(|input| input.viewport().close_requested()) {
                return SeatWindow::Closed;
            }
            let rect = ui.max_rect();
            let response = ui.allocate_rect(rect, egui::Sense::click());
            let click = if response.clicked() {
                Click::Capture
            } else {
                Click::None
            };
            self.hold_pointer(ui, click);
            self.bind_keys(ui, shared, realtime);
            self.steer(shared.game, seconds);
            self.draw(ui, rect, shared, realtime);
            SeatWindow::Open
        })
    }

    /// Captures the mouse on a click in its window and frees it on Escape or when the window
    /// loses focus; while held, its motion turns the view (`IN_MouseMove`).
    fn hold_pointer(&mut self, ui: &egui::Ui, click: Click) {
        let (escape, focused, motion) = ui.input(|input| {
            let mut motion = [0.0_f32; 2];
            for event in &input.events {
                if let egui::Event::MouseMoved(delta) = event {
                    motion[0] += delta.x;
                    motion[1] += delta.y;
                }
            }
            (input.key_pressed(egui::Key::Escape), input.focused, motion)
        });
        let next = match self.pointer {
            Pointer::Free if click == Click::Capture => Pointer::Captured,
            Pointer::Captured if escape || !focused => Pointer::Free,
            same => same,
        };
        if next == self.pointer {
            if self.pointer == Pointer::Captured {
                self.motion[0] += motion[0];
                self.motion[1] += motion[1];
            }
            return;
        }
        let (grab, visible) = match next {
            Pointer::Captured => (egui::CursorGrab::Locked, false),
            Pointer::Free => (egui::CursorGrab::None, true),
        };
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::CursorGrab(grab));
        ui.ctx()
            .send_viewport_cmd(egui::ViewportCommand::CursorVisible(visible));
        self.pointer = next;
    }

    /// `Key_Event` for its keys (INPUT-3.2), as the first player's window runs them in the
    /// game: each key going down runs its binding, each going up its `+` binding's `-`
    /// command, as this player's console line (NET-7.12); the buttons and the impulse it holds
    /// are this player's.
    fn bind_keys(&mut self, ui: &egui::Ui, shared: &mut Shared<'_>, realtime: f64) {
        let (events, modifiers) = ui.input(|input| (input.events.clone(), input.modifiers));
        let mut keys: Vec<(u8, bool)> = Vec::new();
        let before = modifier_keys(self.modifiers);
        for (now, was) in modifier_keys(modifiers).into_iter().zip(before) {
            if now.1 != was.1 {
                keys.push(now);
            }
        }
        self.modifiers = modifiers;
        let held = self.pointer == Pointer::Captured;
        for event in events {
            match event {
                egui::Event::Key {
                    key,
                    pressed,
                    repeat: false,
                    ..
                } => {
                    if let Some(k) = keynum(key) {
                        keys.push((k, pressed));
                    }
                }
                egui::Event::PointerButton {
                    button, pressed, ..
                } if held => {
                    if let Some(k) = mouse_key(button) {
                        keys.push((k, pressed));
                    }
                }
                egui::Event::MouseWheel { delta, .. } if held => {
                    if let Some(k) = wheel_key(delta.y) {
                        keys.push((k, true));
                        keys.push((k, false));
                    }
                }
                _ => {}
            }
        }
        for (key, down) in keys {
            let text = if down {
                if !runs_binding(key, KeyDest::Game) {
                    continue;
                }
                shared.bindings.down(key)
            } else {
                shared.bindings.up(key)
            };
            let Some(text) = text else {
                continue;
            };
            let line = text.strip_suffix(b"\n").unwrap_or(&text);
            shared
                .game
                .type_console_as(self.seat.player().loopback, line);
        }
        // NET-7.12: what its console met, these keys' lines and what a `wait` left of them.
        let loopback = self.seat.player().loopback;
        for command in shared.game.take_client_commands_of(loopback) {
            self.client_command(shared, &command, realtime);
        }
    }

    /// What the client printed, on its notify lines at `realtime`.
    fn print(&mut self, events: &[Event], realtime: f64) {
        for event in events {
            if let Event::Print(text) = event {
                self.console.print(text, realtime);
            }
        }
    }

    /// A client's command its line met: the buttons and the impulse are this player's
    /// (INPUT-2.1); the console's, the menus', the bindings' and the demos' are the first
    /// player's, whose window has them.
    fn client_command(&mut self, shared: &mut Shared<'_>, command: &ClientCommand, realtime: f64) {
        let game = &*shared.game;
        match command {
            // QW-18.1: the client's `snap`, `nextul` and `stopul`, this player's.
            ClientCommand::RemoteScreenshot => self.remote_shot.ask(),
            ClientCommand::NextUpload => {
                let events = self.seat.client_mut().next_upload();
                self.print(&events, realtime);
            }
            ClientCommand::StopUpload => self.seat.client_mut().stop_upload(),
            // QW-24.5, QW-25.4: the client's `skins`, `allskins` and `download`, this player's.
            ClientCommand::Skins => {
                let events = self.seat.client_mut().skins_command(shared.files);
                self.print(&events, realtime);
            }
            ClientCommand::AllSkins(words) => {
                let events = self.seat.client_mut().allskins_command(words, shared.files);
                self.print(&events, realtime);
            }
            ClientCommand::Download(words) => {
                let events = self.seat.client_mut().download_file(words);
                self.print(&events, realtime);
            }
            ClientCommand::Impulse(n) => self.input.set_impulse(*n),
            // H2-23.8: Hexen II's status bar keys and their impulses; a seat has no sound of
            // its own, so the bar's sounds are not played.
            ClientCommand::Bar(command) => {
                let outcome = self.seat.client_mut().bar_command(*command, KeyDest::Game);
                if let Some(impulse) = outcome.impulse {
                    self.input.set_impulse(impulse);
                }
            }
            // VIEW-2.1, VIEW-4.2, VIEW-4.9: the view's commands, this player's.
            ClientCommand::CenterView => self.seat.client_mut().start_pitch_drift(),
            ClientCommand::BonusFlash => self.seat.client_mut().bonus_flash(),
            ClientCommand::ColorShift(words) => self.seat.client_mut().color_shift(words),
            // REND-10.6: the fog is the map's, which every player's window draws.
            ClientCommand::Fog(words) => {
                let now = self.seat.client_mut().time();
                if let Some(usage) = shared.play.fog.command_words(words, now) {
                    for line in usage.lines() {
                        shared.game.console_line(line);
                    }
                }
            }
            // HUD-1.1, QW-16.8: `sbar.c`'s scoreboard keys, this player's.
            ClientCommand::ShowScores => self.seat.client_mut().set_showscores(Scores::Shown),
            ClientCommand::HideScores => self.seat.client_mut().set_showscores(Scores::Hidden),
            ClientCommand::ShowTeamScores => {
                self.seat.client_mut().set_showteamscores(Scores::Shown);
            }
            ClientCommand::HideTeamScores => {
                self.seat.client_mut().set_showteamscores(Scores::Hidden);
            }
            ClientCommand::Press(button, key) => {
                let _printed = self.input.press(*button, *key);
            }
            ClientCommand::Release(button, key) => {
                let lookspring = game
                    .world()
                    .setting_of(self.seat.player().loopback.id(), "lookspring")
                    .unwrap_or(0.0);
                if self.input.release(*button, *key, lookspring).start {
                    self.seat.client_mut().start_pitch_drift();
                }
            }
            ClientCommand::ToggleConsole
            | ClientCommand::Clear
            | ClientCommand::ToggleMenu
            | ClientCommand::MenuMain
            | ClientCommand::MenuSinglePlayer
            | ClientCommand::MenuLoad
            | ClientCommand::MenuSave
            | ClientCommand::MenuOptions
            | ClientCommand::Help
            | ClientCommand::MenuQuit
            | ClientCommand::MenuKeys
            | ClientCommand::MenuClass
            | ClientCommand::Disconnect
            | ClientCommand::Bind(_)
            | ClientCommand::Unbind(_)
            | ClientCommand::UnbindAll
            | ClientCommand::Record(_)
            | ClientCommand::ReRecord(_)
            | ClientCommand::StopDemo
            | ClientCommand::StartDemos(_)
            | ClientCommand::StopPlayback
            | ClientCommand::PlayDemo(_)
            | ClientCommand::TimeDemo(_)
            | ClientCommand::DemoLoop => {}
        }
    }

    /// Its move for a frame of `seconds` (INPUT-2), as `CL_AdjustAngles`, `CL_BaseMove` and
    /// `IN_MouseMove` make it, sent through its connection.
    fn steer(&mut self, game: &mut Game, seconds: f32) {
        let world = game.world();
        let id = self.seat.player().loopback.id();
        let settings = MoveSettings::read(&|name| world.setting_of(id, name).unwrap_or(0.0));
        let client = self.seat.client_mut();
        let [pitch, yaw, _] = client.viewangles();
        let mut angles = [pitch, yaw, 0.0];
        let motion = core::mem::take(&mut self.motion);
        let (mut cmd, drift) = self.input.frame(&settings, seconds, &mut angles, motion);
        // H2-17.6: the inventory slot the status bar chose rides with the move.
        client.select_into(&mut cmd);
        client.set_viewangles(angles);
        if drift.stop {
            client.stop_pitch_drift();
        }
        if drift.start {
            client.start_pitch_drift();
        }
        self.seat.client_mut().set_move(cmd);
        self.seat.player().loopback.send(game.world_mut(), cmd);
    }

    /// Its client's view in `rect`, with its status bar and its notify lines at `realtime`.
    fn draw(&mut self, ui: &egui::Ui, rect: egui::Rect, shared: &mut Shared<'_>, realtime: f64) {
        let aspect = rect.width() / rect.height().max(1.0);
        let loopback = self.seat.player().loopback;
        let read = HostSettings::read(
            |name| shared.game.world().setting_of(loopback.id(), name),
            shared.mesh.look,
        );
        let client = self.seat.client_mut();
        // VIEW-6.1: what the view's bounds moved, set as `Cvar_Set` does.
        for (name, value) in client.set_view_settings(read.view) {
            shared.game.set_setting_of(loopback, name, value);
        }
        client.set_teamplay(read.teamplay);
        client.set_screen_settings(read.screen);
        client.set_bar_settings(read.bar);
        let world = shared.game.world();
        client.set_effect_settings(EffectSettings::read(
            |name| world.setting_of(loopback.id(), name),
            |name| world.setting_text_of(loopback.id(), name),
        ));
        client.set_layout(shared.mesh.look.layout());
        let mut scene = client.scene();
        shared.bsp.measure_light_level(client, &scene);
        // VIEW-4.10: `R_SetupFrame` tints the view by the drawn map's leaf at this frame's eye.
        let contents = contents_at(shared.bsp.bsp(), scene.view.origin);
        client.tint(&mut scene, contents);
        let screen = layer_size(shared.mesh.look, rect);
        // The 2D layer and the drawing settings are this window's while it draws, and the first
        // player's again after (NET-7.12).
        let first_screen = core::mem::replace(&mut shared.play.screen, screen);
        read.apply(shared.play);
        // A seat's window has no console or menu: its keys are always its game's.
        let mut hud = client.hud(screen, KeyDest::Game);
        self.console.resize(screen[0]);
        hud.set_console(self.console.notify(realtime, read.screen.notifytime));
        let callback = shared
            .play
            .frame(&scene, &hud, shared.bsp.bsp(), shared.mesh, aspect);
        if self.remote_shot.is_asked() {
            // QW-18.4, QW-18.7: `snap` reads this frame, drawn again offscreen, with this
            // window's 2D layer.
            let size = pixel_size(ui, rect);
            let shell = shared.shell;
            let drawer = shared.drawer.as_deref_mut();
            let shown = callback.clone();
            let name = shared
                .game
                .world()
                .local_userinfo_value(self.seat.player().loopback.id(), b"name");
            let client = self.seat.client_mut();
            let events = self.remote_shot.take(client, shared.play, &name, || {
                let drawn = drawer.map(|drawer| shell.draw(drawer, shown, size))?;
                drawn
                    .inspect_err(|error| tracing::warn!(%error, "remote screenshot"))
                    .ok()
            });
            self.print(&events, realtime);
        }
        shared.play.screen = first_screen;
        let world = shared.game.world();
        HostSettings::read(|name| world.setting(name), shared.mesh.look).apply(shared.play);
        ui.painter().add(shared.shell.paint(rect, callback));
    }
}
