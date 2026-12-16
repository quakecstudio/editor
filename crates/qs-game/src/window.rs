// SPDX-License-Identifier: GPL-3.0-or-later

//! The game's window (ADR-0004): the player's keys and mouse, the host loop at
//! `Host_FilterTime`'s pace, the client reading the server's messages, `qs-render` drawing the
//! scene, and the bridge answered between two server frames (BRIDGE-4.3).
//!
//! W, A, S and D move, Space jumps, Q and E swim down and up, Shift runs, the mouse button
//! fires, the number keys pick a weapon and the mouse looks around once a click in the window
//! has captured it; Escape frees it. `--fly` gives a free camera instead, Space and C rising
//! and sinking.

use std::cell::RefCell;
use std::io::Write as _;
use std::rc::Rc;
use std::time::Instant;

use eframe::egui;
use eframe::egui_wgpu::{self, wgpu};
use qs_client::GameState;
use qs_client::{
    CLIENT_SIGNONS, CON_TEXTSIZE, CON_TEXTSIZE_QUAKESPASM, Client, Connection, Console,
    ConsoleHold, ConsoleKey, ConsoleSpeed, Event, Grabbed, KeyDest, Menu, MenuEvent, MenuFrame,
    MenuGame, MenuKey, MenuSettings, Random as _, Scores, Typed,
};
use qs_render::{
    Camera, Degrees, GameCallback, GameRenderer, MapCallback, MapMesh, MapRenderer, Offscreen,
    Play, SurfaceSettings, View,
};
use qs_sim::ClientCommand;
use qs_sim::input::{Button, Input, MoveSettings};
use qs_sim::keys::{Bindings, K_ESCAPE, key_name};
use raw_window_handle::{HasDisplayHandle as _, RawDisplayHandle};

use crate::Error;
use crate::args::{Args, FrameFigures, HostGame, Stats};
use crate::audio::Audio;
use crate::bridge::Bridge;
use crate::clock::{ClockSettings, FramePace, HostClock};
use crate::contents::contents_at;
use crate::demos::{DemoHost, Demos, Started};
use crate::game::{
    AdvanceEnd, Eye, Game, HostAction, PendingSwap, Placement, PlayerCopy, PlayerSide, Screen,
    Server,
};
use crate::keys::{
    MouseLook, configuration, focus, keynum, modifier_keys, mouse_key, mouse_motion, runs_binding,
    wheel_key,
};
use crate::load::{Acted, ClientLink, Describer, Loaded, Rand, Startup, WorldMesh};
use crate::map_bsp::MapBsp;
use crate::rsshot::RemoteShot;
use crate::screenshot::Drawer;
use crate::seats::{Loopback, Seat};
use crate::settings::HostSettings;
use qs_client::DemoFrameError;

mod seat;

use seat::{SeatView, SeatWindow, Shared};

/// Map units a second walking, and running with Shift.
const SPEEDS: [f32; 2] = [320.0, 960.0];

/// Whether the window holds the mouse, as an engine does in play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pointer {
    /// The pointer is the system's; a click in the window captures it.
    Free,
    /// The pointer is hidden and locked: moving the mouse turns the view, and its button
    /// fires. Escape, or the window losing focus, frees it.
    Captured,
}

/// `Host_FilterTime`: no frame comes sooner than 1/72 of a second after the last, the
/// headless runs' fixed frame (CLIENT-11.1).
pub(crate) const FRAME: f64 = 1.0 / 72.0;
/// Whether a click in the game view captures the pointer for mouse look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Click {
    /// It does: the game was clicked, not an entity picked while paused.
    Capture,
    /// It does not.
    None,
}

/// The window's size when none is asked for.
const DEFAULT_SIZE: [f32; 2] = [1280.0, 800.0];
/// The depth buffer's bits.
const DEPTH_BITS: u8 = 32;
/// A triangle's corners, the indices a mesh gives each.
const TRIANGLE_CORNERS: usize = 3;
/// The longest frame the view steps by, in seconds, as `Host_FilterTime`'s longest (CLIENT-11.1).
const LONGEST_VIEW_FRAME: f32 = 0.1;
/// The shortest frame, in seconds, the title's frame rate is figured from (L-145): a frame
/// measured as taking no time is not counted as infinitely fast.
const SHORTEST_FRAME: f32 = 1e-3;
/// The benchmark's turn, in degrees a second.
const BENCHMARK_TURN: f32 = 30.0;

/// Where the game is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shell {
    /// In the host's own window, which it titles, places and closes.
    Window,
    /// In a panel of the IDE's window (ADR-0028), beside the map view's and the map editor's
    /// renderers: the window is the IDE's, so the game neither titles, places nor closes it.
    Panel,
}

impl Shell {
    /// Puts `renderer` in `state`'s callback resources as this shell's, replacing the one there.
    fn install(self, state: &egui_wgpu::RenderState, renderer: MapRenderer) {
        let mut egui_renderer = state.renderer.write();
        match self {
            Self::Window => drop(egui_renderer.callback_resources.insert(renderer)),
            Self::Panel => drop(
                egui_renderer
                    .callback_resources
                    .insert(GameRenderer(renderer)),
            ),
        }
    }

    /// `callback` as egui paints it in `rect` from this shell's renderer.
    fn paint(self, rect: egui::Rect, callback: MapCallback) -> egui::epaint::PaintCallback {
        match self {
            Self::Window => egui_wgpu::Callback::new_paint_callback(rect, callback),
            Self::Panel => egui_wgpu::Callback::new_paint_callback(rect, GameCallback(callback)),
        }
    }
}

impl Args {
    /// Opens the window on the map `loaded` holds and runs the game until it closes or the
    /// bridge's client stops it.
    pub(crate) fn run_window(&self, loaded: Loaded, bridge: Option<Bridge>) -> Result<(), Error> {
        let args = self.clone();
        let benchmark = args.benchmark;
        if benchmark.is_some_and(|seconds| !seconds.is_finite() || seconds <= 0.0) {
            return Err(Error::Usage(
                "--benchmark needs a positive number of seconds".to_owned(),
            ));
        }
        let position = args
            .position
            .as_deref()
            .and_then(|values| <[f32; 2]>::try_from(values).ok());
        let size = args
            .size
            .as_deref()
            .and_then(|values| <[f32; 2]>::try_from(values).ok())
            .unwrap_or(DEFAULT_SIZE);
        let mut viewport = egui::ViewportBuilder::default()
            .with_title(format!("QuakeC Studio preview: {}", loaded.map))
            .with_inner_size(size);
        if let Some(at) = position {
            viewport = viewport.with_position(at);
        }
        let mut wgpu_options = egui_wgpu::WgpuConfiguration::default();
        if benchmark.is_some() {
            wgpu_options.surface.present_mode = wgpu::PresentMode::AutoNoVsync;
        }
        let options = eframe::NativeOptions {
            viewport,
            renderer: eframe::Renderer::Wgpu,
            depth_buffer: DEPTH_BITS,
            wgpu_options,
            ..eframe::NativeOptions::default()
        };
        let failure: Rc<RefCell<Option<Error>>> = Rc::default();
        let failed = Rc::clone(&failure);
        eframe::run_native(
            "quakec-engine",
            options,
            Box::new(move |cc| {
                let state = cc
                    .wgpu_render_state
                    .as_ref()
                    .ok_or("eframe started without wgpu")?;
                let mut viewer = Viewer::new(args, loaded, bridge, state, Shell::Window);
                viewer.failure = failed;
                // BRIDGE-4.10: Wayland lets a client neither move nor raise its window.
                let wayland = cc
                    .display_handle()
                    .is_ok_and(|handle| matches!(handle.as_raw(), RawDisplayHandle::Wayland(_)));
                if wayland {
                    viewer.game.set_screen(Screen::FixedWindow);
                }
                Ok(Box::new(viewer))
            }),
        )
        .map_err(|e| Error::Window(e.to_string()))?;
        // CLIENT-12.4: a game that could not start stops the host with why.
        failure.take().map_or(Ok(()), Err)
    }
}

impl Viewer {
    /// What an agent's play does once the player's client has read the frame (AGPLAY-2.1,
    /// AGPLAY-3.2, AGPLAY-3.7).
    fn answer_play(&mut self) {
        let font = self.client.console_font();
        let mut side = Side {
            client: &mut self.client,
            input: &mut self.input,
            rand: &mut self.rand,
            seats: &mut self.seats,
            demo: self.demos.playing(),
            text_size: text_size(self.mesh.look),
            font,
        };
        self.game.answer_play(&mut side);
    }

    /// The game of `loaded` drawn on `state`'s device in `shell`, served to `bridge`'s client.
    fn new(
        args: Args,
        loaded: Loaded,
        bridge: Option<Bridge>,
        state: &egui_wgpu::RenderState,
        shell: Shell,
    ) -> Self {
        let benchmark = args.benchmark;
        let stats = args.stats;
        let fly = args.fly || benchmark.is_some();
        let Loaded {
            map,
            mesh,
            play,
            camera,
            game,
            audio,
            client,
            bsp,
            describer,
            rand,
            printed,
            client_link: _,
            demos,
        } = loaded;
        // The console's first lines: the host's, as `Host_Init` prints the engine's, then what the
        // map's first frame printed (CLIENT-1.7).
        // CON-5.6: QuakeSpasm's text size in its look, whose console is as wide as the window.
        let mut console = Console::with_text_size(text_size(mesh.look));
        console.set_font(client.console_font());
        let banner = format!("QuakeC Studio preview host {}\n", env!("CARGO_PKG_VERSION"));
        console.print(banner.as_bytes(), 0.0);
        for text in &printed {
            console.print(text, 0.0);
        }
        let triangles = mesh
            .indices
            .len()
            .checked_div(TRIANGLE_CORNERS)
            .unwrap_or(0);
        let camera_origin = camera.origin;
        let look = mesh.look;
        shell.install(
            state,
            MapRenderer::new(
                &state.device,
                &state.queue,
                (state.target_format, wgpu::TextureFormat::Depth32Float),
                &mesh,
                &play.assets(),
            ),
        );
        let mut game = game;
        if shell == Shell::Panel {
            // The IDE's window is not the game's to place (BRIDGE-4.10).
            game.set_screen(Screen::FixedWindow);
        }
        // Screenshots are drawn offscreen on the window's own device (BRIDGE-4.9).
        let drawer = Some(Drawer::new(Offscreen::from_state(
            state.clone(),
            wgpu::TextureFormat::Depth32Float,
        )));
        let config_file = args.definition.config_path();
        // H2-27: Hexen II's menu, with its big font, for a Hexen II client.
        let menu = describer.menu(&client);
        let mut viewer = Self {
            state: state.clone(),
            shell,
            panel: None,
            closed: false,
            failure: Rc::default(),
            shown: None,
            drawer,
            remote_shot: RemoteShot::Idle,
            args,
            map,
            mesh,
            camera,
            triangles,
            play,
            game,
            audio,
            bridge,
            client,
            demos,
            bsp,
            describer,
            rand,
            fly,
            pointer: Pointer::Free,
            placed: None,
            eye: camera_origin,
            last_set: [f32::NAN; 2],
            clock: HostClock::default(),
            surfaces: SurfaceSettings::new(look),
            started: Instant::now(),
            last: Instant::now(),
            benchmark,
            stats,
            frames: 0,
            slowest: 0.0,
            worked: 0.0,
            longest_work: 0.0,
            console,
            dest: KeyDest::Game,
            menu,
            bindings: Bindings::new(),
            input: Input::new(),
            motion: [0.0; 2],
            modifiers: egui::Modifiers::NONE,
            config_file,
            seats: Vec::new(),
            loading: Loading::Idle,
        };
        viewer.seat_players(ClientLink::Connected);
        viewer
    }

    /// `Host_WriteConfiguration` at `Host_Shutdown` (INPUT-4.1): the configuration written to
    /// the host's own file, never to the game's directory.
    fn write_configuration(&self) {
        let Some(path) = &self.config_file else {
            return;
        };
        let mlook = if self.input.held(Button::MLook) {
            MouseLook::Held
        } else {
            MouseLook::Released
        };
        let text = configuration(
            &self.bindings.write(),
            &self.game.world().archived_settings(),
            mlook,
        );
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(path, text));
        if let Err(error) = written {
            tracing::warn!(%error, path = %path.display(), "Couldn't write the configuration");
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one host frame in Host_Frame's order: input, the server, the client, the sound and the draw, read as one"
    )]
    fn frame(&mut self, ui: &mut egui::Ui) {
        let now = Instant::now();
        let frame = now.duration_since(self.last).as_secs_f32();
        let seconds = frame.min(LONGEST_VIEW_FRAME);
        self.last = now;
        let rect = ui.max_rect();
        let response = ui.allocate_rect(rect, egui::Sense::click());
        if self.shell == Shell::Panel {
            self.panel = Some(response.id);
            // The game's keys are its own while it has the keyboard, the arrows, Tab and Escape
            // among them, which egui would otherwise move its focus with.
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
        }
        // In a panel the window's keys are the game's only while the panel has the keyboard: a
        // click in it takes it, and a click elsewhere, or another widget's focus, gives it up.
        if self.shell == Shell::Panel && response.clicked() {
            response.request_focus();
        }
        if self.shell == Shell::Window || response.has_focus() {
            self.type_keys(ui);
            self.bind_keys(ui);
        }
        let clicked = response.clicked() && self.dest == KeyDest::Game;
        // BRIDGE-3.5: a click in the paused game picks the edict under it for the IDE.
        let picked = clicked && self.game.paused();
        if picked
            && let Some(at) = response.interact_pointer_pos()
            && rect.width() > 0.0
            && rect.height() > 0.0
        {
            self.game.clicked(
                (at.x - rect.left()) / rect.width(),
                (at.y - rect.top()) / rect.height(),
            );
        }
        let click = if clicked && !picked {
            Click::Capture
        } else {
            Click::None
        };
        self.hold_pointer(ui, click);
        // The bridge's commands run between two server frames (BRIDGE-4.3).
        self.serve_bridge(ui);
        // VIEW-7.7: with the plaque drawn and its level not yet loaded the old level runs no
        // frame and no command, as `Host_Changelevel_f` spawns the server with none between;
        // the rest of the command buffer runs on the new level.
        let plaque_waits = self.loading.waits();
        // AGPLAY-1.2: the buttons the bridge's `input` held reach this frame's move, as a key's
        // `+` command does.
        if !plaque_waits {
            self.client_commands();
        }
        if let Some(swap) = self.game.take_swap() {
            self.draw_swap(swap);
        }
        // AGPLAY-1.5: an advance runs whole host frames of 1/72 of a second, one a window
        // frame, whatever the wall clock says.
        let advancing = self.game.advancing();
        let seconds = if advancing {
            frametime_f32(FRAME)
        } else {
            seconds
        };
        if self.fly {
            // AGPLAY-1.3: the player makes no move while the free camera flies, so a turn
            // asked for then is dropped rather than made later.
            _ = self.game.take_turn();
            self.fly_around(ui, seconds);
        } else {
            self.steer(seconds);
        }
        // CLIENT-11: the host's frame, none while it is too soon for one.
        let host_frame = if plaque_waits {
            None
        } else if advancing {
            Some(FRAME)
        } else {
            self.filter_time(seconds)
        };
        // CLIENT-10.6: while a demo plays the server stands still, and the client's frame is
        // the host's; AGPLAY-1.5: it counts toward an advance as the demo's.
        let frametime = if self.demos.playing() {
            Demos::console_frame(&mut self.game, &mut self.client);
            if host_frame.is_some() {
                self.game.advanced(AdvanceEnd::Done);
            }
            host_frame.unwrap_or(0.0)
        } else {
            host_frame.map_or(0.0, |frametime| {
                // H2-28.7: uHexen2's long frame runs the server in slices. A slice that does
                // not run (a pause, or a stop at a breakpoint) ends them, and the client moves
                // by the slices that ran.
                let (slices, frametime) = self.clock.adaptive(self.mesh.look, frametime);
                let mut ran = 0.0;
                for slice in &slices {
                    let moved = self.advance(*slice);
                    if moved <= 0.0 {
                        return ran;
                    }
                    ran += moved;
                }
                frametime
            })
        };
        // The progs' `localcmd` and `stuffcmd` reach the client's commands too.
        if !plaque_waits {
            self.client_commands();
        }
        // PHYS-13.14, H2-27.15: with no server the console is forced up, `con_forcedup`, and
        // the game's keys type in it, as `Key_Event` sends a console key with
        // "`key_dest == key_game && (!con_forcedup || !consolekeys[key])`"; not under an
        // intermission that hides it.
        if self.connection() == Connection::Disconnected
            && self.dest == KeyDest::Game
            && !self.client.menus_hidden()
        {
            self.dest = KeyDest::Console;
        }
        self.apply_settings();
        // PHYS-13.6: a level with what the player carries, a save, a load or quit; VIEW-7.7: a
        // level the client reconnects to loads after a frame with the loading plaque.
        let pending = self
            .loading
            .take_action()
            .map(|action| (action, ActionFrom::Plaque));
        let next = pending.or_else(|| self.game.host_action().map(|a| (a, ActionFrom::Host)));
        if let Some((action, from)) = next {
            if matches!(self.loading, Loading::Idle) && self.begins_loading_plaque(&action) {
                self.loading = Loading::Drawn {
                    action: Box::new(action),
                    plaque: None,
                    since: self.started.elapsed().as_secs_f64(),
                };
            } else {
                let to_game = action.removes_console(self.args.definition);
                match self
                    .args
                    .act(&mut self.game, action, (&mut self.demos, &mut self.client))
                {
                    Acted::Load(loaded) => {
                        self.change_level(*loaded);
                        // AGPLAY-3.3: the frame that loaded a level is checked as it ends.
                        self.answer_play();
                        if to_game {
                            self.dest = KeyDest::Game;
                        }
                        self.paint_plaque(ui, rect);
                        // The other players' windows are shown each frame, or they close.
                        self.show_seats(ui.ctx(), seconds);
                        return;
                    }
                    Acted::Quit => self.closed = true,
                    Acted::Stay => self.loading.stayed(from),
                }
            }
        }
        self.serve_bridge(ui);
        // The client reads what the server wrote and advances its clock by the server's
        // frame, as the host does when both run in one process.
        // QW-14.9: a QuakeWorld client runs its own frames, sending and reading its packets.
        // QW-21.12: a QuakeWorld client's clock stands while the game does, so a game the IDE
        // holds does not time out.
        let client_seconds = if self.game.stands() {
            0.0
        } else {
            f64::from(seconds)
        };
        let read = if self.connection() == Connection::Disconnected {
            // H2-27.15: with no server the client reads nothing.
            Ok(Vec::new())
        } else if match self.client.game_state() {
            GameState::QuakeWorld(_) => true,
            GameState::Quake | GameState::Hexen2(_) => false,
        } {
            // QW-26: a demo being recorded by the client, or one played in its server's place.
            self.demos
                .frame_quakeworld(
                    &mut self.client,
                    (client_seconds, self.started.elapsed().as_secs_f64()),
                    (&mut self.describer, &mut self.rand),
                    &mut self.game,
                )
                .map_err(DemoFrameError::Parse)
        } else {
            let packets = Loopback::FIRST.receive(self.game.world_mut());
            // CLIENT-10.2, CLIENT-10.6: a demo being recorded takes each packet, and one being
            // played is read in their place.
            self.demos.frame(
                &mut self.client,
                (
                    frametime_f32(frametime),
                    self.started.elapsed().as_secs_f64(),
                    &packets,
                ),
                (&mut self.describer, &mut self.rand),
                &mut self.game,
            )
        };
        match read {
            Ok(events) => {
                Loopback::FIRST.answer(self.game.world_mut(), &events);
                // QW-14.2: a QuakeWorld client's models arrive after its level loaded.
                if events
                    .iter()
                    .any(|event| matches!(event, Event::NewMap { .. }))
                {
                    self.load_models();
                }
                // QW-24.6: a new game directory's `Host_WriteConfiguration`.
                if events
                    .iter()
                    .any(|event| matches!(event, Event::WriteConfiguration))
                {
                    self.write_configuration();
                }
                self.print_events(&events);
                self.game.bridge_prints(&events);
                // QW-18.1: the server's `cmd snap`.
                self.remote_shot.ask_for(&events);
                self.audio.handle(&events, &mut self.rand);
            }
            Err(error) => tracing::warn!(%error, "client"),
        }
        // AGPLAY-2.1, AGPLAY-3.2: once the client has read the frame, the advance's conditions
        // are checked, the copies made and the digests answered, which the next frame's
        // bridge sends.
        self.answer_play();
        // L-86: each other local player's client reads what its own slot was sent.
        let realtime = self.started.elapsed().as_secs_f64();
        for view in &mut self.seats {
            view.read(
                &mut self.game,
                (frametime_f32(frametime), client_seconds),
                (&mut self.describer, &mut self.rand),
                realtime,
            );
        }
        let aspect = rect.width() / rect.height().max(1.0);
        if self.benchmark.is_some() {
            // A slow turn, so the whole view around the start is drawn. The first frame
            // starts the clock: the window's own appearance is not the renderer's.
            self.camera
                .turn(Degrees::new(seconds * BENCHMARK_TURN), Degrees::new(0.0));
            if self.frames == 0 {
                self.started = now;
            } else {
                self.slowest = self.slowest.max(frame);
            }
            self.frames = self.frames.saturating_add(1);
        }
        let time = now.duration_since(self.started);

        let mut scene = self.client.scene();
        self.bsp.measure_light_level(&mut self.client, &scene);
        let (origin, angles) = if self.fly {
            (
                self.camera.origin,
                [self.camera.pitch.get(), self.camera.yaw.get(), 0.0],
            )
        } else {
            (scene.view.origin, scene.view.angles)
        };
        self.eye = origin;
        // VIEW-4.10: `R_SetupFrame` tints the view by the drawn map's leaf at this frame's eye.
        self.client
            .tint(&mut scene, contents_at(self.bsp.bsp(), origin));
        self.game.set_eye(Eye {
            origin,
            angles,
            // The view's width as it is drawn: the free camera's own, else widened by the look
            // (REND-13.6).
            fov_x: if self.fly {
                self.camera.fov_x.get()
            } else {
                self.mesh
                    .look
                    .fov_x(scene.view.fov_x, aspect, self.play.canvases.fov_adapt)
            },
            aspect,
        });
        // `S_Update (r_origin, vpn, vright, vup)`, once a host frame.
        self.audio.update(
            self.bsp.bsp(),
            scene.view.origin,
            scene.view.angles,
            f64::from(seconds),
        );
        // REND-13.7: QuakeSpasm's 2D layer is the window's own size in points; GLQuake's keeps
        // its 640 wide console, as tall as the window's shape.
        self.play.screen = layer_size(self.mesh.look, rect);
        let realtime = self.started.elapsed().as_secs_f64();
        self.client.set_realtime(realtime);
        let mut hud = self.client.hud(self.play.screen, self.dest);
        // VIEW-7.7: "`never a console with loading plaque`", nor a menu; H2-27.6: nor under
        // an intermission with `INTERMISSION_NO_MENUS`.
        let plaque = matches!(self.loading, Loading::Drawn { .. });
        let hidden = plaque || self.client.menus_hidden();
        if !hidden {
            hud.set_console(self.console_items(frametime_f32(host_frame.unwrap_or(0.0))));
        }
        let console_down = !hud.console.is_empty() && self.dest != KeyDest::Game;
        let settings = self.menu_settings();
        let commands: Vec<&str> = self
            .menu
            .bindings()
            .iter()
            .map(|(command, _)| *command)
            .collect();
        let bound = self.bindings.names_for(&commands);
        let (menu, events) = self.menu.draw(
            &MenuFrame {
                dest: self.dest,
                host_time: realtime,
                realtime,
                frametime: host_frame,
                console_down,
                console_forced: self.console_hold(),
                screen_height: self.play.screen[1],
                settings,
                bound,
            },
            &mut self.rand,
        );
        if !hidden {
            hud.menu = menu;
        }
        self.menu_events(events);
        let mut callback = self
            .play
            .frame(&scene, &hud, self.bsp.bsp(), &mut self.mesh, aspect);
        if self.fly {
            let mut view = View::new(
                self.camera.clip_from_world(aspect),
                self.camera.origin,
                time.as_secs_f32(),
            );
            view.fog = callback.view.fog;
            view.screen = callback.view.screen;
            callback.view = view;
            callback.weapon = Default::default();
        }
        let entities = callback
            .models
            .draws
            .len()
            .saturating_add(callback.sprites.draws.len());
        if self.remote_shot.is_asked() {
            // QW-18.4, QW-18.7: `snap` reads this frame, drawn again offscreen as `screenshot`
            // draws it.
            let size = pixel_size(ui, rect);
            let shell = self.shell;
            let drawer = self.drawer.as_mut();
            let shown = callback.clone();
            let name = self
                .game
                .world()
                .local_userinfo_value(qs_sim::ClientId::FIRST, b"name");
            let events = self
                .remote_shot
                .take(&mut self.client, &self.play, &name, || {
                    let drawn = drawer.map(|drawer| match shell {
                        Shell::Window => drawer.draw(shown, size),
                        Shell::Panel => drawer.draw(GameCallback(shown), size),
                    })?;
                    drawn
                        .inspect_err(|error| tracing::warn!(%error, "remote screenshot"))
                        .ok()
                });
            self.print_events(&events);
        }
        if self.game.wants_screenshot() {
            // BRIDGE-4.9: the frame drawn again offscreen at the window's size, from the same
            // callback, on the window's device.
            let size = pixel_size(ui, rect);
            let shell = self.shell;
            let drawn = self.drawer.as_mut().map(|drawer| match shell {
                Shell::Window => drawer.draw(callback.clone(), size),
                Shell::Panel => drawer.draw(GameCallback(callback.clone()), size),
            });
            match drawn {
                Some(Ok(frame)) => self.game.screenshot_taken(&frame),
                Some(Err(why)) => self.game.screenshot_failed(&why.to_string()),
                None => self.game.screenshot_failed("no GPU device"),
            }
        }
        if self.shell == Shell::Panel {
            let size = pixel_size(ui, rect);
            self.shown = Some((callback.clone(), size));
        }
        if let Loading::Drawn { plaque, .. } = &mut self.loading {
            // The screen is held while the level loads and signs on, as id's stays on the
            // display while `scr_disabled_for_loading` draws nothing.
            let size = pixel_size(ui, rect);
            let drawn = self.drawer.as_mut().map(|drawer| match self.shell {
                Shell::Window => drawer.draw(callback.clone(), size),
                Shell::Panel => drawer.draw(GameCallback(callback.clone()), size),
            });
            *plaque = match drawn {
                Some(Ok(frame)) => Some(ui.ctx().load_texture(
                    PLAQUE_TEXTURE,
                    egui::ColorImage::from_rgba_unmultiplied(
                        [frame.width, frame.height].map(|n| usize::try_from(n).unwrap_or(0)),
                        &frame.rgba,
                    ),
                    egui::TextureOptions::LINEAR,
                )),
                Some(Err(error)) => {
                    tracing::warn!(%error, "loading plaque");
                    None
                }
                None => None,
            };
        }
        if !self.paint_plaque(ui, rect) {
            ui.painter().add(self.shell.paint(rect, callback));
        }
        self.show_seats(ui.ctx(), seconds);
        // egui's fonts are not bundled (their licenses are outside deny.toml's), so the stats,
        // when asked for, go in the title bar.
        if self.shell == Shell::Window {
            let figures = FrameFigures {
                triangles: self.triangles,
                entities,
                // The eye: the client's in play, the free camera's with `--fly`.
                eye: self.eye,
                fps: 1.0 / seconds.max(SHORTEST_FRAME),
            };
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Title(
                self.stats.title(&self.map, &figures),
            ));
        }
        ui.ctx().request_repaint();
        if let Some(limit) = self.benchmark {
            let work = now.elapsed().as_secs_f32();
            self.worked += work;
            self.longest_work = self.longest_work.max(work);
            let elapsed = time.as_secs_f32();
            if elapsed >= limit && self.frames > 1 {
                let frames = f64::from(self.frames.saturating_sub(1));
                let mut out = std::io::stdout().lock();
                writeln!(
                    out,
                    "benchmark: {} {:.0} fps average over {} frames in {elapsed:.1} s, slowest \
                     frame {:.1} ms, work per frame {:.2} ms average and {:.2} ms longest",
                    self.map,
                    frames / f64::from(elapsed),
                    self.frames.saturating_sub(1),
                    self.slowest * 1000.0,
                    f64::from(self.worked) / frames * 1000.0,
                    self.longest_work * 1000.0
                )
                .ok();
                self.closed = true;
                self.benchmark = None;
            }
        }
    }

    /// Loads `map` in place of this one, the player carrying `carried`, and gives the
    /// renderer its world (PHYS-10.4); a map that does not load leaves this one running.
    fn change_level(&mut self, loaded: Loaded) {
        let Loaded {
            map,
            mesh,
            play,
            camera,
            game,
            audio,
            client,
            bsp,
            describer,
            rand,
            printed,
            client_link,
            // The host keeps the demos it had: one may be recording or playing.
            demos: _,
        } = loaded;
        let realtime = self.started.elapsed().as_secs_f64();
        for text in &printed {
            self.console.print(text, realtime);
        }
        self.triangles = mesh
            .indices
            .len()
            .checked_div(TRIANGLE_CORNERS)
            .unwrap_or(0);
        self.map = map;
        // REND-13.15: the next level's surfaces are as the settings left them.
        let surfaces = self.mesh.surfaces;
        self.mesh = mesh;
        self.mesh.set_surfaces(surfaces);
        self.play = play;
        self.install_renderer();
        self.eye = camera.origin;
        self.camera = camera;
        let old = core::mem::replace(&mut self.game, game);
        self.game.carry_from(old);
        self.client = client;
        // NET-7.13: each local player plays on in the next level in its own window, its client
        // made from the new level's first one (`Seat::new`), or kept (QW-22.4).
        self.seat_players(client_link);
        self.audio = audio;
        self.bsp = bsp;
        self.describer = describer;
        self.rand = rand;
        self.last_set = [f32::NAN; 2];
        self.clock.restart();
    }

    /// Reads the models the client precached into the play and gives the renderer them, as a
    /// QuakeWorld client's list arrives over the signon's frames (QW-14.2); the models read
    /// before one that does not are drawn, and it is warned of.
    fn load_models(&mut self) {
        if let Err(error) =
            self.describer
                .load_models(&mut self.play, &mut self.client, self.bsp.bsp())
        {
            tracing::warn!(%error, "models");
        }
        self.install_renderer();
    }

    /// The swap waiting for its BSP to be drawn (BRIDGE-4.17): the mesh made from the new build,
    /// the brush entities placed by their new models, then the swap put in place and the mesh,
    /// its renderer and the BSP the view reads with it; a build that does not draw is refused,
    /// and the old one stays drawn.
    fn draw_swap(&mut self, swap: PendingSwap) {
        let palette = self.play.palette().clone();
        let mesh = self.describer.map_mesh(
            (&self.map, swap.bsp().bytes()),
            self.game.world(),
            (&palette, self.mesh.look),
        );
        let WorldMesh {
            mesh,
            instances,
            printed,
        } = match mesh {
            Ok(mesh) => mesh,
            Err(why) => {
                let _refused = self.game.finish_swap(swap, Err(why));
                return;
            }
        };
        let Some(bsp) = self.game.finish_swap(swap, Ok(())) else {
            return;
        };
        if let Some(line) = printed {
            self.game.console_print(line);
        }
        self.play.set_instances(instances);
        self.triangles = mesh
            .indices
            .len()
            .checked_div(TRIANGLE_CORNERS)
            .unwrap_or(0);
        let surfaces = self.mesh.surfaces;
        self.mesh = mesh;
        self.mesh.set_surfaces(surfaces);
        self.install_renderer();
        self.bsp = bsp;
    }

    /// `Host_FilterTime` after `seconds` of the window in the look (CLIENT-11.1,
    /// CLIENT-11.2): the host's frame time, none when it is too soon for a frame; and
    /// `Max_Fps_f`'s warning when `host_maxfps` changed past 72.
    fn filter_time(&mut self, seconds: f32) -> Option<f64> {
        let look = self.mesh.look;
        let world = self.game.world();
        let settings = ClockSettings::read(|name| world.setting(name));
        if let Some(warning) = self.clock.maxfps_warning(look, settings.maxfps) {
            self.game.console_line(warning);
        }
        // CLIENT-11.3: "`if (!cls.timedemo && ...)`".
        let pace = if self.demos.timedemo() {
            FramePace::Unlimited
        } else {
            FramePace::Limited
        };
        self.clock.filter(seconds, look, settings, pace)
    }

    /// One server frame of `frametime`, the host's (CLIENT-11); the frame's length, 0 when the
    /// game is paused and none ran.
    fn advance(&mut self, frametime: f64) -> f64 {
        // PHYS-11.9: the menu or the console up pauses the game.
        self.game.world_mut().set_focus(focus(self.dest));
        if self.game.frame(frametime) {
            frametime
        } else {
            0.0
        }
    }

    /// Answers the bridge's messages and sends the game's events; closes the window when the
    /// client asked the host to stop or went away (BRIDGE-1.1, BRIDGE-2.5).
    fn serve_bridge(&mut self, ui: &egui::Ui) {
        if self.bridge.is_none() {
            // No one hears the events of a game played on its own.
            drop(self.game.take_events());
            return;
        }
        let running = self.serve_or_fail();
        if let Some(asked) = self.placed.take() {
            // The frame the windowing system gave, a frame after it was asked for.
            let outer = ui.input(|input| input.viewport().outer_rect);
            tracing::info!(?asked, ?outer, "window placed");
        }
        if let Some(placement) = self.game.take_placement() {
            place(ui.ctx(), placement);
            self.placed = Some(placement);
        }
        if !running {
            self.closed = true;
        }
    }

    /// Captures the mouse on a click and frees it on Escape or when the window loses focus;
    /// while it is held, its motion turns the view (`IN_MouseMove`).
    fn hold_pointer(&mut self, ui: &egui::Ui, click: Click) {
        let clicked = click == Click::Capture;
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
            Pointer::Free if clicked => Pointer::Captured,
            // The console and the menus take the keys and free the mouse, as QuakeSpasm's
            // `IN_Deactivate` does.
            Pointer::Captured if escape || !focused || self.dest != KeyDest::Game => Pointer::Free,
            same => same,
        };
        if next != self.pointer {
            self.set_pointer(ui.ctx(), next);
        } else if self.pointer == Pointer::Captured && self.fly {
            // The free camera turns as the mouse look of INPUT-2.4 would.
            let world = self.game.world();
            let setting = |name: &str| world.setting(name).unwrap_or(0.0);
            let sensitivity = setting("sensitivity");
            let yaw = -motion[0] * sensitivity * setting("m_yaw");
            let pitch = motion[1] * sensitivity * setting("m_pitch");
            self.camera.turn(Degrees::new(yaw), Degrees::new(pitch));
        } else if self.pointer == Pointer::Captured {
            self.motion[0] += motion[0];
            self.motion[1] += motion[1];
        }
    }

    /// Captures the mouse for the game or gives it back to the system.
    fn set_pointer(&mut self, ctx: &egui::Context, pointer: Pointer) {
        let (grab, visible) = match pointer {
            Pointer::Captured => (egui::CursorGrab::Locked, false),
            Pointer::Free => (egui::CursorGrab::None, true),
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::CursorGrab(grab));
        ctx.send_viewport_cmd(egui::ViewportCommand::CursorVisible(visible));
        self.pointer = pointer;
    }

    /// `Key_Event` for the bindings (INPUT-3.2): each key going down that runs its binding
    /// for the key destination adds it to the console's buffer, and each key going up adds
    /// its `+` binding's `-` command whatever has the keys. Repeats are dropped, the modifier
    /// keys come from egui's modifier state, and the mouse's buttons and wheel count only
    /// while the window holds the mouse.
    fn bind_keys(&mut self, ui: &egui::Ui) {
        let (events, modifiers) = ui.input(|input| (input.events.clone(), input.modifiers));
        let mut keys: Vec<(u8, bool)> = Vec::new();
        let before = modifier_keys(self.modifiers);
        for (now, was) in modifier_keys(modifiers).into_iter().zip(before) {
            if now.1 != was.1 {
                keys.push(now);
            }
        }
        self.modifiers = modifiers;
        let held = self.pointer == Pointer::Captured
            || (self.dest == KeyDest::Menu && self.menu.grabbing());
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
                    // A wheel step is a key going down and up at once, as QuakeSpasm sends it.
                    if let Some(k) = wheel_key(delta.y) {
                        keys.push((k, true));
                        keys.push((k, false));
                    }
                }
                _ => {}
            }
        }
        for (key, down) in keys {
            // MENU-8.3: the keys menu's wait takes the next key going down, whatever it is.
            if down && self.dest == KeyDest::Menu && self.menu.grabbing() {
                let name = key_name(key);
                let grabbed = match key {
                    K_ESCAPE => Grabbed::Escape,
                    b'`' => Grabbed::Backquote,
                    _ => Grabbed::Key(&name),
                };
                let events = self.menu.grab(grabbed);
                self.menu_events(events);
                continue;
            }
            // H2-27.6: "`if (cl.intermission == 12 && down) Cbuf_AddText ("map keep1\n");`",
            // for any key but Escape, which `Key_Event` handled before it.
            if down && self.client.key_starts_mission(key) {
                self.run_line(MISSION_PACK_START);
            }
            let text = if down {
                if !runs_binding(key, self.dest) {
                    continue;
                }
                if let Some(notice) = self.bindings.unbound_notice(key) {
                    let realtime = self.started.elapsed().as_secs_f64();
                    self.console.print(notice.as_bytes(), realtime);
                }
                self.bindings.down(key)
            } else {
                self.bindings.up(key)
            };
            if let Some(text) = text {
                self.run_line(text.strip_suffix(b"\n").unwrap_or(&text));
            }
        }
    }

    /// The player for a frame of `seconds` (INPUT-2): the buttons the bindings hold, the
    /// mouse's motion and the settings turn the view and make the command for the next server
    /// frame, as `CL_AdjustAngles`, `CL_BaseMove` and `IN_MouseMove` do; the eye is the
    /// client's.
    fn steer(&mut self, seconds: f32) {
        // The server's `svc_setangle` turned the client's view: follow it.
        let [pitch, yaw, _] = self.client.viewangles();
        if pitch.to_bits() != self.last_set[0].to_bits()
            || yaw.to_bits() != self.last_set[1].to_bits()
        {
            self.camera.pitch = Degrees::new(pitch);
            self.camera.yaw = Degrees::new(yaw);
        }
        // AGPLAY-1.3: the bridge's `input` turns the view before the move.
        let turn = self.game.take_turn();
        if let Some(turn) = turn {
            let [pitch, yaw] = turn.applied([self.camera.pitch.get(), self.camera.yaw.get()]);
            self.camera.pitch = Degrees::new(pitch);
            self.camera.yaw = Degrees::new(yaw);
        }
        let world = self.game.world();
        let settings = MoveSettings::read(&|name| world.setting(name).unwrap_or(0.0));
        let motion = mouse_motion(self.dest, core::mem::take(&mut self.motion));
        let mut angles = [self.camera.pitch.get(), self.camera.yaw.get(), 0.0];
        let (mut cmd, drift) = self.input.frame(&settings, seconds, &mut angles, motion);
        // H2-17.6: the inventory slot the status bar chose rides with the move.
        self.client.select_into(&mut cmd);
        self.camera.pitch = Degrees::new(angles[0]);
        self.camera.yaw = Degrees::new(angles[1]);
        self.client.set_viewangles(angles);
        self.client.set_move(cmd);
        self.last_set = [self.camera.pitch.get(), self.camera.yaw.get()];
        // AGPLAY-1.12: a turn stops the pitch drift, as a look key does.
        if drift.stop || turn.is_some() {
            self.client.stop_pitch_drift();
        }
        if drift.start {
            self.client.start_pitch_drift();
        }
        Loopback::FIRST.send(self.game.world_mut(), cmd);
    }

    /// The keys the console takes (CON-4): the backquote toggles it, as id1's `default.cfg`
    /// binds it to `toggleconsole` (CON-4.8); while it is open the keys and text go to its line,
    /// Escape leaves it as `M_ToggleMenu_f` does from the console, and an entered line runs
    /// through qs-sim's console path, what it prints printed in the console.
    fn type_keys(&mut self, ui: &egui::Ui) {
        let events = ui.input(|input| input.events.clone());
        let realtime = self.started.elapsed().as_secs_f64();
        let height = self.play.screen[1];
        for event in events {
            // MENU-8.3: while the keys menu waits for a key, the next is its, by number.
            if self.dest == KeyDest::Menu && self.menu.grabbing() {
                break;
            }
            match event {
                egui::Event::Key {
                    key: egui::Key::Backtick,
                    pressed: true,
                    ..
                } => self.dest = self.console.backquote(self.dest, self.connection()),
                egui::Event::Key {
                    key: egui::Key::Escape,
                    pressed: true,
                    ..
                } => {
                    // `Key_Event`'s Escape: the menu's own key in the menu, else
                    // `M_ToggleMenu_f`, which from the console toggles the console (MENU-1.1).
                    match self.dest {
                        KeyDest::Console => {
                            self.dest = self.console.toggle(self.dest, self.connection());
                        }
                        KeyDest::Menu => self.menu_key(MenuKey::Escape),
                        KeyDest::Game => self.dest = self.menu.toggle(self.dest),
                    }
                }
                egui::Event::Key {
                    key, pressed: true, ..
                } if self.dest == KeyDest::Menu => {
                    if let Some(key) = menu_key(key) {
                        self.menu_key(key);
                    }
                }
                egui::Event::Text(text) if self.dest == KeyDest::Menu => {
                    for c in text.bytes() {
                        self.menu_key(MenuKey::Char(c));
                    }
                }
                egui::Event::Key {
                    key, pressed: true, ..
                } if self.dest == KeyDest::Console => {
                    if let Some(key) = console_key(key) {
                        self.console_key(key, height, realtime);
                    }
                }
                egui::Event::Text(text) if self.dest == KeyDest::Console => {
                    // The backquote and `~` are never typed (CON-4.8).
                    for c in text.bytes().filter(|&c| c != b'`' && c != b'~') {
                        self.console_key(ConsoleKey::Char(c), height, realtime);
                    }
                }
                _ => {}
            }
        }
    }

    /// `f` on the menu with what it reads of the game (MENU-3.2, MENU-6.1, MENU-7.4): the next
    /// `rand ()`, a game running, whether it may be saved, the settings and the save slots.
    fn with_menu<R>(&mut self, f: impl FnOnce(&mut Menu, &MenuGame<'_>) -> R) -> R {
        let random = self.rand.rand();
        let settings = self.menu_settings();
        let args = &self.args;
        let slots = || args.saves();
        let game = MenuGame {
            random,
            server_active: self.game.server() == Server::Active,
            can_save: self.client.intermission() == 0,
            settings,
            saves: &slots,
            keys_bound: &|command| {
                let keys = self.bindings.keys_for(command.as_bytes());
                keys.iter().flatten().count()
            },
        };
        f(&mut self.menu, &game)
    }

    /// One key into the menu, what it asks of the host done: a sound, a setting, or a line for
    /// the console, such as `map start`, `load s0` or `quit` (MENU).
    fn menu_key(&mut self, key: MenuKey) {
        let (dest, events) = self.with_menu(|menu, game| menu.key(key, game));
        self.dest = dest;
        self.menu_events(events);
    }

    /// What the menu asked of the host, done in order (MENU, H2-27).
    fn menu_events(&mut self, events: Vec<MenuEvent>) {
        for event in events {
            match event {
                MenuEvent::Sound(name) => self.audio.local(name, &mut self.rand),
                MenuEvent::Set { name, value } => {
                    self.game.set_setting(name, value);
                }
                MenuEvent::Run(line) => self.run_line(line.as_bytes()),
                MenuEvent::Unbind(command) => self.bindings.unbind_command(command.as_bytes()),
                // H2-27.3: `BGM_RestartMusic` by the music type the options left.
                MenuEvent::RestartMusic => {
                    self.audio.follow_settings(self.game.world());
                    let midi = match self.client.game_state() {
                        GameState::Hexen2(hexen2) => hexen2.midi_name().to_vec(),
                        GameState::Quake | GameState::QuakeWorld(_) => Vec::new(),
                    };
                    self.audio.restart_music(self.client.cdtrack(), &midi);
                }
                // H2-27.7: `Host_DeleteSave`, then `M_ScanSaves`.
                MenuEvent::DeleteSave(slot) => {
                    self.args.delete_hexen2_save(slot);
                    self.with_menu(Menu::scan);
                }
                // H2-27.6: `CL_SetupIntermission (12)`.
                MenuEvent::MissionPackStart => {
                    if !self.client.start_menu_intermission() {
                        tracing::warn!("no intermission 12 for a client that is not Hexen II's");
                    }
                }
                MenuEvent::PlayCd { track } => self.audio.play_cd_once(track),
            }
        }
    }

    /// The menu's settings as the host holds them, mouse look as `+mlook` holds it
    /// (MENU-7.4, H2-27.14).
    fn menu_settings(&self) -> MenuSettings {
        let world = self.game.world();
        let mut settings =
            MenuSettings::read(&|name| world.setting(name).unwrap_or(0.0), &|name| {
                world.setting_text(name).map(str::to_owned)
            });
        settings.hexen2.mlook = if self.input.held(Button::MLook) {
            MouseLook::Held
        } else {
            MouseLook::Released
        };
        settings
    }

    /// `cls.state`'s connection: none while the host runs no server (PHYS-13.14, H2-27.15).
    fn connection(&self) -> Connection {
        match self.game.server() {
            Server::Active => Connection::Connected,
            Server::Inactive => Connection::Disconnected,
        }
    }

    /// `con_forcedup`: the console forced up over the whole screen while the host runs no
    /// server, "`!cl.worldmodel || cls.signon != SIGNONS`" (CON-3.1, H2-27.15).
    fn console_hold(&self) -> ConsoleHold {
        match self.connection() {
            Connection::Connected => ConsoleHold::Sliding,
            Connection::Disconnected => ConsoleHold::Forced,
        }
    }

    /// `CL_Disconnect_f` (H2-27.15): every sound and the music stopped, the demos
    /// `CL_Disconnect` stops, and the server shut down.
    fn disconnect(&mut self) {
        self.demo_command(&ClientCommand::Disconnect);
        self.audio.stop_everything();
        self.game.shut_down_server();
    }

    /// `line` run on the console, what it prints printed and the client's commands it met
    /// run (CON-4.2, CON-6.1).
    fn run_line(&mut self, line: &[u8]) {
        self.game.type_console(line);
        self.show_printed();
        self.client_commands();
    }

    /// `svc_print`: the server's text for the console (CON-1).
    fn print_events(&mut self, events: &[Event]) {
        let realtime = self.started.elapsed().as_secs_f64();
        for event in events {
            // `Con_Print`'s `S_LocalSound ("misc/talk.wav")` for text marked 1 (CON-1.2),
            // Hexen II's `misc/comm.wav` (H2-24.7).
            if let Event::Print(text) = event
                && self.console.print(text, realtime)
            {
                self.audio
                    .local(self.console.font().talk_sound(), &mut self.rand);
            }
        }
        self.show_printed();
    }

    /// What the game's console printed, from typing, the progs, the bridge or the host, on
    /// the console on the screen (CON-1).
    fn show_printed(&mut self) {
        let realtime = self.started.elapsed().as_secs_f64();
        for line in self.game.take_printed() {
            self.console.print(&line, realtime);
        }
    }

    /// `SCR_SetUpToDrawConsole` and `SCR_DrawConsole` for a host frame of `seconds`, 0 when
    /// none ran: the console as high as it has slid, else the notify lines in the game (CON-2,
    /// CON-3, REND-13.13).
    fn console_items(&mut self, seconds: f32) -> Vec<qs_client::Placed> {
        let realtime = self.started.elapsed().as_secs_f64();
        let [_, height] = self.play.screen;
        let look = self.mesh.look;
        // REND-13.10: QuakeSpasm's console is laid out on `vid.conwidth` by `vid.conheight`.
        let [con_width, con_height] = look.console_size(self.play.screen, &self.play.canvases);
        self.console.resize(con_width);
        let world = self.game.world();
        let speed = ConsoleSpeed {
            conspeed: self.client.screen_settings().conspeed,
            timescale: ClockSettings::read(|name| world.setting(name)).console_timescale(look),
        };
        let hold = self.console_hold();
        let lines = self
            .console
            .slide(height, (hold, self.dest), seconds, speed, look.layout());
        let typing = self.dest.input_line();
        if lines > 0 && look.layout() == qs_client::Layout::QuakeSpasm {
            // CON-5: QuakeSpasm's layout, with this host's name for the version, "`con_vislines
            // = lines * vid.conheight / glheight;`".
            let version = format!("QuakeC Studio {}", env!("CARGO_PKG_VERSION"));
            let visible = lines
                .saturating_mul(con_height)
                .checked_div(height)
                .unwrap_or(lines);
            self.console
                .draw_quakespasm(visible, con_height, realtime, typing, version.as_bytes())
        } else if lines > 0 {
            let mut drawn = self.console.draw(lines, height, realtime, typing);
            // H2-28.5: uHexen2's version on its background, this host's here.
            if look.watermarks_console() {
                let version = format!("QuakeC Studio {}", env!("CARGO_PKG_VERSION"));
                Console::watermark(&mut drawn, lines, con_width, version.as_bytes());
            }
            // QW-24.5: the download bar under the console's text.
            if let Some((name, percent)) = self.client.download_progress() {
                drawn.extend(self.console.download_bar(lines, name, percent));
            }
            drawn
        } else if self.dest == KeyDest::Game {
            self.console
                .notify(realtime, self.client.screen_settings().notifytime)
        } else {
            Vec::new()
        }
    }

    /// One key into the console's line; an entered line runs (CON-4.2).
    fn console_key(&mut self, key: ConsoleKey, height: i32, realtime: f64) {
        let game = &self.game;
        let typed = self
            .console
            .key(key, height, realtime, &|partial| game.complete(partial));
        if let Typed::Run(line) = typed {
            self.run_line(&line);
        }
    }

    /// The client's settings as the console and the menus left them (CON-7.4): the view size
    /// and gamma for the view and the frame, the volumes for the mixer and the music.
    fn apply_settings(&mut self) {
        let world = self.game.world();
        let read = HostSettings::read(|name| world.setting(name), self.mesh.look);
        // VIEW-6.1: what the view's bounds moved, set as `Cvar_Set` does.
        for (name, value) in self.client.set_view_settings(read.view) {
            self.game.set_setting(name, value);
        }
        self.client.set_teamplay(read.teamplay);
        self.client.set_screen_settings(read.screen);
        self.client.set_bar_settings(read.bar);
        self.client.set_layout(self.mesh.look.layout());
        self.play.gamma = read.frame_gamma;
        self.play.contrast = read.contrast;
        read.drawing.apply(&mut self.play);
        self.audio.set_volume(read.volume);
        self.audio.set_music_volume(read.music);
        self.audio.follow_settings(self.game.world());
        // REND-13.15 to REND-13.17: a change to the surfaces' settings textures and lights
        // the map again, as QuakeSpasm's callbacks reload its textures and lightmaps.
        let surfaces = self.game.surfaces(&mut self.surfaces, self.mesh.look);
        if surfaces != self.mesh.surfaces {
            self.mesh.set_surfaces(surfaces);
            self.install_renderer();
        }
    }

    /// Gives the shell a renderer of the map's mesh and the play's models.
    fn install_renderer(&self) {
        self.shell.install(
            &self.state,
            MapRenderer::new(
                &self.state.device,
                &self.state.queue,
                (self.state.target_format, wgpu::TextureFormat::Depth32Float),
                &self.mesh,
                &self.play.assets(),
            ),
        );
    }

    /// Runs a demo command the console met (CLIENT-10); where the keys go after it: to the
    /// game when a demo started, "get rid of the menu and/or console", else where they went.
    fn demo_command(&mut self, command: &ClientCommand) -> KeyDest {
        let describer = &self.describer;
        let mut host = DemoHost {
            args: &self.args,
            game: &mut self.game,
            client: &mut self.client,
            read: &|name| describer.read(name),
        };
        match self.demos.command(command, &mut host) {
            Started::Demo => KeyDest::Game,
            Started::Nothing => self.dest,
        }
    }

    /// The console's `fog` with its words (REND-10.6), its usage printed when it shows it.
    fn fog(&mut self, words: &[Vec<u8>]) {
        let now = self.client.time();
        if let Some(usage) = self.play.fog.command_words(words, now) {
            for line in usage.lines() {
                self.game.console_line(line);
            }
        }
    }

    /// The client's commands the console met, run in order (CON-6.1).
    fn client_commands(&mut self) {
        for command in self.game.world_mut().take_client_commands() {
            self.dest = match command {
                ClientCommand::ToggleConsole => self.console.toggle(self.dest, self.connection()),
                ClientCommand::Clear => {
                    self.console.clear();
                    self.dest
                }
                // `M_ToggleMenu_f`: from the console, the console's toggle (MENU-1.1).
                ClientCommand::ToggleMenu if self.dest == KeyDest::Console => {
                    self.console.toggle(self.dest, self.connection())
                }
                ClientCommand::ToggleMenu => self.menu.toggle(self.dest),
                ClientCommand::MenuMain => self.menu.main(),
                ClientCommand::MenuSinglePlayer => {
                    let (dest, events) = self.menu.single_player();
                    self.menu_events(events);
                    dest
                }
                ClientCommand::MenuLoad => self.with_menu(Menu::load),
                ClientCommand::MenuSave => {
                    let dest = self.dest;
                    self.with_menu(|menu, game| menu.save(dest, game))
                }
                ClientCommand::MenuOptions => self.with_menu(Menu::options),
                ClientCommand::MenuKeys => self.menu.keys(),
                // H2-27.5: `menu_class`, the class menu alone.
                ClientCommand::MenuClass => self.menu.class(),
                ClientCommand::Disconnect => {
                    self.disconnect();
                    self.dest
                }
                ClientCommand::Help => self.menu.help(),
                ClientCommand::MenuQuit => {
                    let random = self.rand.rand();
                    self.menu.quit(self.dest, random)
                }
                // INPUT-1.2, INPUT-2.1: the bindings and the buttons, which print to the console.
                ClientCommand::Bind(argv) => {
                    let printed = self.bindings.bind(&argv);
                    self.print_line(printed.as_deref());
                    self.dest
                }
                ClientCommand::Unbind(argv) => {
                    let printed = self.bindings.unbind(&argv);
                    self.print_line(printed.as_deref());
                    self.dest
                }
                ClientCommand::UnbindAll => {
                    self.bindings.unbind_all();
                    self.dest
                }
                // VIEW-2.1, VIEW-4.2, VIEW-4.9: the view's commands.
                ClientCommand::CenterView => {
                    self.client.start_pitch_drift();
                    self.dest
                }
                ClientCommand::BonusFlash => {
                    self.client.bonus_flash();
                    self.dest
                }
                ClientCommand::ColorShift(words) => {
                    self.client.color_shift(&words);
                    self.dest
                }
                // REND-10.6: QuakeSpasm's `fog`, which mods stuff to change the fog in play.
                ClientCommand::Fog(words) => {
                    self.fog(&words);
                    self.dest
                }
                // HUD-1.1, QW-16.8: `sbar.c`'s scoreboard keys.
                ClientCommand::ShowScores => {
                    self.client.set_showscores(Scores::Shown);
                    self.dest
                }
                ClientCommand::HideScores => {
                    self.client.set_showscores(Scores::Hidden);
                    self.dest
                }
                ClientCommand::ShowTeamScores => {
                    self.client.set_showteamscores(Scores::Shown);
                    self.dest
                }
                ClientCommand::HideTeamScores => {
                    self.client.set_showteamscores(Scores::Hidden);
                    self.dest
                }
                ClientCommand::Impulse(n) => {
                    self.input.set_impulse(n);
                    self.dest
                }
                // H2-23.8: Hexen II's status bar keys, their sounds and impulses.
                ClientCommand::Bar(command) => {
                    let outcome = self.client.bar_command(command, self.dest);
                    if let Some(sound) = outcome.sound {
                        self.audio.local(sound, &mut self.rand);
                    }
                    if let Some(impulse) = outcome.impulse {
                        self.input.set_impulse(impulse);
                    }
                    self.dest
                }
                // QW-18.1: the client's `snap`, `nextul` and `stopul`.
                ClientCommand::RemoteScreenshot => {
                    self.remote_shot.ask();
                    self.dest
                }
                ClientCommand::NextUpload => {
                    let events = self.client.next_upload();
                    self.print_events(&events);
                    self.dest
                }
                ClientCommand::StopUpload => {
                    self.client.stop_upload();
                    self.dest
                }
                // QW-24.5, QW-25.4: the client's `skins`, `allskins` and `download`.
                ClientCommand::Skins => {
                    let events = self.client.skins_command(&mut self.describer);
                    self.print_events(&events);
                    self.dest
                }
                ClientCommand::AllSkins(words) => {
                    let events = self.client.allskins_command(&words, &mut self.describer);
                    self.print_events(&events);
                    self.dest
                }
                ClientCommand::Download(words) => {
                    let events = self.client.download_file(&words);
                    self.print_events(&events);
                    self.dest
                }
                ClientCommand::Record(_)
                | ClientCommand::ReRecord(_)
                | ClientCommand::StopDemo
                | ClientCommand::StartDemos(_)
                | ClientCommand::StopPlayback
                | ClientCommand::PlayDemo(_)
                | ClientCommand::TimeDemo(_)
                | ClientCommand::DemoLoop => self.demo_command(&command),
                // H2-17.7: `IN_CrouchDown`, "`if (Key_GetDest() == key_game)`".
                ClientCommand::Press(Button::Crouch, _) if self.dest != KeyDest::Game => self.dest,
                ClientCommand::Press(button, key) => {
                    let printed = self.input.press(button, key);
                    self.print_line(printed);
                    self.dest
                }
                ClientCommand::Release(button, key) => {
                    let world = self.game.world();
                    let lookspring = world.setting("lookspring").unwrap_or(0.0);
                    if self.input.release(button, key, lookspring).start {
                        self.client.start_pitch_drift();
                    }
                    self.dest
                }
            };
        }
    }

    /// `Con_Printf` of `text`, if any, on the console on the screen.
    fn print_line(&mut self, text: Option<&str>) {
        if let Some(text) = text {
            let realtime = self.started.elapsed().as_secs_f64();
            self.console.print(text.as_bytes(), realtime);
        }
    }

    /// The free camera of `-fly`.
    fn fly_around(&mut self, ui: &egui::Ui, seconds: f32) {
        // The keys are the console's or the menu's while either is open.
        if self.dest != KeyDest::Game {
            return;
        }
        ui.input(|input| {
            let speed = SPEEDS
                .get(usize::from(input.modifiers.shift))
                .copied()
                .unwrap_or(0.0)
                * seconds;
            let axis = |plus: egui::Key, minus: egui::Key| {
                f32::from(u8::from(input.key_down(plus)))
                    - f32::from(u8::from(input.key_down(minus)))
            };
            self.camera.travel(
                axis(egui::Key::W, egui::Key::S) * speed,
                axis(egui::Key::D, egui::Key::A) * speed,
                axis(egui::Key::Space, egui::Key::C) * speed,
            );
        });
    }

    /// `SCR_BeginLoadingPlaque` for `action` (VIEW-7.7): a level the client reconnects to,
    /// unless a demo plays and refuses it, with the client signed on, stops the sounds, clears
    /// the notify lines and puts the console away; whether the plaque is drawn.
    fn begins_loading_plaque(&mut self, action: &HostAction) -> bool {
        let HostAction::Level(next) = action else {
            return false;
        };
        if !next.connection.reconnects()
            || self.demos.playing()
            || !self.client.begin_loading_plaque()
        {
            return false;
        }
        self.audio.stop_all();
        self.console.clear_notify();
        self.console.put_away();
        true
    }

    /// `SCR_UpdateScreen` while `scr_disabled_for_loading` (VIEW-7.7): the plaque's screen
    /// held in `rect` until the client is signed on, which `SCR_EndLoadingPlaque` follows
    /// with `Con_ClearNotify`, or for 60 seconds, after which "`load failed.`" is printed;
    /// whether it is held.
    fn paint_plaque(&mut self, ui: &egui::Ui, rect: egui::Rect) -> bool {
        let Loading::Held { plaque, since } = &self.loading else {
            return false;
        };
        let realtime = self.started.elapsed().as_secs_f64();
        if self.client.signon() == CLIENT_SIGNONS {
            self.console.clear_notify();
        } else if realtime - since > LOADING_TIMEOUT {
            self.console.print(b"load failed.\n", realtime);
        } else {
            if let Some(plaque) = plaque {
                ui.painter().image(
                    plaque.id(),
                    rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
            return true;
        }
        self.loading = Loading::Idle;
        false
    }

    /// Each other local player's window for a frame of `seconds` (L-86); a player whose
    /// window closed leaves the game (NET-7.9), and is not brought into the next level.
    fn show_seats(&mut self, ctx: &egui::Context, seconds: f32) {
        let realtime = self.started.elapsed().as_secs_f64();
        let mut shared = Shared {
            game: &mut self.game,
            play: &mut self.play,
            mesh: &mut self.mesh,
            bsp: &self.bsp,
            bindings: &self.bindings,
            shell: self.shell,
            drawer: self.drawer.as_mut(),
            describer: &mut self.describer,
        };
        let mut left = Vec::new();
        self.seats.retain_mut(
            |view| match view.show(ctx, &mut shared, seconds, realtime) {
                SeatWindow::Open => true,
                SeatWindow::Closed => {
                    left.push(view.seat().player().loopback);
                    false
                }
            },
        );
        for loopback in left {
            self.game.leave(loopback);
        }
    }

    /// A window for each local player after the first the game has (NET-7.13): a player's
    /// window kept from the last level by its number, with a new client for the new level's
    /// signon. While a spawn function holds the load, the windows of the players waiting for
    /// it stay open.
    fn seat_players(&mut self, link: ClientLink) {
        let text_size = text_size(self.mesh.look);
        let mut views = core::mem::take(&mut self.seats);
        let mut seated = Vec::new();
        for player in self.game.local_players() {
            let seat = Seat::new(*player, &self.client);
            match views
                .iter()
                .position(|view| view.seat().player().number == player.number)
            {
                Some(at) => {
                    let mut view = views.swap_remove(at);
                    match link {
                        ClientLink::Connected => view.rejoined(seat),
                        ClientLink::Kept => view.kept(&self.client),
                    }
                    seated.push(view);
                }
                None => seated.push(SeatView::new(seat, text_size, self.client.console_font())),
            }
        }
        if self.game.holds_load() {
            seated.extend(views);
        }
        self.seats = seated;
    }

    /// [`GameView::serve`].
    fn serve_between_frames(&mut self) {
        if self.bridge.is_none() {
            return;
        }
        if !self.serve_or_fail() {
            self.closed = true;
        }
        if let Some(swap) = self.game.take_swap() {
            self.draw_swap(swap);
        }
        if self.game.wants_screenshot() {
            let drawn = self
                .shown
                .clone()
                .zip(self.drawer.as_mut())
                .map(|((callback, size), drawer)| drawer.draw(GameCallback(callback), size));
            match drawn {
                Some(Ok(frame)) => self.game.screenshot_taken(&frame),
                Some(Err(why)) => self.game.screenshot_failed(&why.to_string()),
                None => self.game.screenshot_failed("no frame drawn yet"),
            }
        }
        if !self.serve_or_fail() {
            self.closed = true;
        }
    }

    /// [`Bridge::serve`]: whether the game keeps running, with a failure kept for the host to
    /// stop with (CLIENT-12.4). With no bridge it keeps running.
    fn serve_or_fail(&mut self) -> bool {
        let Some(bridge) = &mut self.bridge else {
            return true;
        };
        match bridge.serve(&mut self.game, &self.client) {
            Ok(running) => running,
            Err(error) => {
                *self.failure.borrow_mut() = Some(error);
                // The bridge closed, so a client waiting on `initialize` reads its end.
                self.bridge = None;
                false
            }
        }
    }
}

/// The window's half of the game an agent plays (AGPLAY-3.5): its player's client, the keys
/// its bindings hold, the client's random source and the other local players' windows.
struct Side<'a> {
    client: &'a mut Client,
    input: &'a mut Input,
    rand: &'a mut Rand,
    seats: &'a mut Vec<SeatView>,
    demo: bool,
    /// The console's text size and font a seat's window opened for a copy lays out with.
    text_size: usize,
    font: qs_client::ConsoleFont,
}

impl PlayerSide for Side<'_> {
    fn client(&self) -> &Client {
        self.client
    }

    fn plays_demo(&self) -> bool {
        self.demo
    }

    fn copy(&self) -> PlayerCopy {
        PlayerCopy {
            client: self.client.clone(),
            input: self.input.clone(),
            rand: self.rand.clone(),
            seats: self.seats.iter().map(SeatView::copy).collect(),
        }
    }

    fn put_back(&mut self, copy: PlayerCopy) {
        *self.client = copy.client;
        *self.input = copy.input;
        *self.rand = copy.rand;
        // AGPLAY-3.6: the windows are the copy's local players': a player's window kept by
        // its number, one opened for a player who has none, and the others closed.
        let mut views = core::mem::take(self.seats);
        for (seat, input) in copy.seats {
            let player = seat.player();
            let mut view = match views.iter().position(|view| view.seat().player() == player) {
                Some(at) => views.swap_remove(at),
                None => SeatView::new(seat.clone(), self.text_size, self.font),
            };
            view.put_back((seat, input));
            self.seats.push(view);
        }
    }
}

struct Viewer {
    /// The device the game is drawn on, for the next level's renderer.
    state: egui_wgpu::RenderState,
    /// Where the game is drawn.
    shell: Shell,
    /// The panel the game is drawn in, once a frame has drawn it there: the widget whose
    /// keyboard focus gives the game the keys.
    panel: Option<egui::Id>,
    /// Whether the game stopped: it quit, or the bridge's client stopped it or went away.
    closed: bool,
    /// Why the game stopped as it started, which the host stops with (CLIENT-12.4); shared
    /// with [`Args::run_window`], which reads it once the window has closed.
    failure: Rc<RefCell<Option<Error>>>,
    /// In a panel, the frame drawn last and its size in pixels, which a `screenshot` asked for
    /// between two frames is drawn from (BRIDGE-4.9).
    shown: Option<(MapCallback, [u32; 2])>,
    /// The command line, for the next level's load.
    args: Args,
    map: String,
    mesh: MapMesh,
    camera: Camera,
    triangles: usize,
    play: Play,
    game: Game,
    audio: Audio,
    /// The IDE's connection, when the host was started with `-bridge`.
    bridge: Option<Bridge>,
    client: Client,
    /// The demo being recorded and the one being played (CLIENT-10).
    demos: Demos,
    bsp: MapBsp,
    describer: Describer,
    rand: Rand,
    fly: bool,
    /// Draws `screenshot`'s frames, and `snap`'s (QW-18.4), on the window's device.
    drawer: Option<Drawer>,
    /// A `snap` waiting for the next frame drawn (QW-18.7).
    remote_shot: RemoteShot,
    /// Whether the window holds the mouse.
    pointer: Pointer,
    /// The placement applied last frame, whose result is logged this one.
    placed: Option<Placement>,
    /// Where the eye was last frame, for the contents shift.
    eye: [f32; 3],
    /// The view angles last given to the client, to tell a `svc_setangle` from them.
    last_set: [f32; 2],
    /// The host's clock (CLIENT-11).
    clock: HostClock,
    /// The texture mode in use and the setting's text it was read from (REND-13.16).
    surfaces: SurfaceSettings,
    started: Instant,
    last: Instant,
    /// The seconds a benchmark runs, when it is one.
    benchmark: Option<f32>,
    /// Where the frame's statistics go (L-145).
    stats: Stats,
    /// The frames drawn so far.
    frames: u32,
    /// The longest frame so far, in seconds.
    slowest: f32,
    /// The seconds the frames' work on the CPU took so far: the simulation, the relighting
    /// and the paint callback's recording, without the wait for the display.
    worked: f32,
    /// The longest such work, in seconds.
    longest_work: f32,
    /// The console on the screen and where keys go (CON).
    console: Console,
    dest: KeyDest,
    /// The menu (MENU).
    menu: Menu,
    /// The keys' bindings and the buttons they hold, kept from level to level (INPUT).
    bindings: Bindings,
    input: Input,
    /// The mouse's motion since the last move, for `IN_MouseMove` (INPUT-2.4).
    motion: [f32; 2],
    /// The modifier keys as the last frame saw them, for their key events (INPUT-3.1).
    modifiers: egui::Modifiers,
    /// The host's own configuration, run after `quake.rc` and written on exit (INPUT-4).
    config_file: Option<std::path::PathBuf>,
    /// The local players after the first, each in a window of its own (L-86).
    seats: Vec<SeatView>,
    /// The loading plaque's screen while a level loads (VIEW-7.7).
    loading: Loading,
}

/// `scr_drawloading` and `scr_disabled_for_loading` (VIEW-7.7): the plaque's screen, drawn
/// before the level loads and held until the client is signed on to it.
enum Loading {
    /// The ordinary screen.
    Idle,
    /// The plaque is drawn this frame, and kept as `plaque`; `action` loads the level at the
    /// next.
    Drawn {
        action: Box<HostAction>,
        plaque: Option<egui::TextureHandle>,
        /// `scr_disabled_time`.
        since: f64,
    },
    /// The level loaded; `plaque`, the screen drawn, stays until the client is signed on.
    Held {
        plaque: Option<egui::TextureHandle>,
        since: f64,
    },
}

/// Where a host action came from: the level a drawn plaque waited for, or the game this
/// frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionFrom {
    Plaque,
    Host,
}

impl Loading {
    /// Whether the plaque is drawn and its level waits for the next frame, in which the old
    /// level runs no frame and no command (VIEW-7.7).
    const fn waits(&self) -> bool {
        matches!(self, Self::Drawn { .. })
    }

    /// The level the drawn plaque waits for, the plaque then held until signon; none when
    /// nothing waits (VIEW-7.7).
    fn take_action(&mut self) -> Option<HostAction> {
        match core::mem::replace(self, Self::Idle) {
            Self::Drawn {
                action,
                plaque,
                since,
            } => {
                *self = Self::Held { plaque, since };
                Some(*action)
            }
            held @ Self::Held { .. } => {
                *self = held;
                None
            }
            Self::Idle => None,
        }
    }

    /// An action that loaded nothing: the plaque comes down when it was the level the plaque
    /// was drawn for, and a held plaque stays up for any other action (VIEW-7.7).
    fn stayed(&mut self, from: ActionFrom) {
        match from {
            ActionFrom::Plaque => *self = Self::Idle,
            ActionFrom::Host => {}
        }
    }
}

impl eframe::App for Viewer {
    fn on_exit(&mut self) {
        self.write_configuration();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _window: &mut eframe::Frame) {
        self.frame(ui);
        if self.closed {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

/// The seconds `SCR_UpdateScreen` holds the loading plaque before "`load failed.`":
/// "`if (realtime - scr_disabled_time > 60)`" (VIEW-7.7).
const LOADING_TIMEOUT: f64 = 60.0;
/// The name egui knows the held plaque's texture by.
const PLAQUE_TEXTURE: &str = "loading plaque";

/// `rect`'s size in pixels, rounded, at least one.
fn pixel_size(ui: &egui::Ui, rect: egui::Rect) -> [u32; 2] {
    let pixels = ui.ctx().pixels_per_point();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a window's size in pixels, rounded, a few thousand at most"
    )]
    [rect.width(), rect.height()].map(|n| (n * pixels).round().max(1.0) as u32)
}

/// The console's text size for `look` (CON-5.6): QuakeSpasm's, whose console is as wide as the
/// window, in its look; id's 16384, uHexen2's too, "`#define CON_TEXTSIZE 16384`" (H2-28.4).
const fn text_size(look: qs_render::Look) -> usize {
    match look {
        qs_render::Look::QuakeSpasm => CON_TEXTSIZE_QUAKESPASM,
        qs_render::Look::GlQuake | qs_render::Look::Hexen2 => CON_TEXTSIZE,
    }
}

/// The 2D layer's size for a view in `rect`, in points (REND-13.7, H2-28.4).
fn layer_size(look: qs_render::Look, rect: egui::Rect) -> [i32; 2] {
    look.layer(
        [points(rect.width()), points(rect.height())],
        rect.width() / rect.height().max(1.0),
    )
}

/// The menu key an egui key is, if it is one the menu reads (MENU-1.2); printable keys come as
/// text instead.
const fn menu_key(key: egui::Key) -> Option<MenuKey> {
    Some(match key {
        egui::Key::ArrowUp => MenuKey::Up,
        egui::Key::ArrowDown => MenuKey::Down,
        egui::Key::ArrowLeft => MenuKey::Left,
        egui::Key::ArrowRight => MenuKey::Right,
        egui::Key::Enter => MenuKey::Enter,
        egui::Key::Backspace | egui::Key::Delete => MenuKey::Delete,
        _ => return None,
    })
}

/// What a key going down in intermission 12 runs (H2-27.6).
const MISSION_PACK_START: &[u8] = b"map keep1";

/// The console key an egui key is, if it is one the console reads (CON-4); printable keys
/// come as text instead.
const fn console_key(key: egui::Key) -> Option<ConsoleKey> {
    Some(match key {
        egui::Key::Enter => ConsoleKey::Enter,
        egui::Key::Tab => ConsoleKey::Tab,
        egui::Key::Backspace | egui::Key::ArrowLeft => ConsoleKey::Back,
        egui::Key::ArrowUp => ConsoleKey::Up,
        egui::Key::ArrowDown => ConsoleKey::Down,
        egui::Key::PageUp => ConsoleKey::PageUp,
        egui::Key::PageDown => ConsoleKey::PageDown,
        egui::Key::Home => ConsoleKey::Home,
        egui::Key::End => ConsoleKey::End,
        _ => return None,
    })
}

/// Moves and sizes the window to `placement`'s outer frame and sets whether it stays above
/// other windows (BRIDGE-4.10). egui sizes a window by its inside, so the frame's own size, what
/// the title bar and borders take, is taken off.
fn place(ctx: &egui::Context, placement: Placement) {
    let (outer, inner) = ctx.input(|input| {
        let viewport = input.viewport();
        (viewport.outer_rect, viewport.inner_rect)
    });
    let [frame_x, frame_y] = match (outer, inner) {
        (Some(outer), Some(inner)) => [
            (outer.width() - inner.width()).max(0.0),
            (outer.height() - inner.height()).max(0.0),
        ],
        _ => [0.0, 0.0],
    };
    let inside = egui::vec2(
        (placement.width - frame_x).max(1.0),
        (placement.height - frame_y).max(1.0),
    );
    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
        placement.x,
        placement.y,
    )));
    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(inside));
    let level = if placement.above {
        egui::WindowLevel::AlwaysOnTop
    } else {
        egui::WindowLevel::Normal
    };
    ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
}

/// A window length in points as the 2D layer's whole units, toward zero.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a window's size in points, far inside i32, toward zero as vid.width is an int"
)]
fn points(length: f32) -> i32 {
    length.max(0.0) as i32
}

/// The host's double `host_frametime` as the float the client and the console take, in
/// seconds.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec CLIENT-11.1: host_frametime is a double; a frame's seconds are exact enough in f32"
)]
pub(crate) fn frametime_f32(frametime: f64) -> f32 {
    frametime as f32
}

/// What `-bridge` names for a game whose bridge is two pipes inside one process.
const PIPES: &str = "pipes";

/// Whether a game goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Running {
    /// It runs.
    Yes,
    /// It quit, or the bridge's client stopped it or went away.
    Stopped,
}

/// The game drawn in a panel of another app's window, in that app's process (ADR-0028): the
/// IDE's embedded game view. The app draws it each frame with [`GameView::ui`], and lets it
/// answer its bridge between frames with [`GameView::serve`] while the app's own bridge client
/// waits for an answer, since both run on one thread.
pub struct GameView {
    viewer: Viewer,
}

impl GameView {
    /// Loads the map `args` names and readies its game to draw on `state`'s device, serving
    /// the bridge to a client connected over `read` and `write` when they are given.
    ///
    /// # Errors
    ///
    /// Why the map did not load.
    pub fn open(
        args: &Args,
        state: &egui_wgpu::RenderState,
        link: Option<(
            Box<dyn std::io::Read + Send>,
            Box<dyn std::io::Write + Send>,
        )>,
    ) -> Result<Self, Error> {
        let mut args = args.clone();
        if link.is_some() {
            // A bridge is attached, over pipes: the game reports its edicts' changes as one
            // started with `-bridge` does (BRIDGE-3.1), on this level and each later one.
            args.bridge = Some(std::path::PathBuf::from(PIPES));
        }
        let loaded = args.first_map(Startup::Script)?;
        let bridge = link.map(|(read, write)| Bridge::over(read, write));
        Ok(Self {
            viewer: Viewer::new(args, loaded, bridge, state, Shell::Panel),
        })
    }

    /// Runs one host frame and draws it over the whole of `ui`: the keys and mouse while the
    /// panel has them, the server, the client, the sound and the picture.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Running {
        self.viewer.frame(ui);
        self.running()
    }

    /// Answers the bridge's messages between two frames (BRIDGE-4.3), with what an answer
    /// waits on: a swapped map's mesh (BRIDGE-4.17) and a `screenshot`, drawn offscreen from
    /// the frame shown last (BRIDGE-4.9).
    pub fn serve(&mut self) -> Running {
        self.viewer.serve_between_frames();
        self.running()
    }

    /// Whether a request waits on a host frame for its answer (AGPLAY-1.5, AGPLAY-1.11): an
    /// `advance` running, or a `state`, a copy or a walk answered once the client has read a
    /// frame. An app whose thread waits for the answer runs them drawn nowhere, as it would not
    /// draw a frame until the answer comes.
    #[must_use]
    pub const fn answer_pending(&self) -> bool {
        self.viewer.game.answer_pending()
    }

    /// Shows the other local players' windows on a frame the app does not draw the game's
    /// panel (L-86): the game stands still, and their windows stay open with its last frame.
    pub fn show_players(&mut self, ctx: &egui::Context) {
        self.viewer.show_seats(ctx, 0.0);
    }

    /// Whether the game's panel has the keyboard, so the keys pressed are the game's and the
    /// app leaves its own shortcuts be.
    #[must_use]
    pub fn has_keyboard(&self, ctx: &egui::Context) -> bool {
        self.viewer
            .panel
            .is_some_and(|panel| ctx.memory(|memory| memory.has_focus(panel)))
    }

    /// Gives the mouse back to the system when the game holds it: the app calls it when the
    /// panel is not shown, since the window is the app's and its pointer must not stay hidden.
    pub fn release_pointer(&mut self, ctx: &egui::Context) {
        if self.viewer.pointer == Pointer::Captured {
            self.viewer.set_pointer(ctx, Pointer::Free);
        }
    }

    /// Ends the game as the host does when its window closes: the mouse given back, and the
    /// host's configuration written (INPUT-4.1).
    pub fn close(&mut self, ctx: &egui::Context) {
        self.release_pointer(ctx);
        self.viewer.write_configuration();
        // The level's buffers and textures on the app's device go with the game.
        drop(
            self.viewer
                .state
                .renderer
                .write()
                .callback_resources
                .remove::<GameRenderer>(),
        );
    }

    /// Why the game stopped as it started, once: a player's QuakeWorld client that could not
    /// load one of its server's models while the bridge's client waited for it (CLIENT-12.4).
    pub fn take_failure(&mut self) -> Option<Error> {
        self.viewer.failure.take()
    }

    fn running(&self) -> Running {
        if self.viewer.closed {
            Running::Stopped
        } else {
            Running::Yes
        }
    }
}

#[cfg(test)]
mod tests;
