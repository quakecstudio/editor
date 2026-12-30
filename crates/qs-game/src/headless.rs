// SPDX-License-Identifier: GPL-3.0-or-later

//! `--headless` (P3-05): the game with no window and no sound, for scenario runs, CI and a
//! bridge client's tests (P3-06). Each frame is one of `Host_FilterTime`'s shortest, 1/72 of a
//! second, run when that much time has passed; the bridge is served between two server frames
//! (BRIDGE-4.3), the client reads the server's messages so `pick` looks from the player's eye,
//! and level changes load the next map as the window does. The server's and the client's
//! random sources start at the engine's fixed state (MOVE-6.1), so a run is the same each
//! time. With a GPU device, `screenshot` draws the client's view offscreen at the window's
//! first size; with none, the host does not offer it (BRIDGE-2.24).

use std::time::{Duration, Instant};

use eframe::egui_wgpu::wgpu;
use qs_units::Vec3;

use qs_client::{Client, Event, KeyDest};
use qs_render::{Look, MapRenderer, Offscreen};
use qs_sim::ClientCommand;
use qs_sim::input::Input;

use crate::Error;
use crate::args::Args;
use crate::bridge::Bridge;
use crate::client_program::ProgramDrawing;
use crate::contents::contents_at;
use crate::demos::Demos;
use crate::game::{AdvanceEnd, Eye, PlayerCopy, PlayerSide, Screen};
use crate::load::{ClientLink, Outcome};
use crate::played_level::{FrameEye, PlayedLevel};
use crate::rand::Rand;
use crate::screenshot::{Drawer, Frame};
use crate::seats::Seat;
use crate::window::{FRAME, frametime_f32};

/// A full turn, in degrees.
const FULL_TURN: f32 = 360.0;

/// The view's width per unit of height `pick` assumes: the window's first size, 1280 by 800.
const ASPECT: f32 = 1.6;
/// The size an offscreen frame is drawn at: the window's first size.
const SIZE: [u32; 2] = [1280, 800];
/// The depth buffer the map's renderer draws with, as the window's (`depth_buffer: 32`).
pub(crate) const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

impl Args {
    /// Runs the game of `loaded` until the bridge's client stops the host or goes away.
    pub(crate) fn run_headless(
        &self,
        level: Box<PlayedLevel>,
        mut bridge: Bridge,
    ) -> Result<(), Error> {
        let mut offscreen = match Offscreen::new(DEPTH) {
            Ok(offscreen) => Some(Drawer::new(offscreen)),
            Err(error) => {
                tracing::warn!(%error, "no screenshots");
                None
            }
        };
        let mut world = Headless::new(level, offscreen.as_ref());
        world.seat_players(Vec::new(), ClientLink::Connected);
        let frame = Duration::from_secs_f64(FRAME);
        let started = Instant::now();
        let mut next = started;
        loop {
            if !bridge.serve(&mut world.level.game, &world.level.client)? {
                return Ok(());
            }
            let realtime = started.elapsed().as_secs_f64();
            if self.host_frame(&mut world, &mut offscreen, realtime) == Pass::Quit {
                return Ok(());
            }
            next = next.checked_add(frame).unwrap_or(next);
            // AGPLAY-1.5: an advance runs its frames as fast as they run, on the stopped clock.
            if world.level.game.advancing() {
                next = Instant::now();
            } else if let Some(wait) = next.checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
        }
    }

    /// One host frame of `world` after the bridge was served, `realtime` seconds after the
    /// host started: the move, the server frame, a level the progs asked for and the client's
    /// read of what its server sent, then the screenshots asked for.
    pub(crate) fn host_frame(
        &self,
        world: &mut Headless,
        offscreen: &mut Option<Drawer>,
        realtime: f64,
    ) -> Pass {
        if let Some(swap) = world.level.game.take_swap()
            && world.level.swap_map(swap)
            && let Some(drawer) = offscreen.as_ref()
        {
            world.give_renderer(drawer);
        }
        // AGPLAY-1.2: the buttons the bridge's `input` held reach the move this frame makes, as
        // a key's `+` command does in the window.
        world.client_commands(self);
        // Paused, no time passes for the keys that turn the view; the move is still made, so an
        // impulse typed while paused is in the frame a step runs (PHYS-9.8).
        world.steer(if world.level.game.stands() {
            0.0
        } else {
            frametime_f32(FRAME)
        });
        // CLIENT-10.6: while a demo plays the server stands still; AGPLAY-1.5: the frame
        // counts toward an advance as the demo's.
        let ran = if world.level.demos.playing() {
            Demos::console_frame(&mut world.level.game, &mut world.level.client);
            world.level.game.advanced(AdvanceEnd::Done);
            true
        } else {
            world.level.game.frame(FRAME)
        };
        // The progs' `localcmd` and `stuffcmd` reach the client's commands too.
        world.client_commands(self);
        if let Some(action) = world.level.game.host_action() {
            let demos = (&mut world.level.demos, &mut world.level.client);
            match self.act(&mut world.level.game, action, demos) {
                Outcome::Load(loaded) => {
                    let link = loaded.client_link;
                    let next = Headless::new(loaded, offscreen.as_ref());
                    let mut old = core::mem::replace(world, next);
                    world.level.end_program_of(&mut old.level);
                    world.level.game.carry_from(old.level.game);
                    world.seat_players(old.seats, link);
                    // A button held stays held into the next level, as the window's, and so
                    // does a demo being recorded or played.
                    world.level.input = old.level.input;
                    world.level.demos = old.level.demos;
                    // AGPLAY-3.3: the frame that loaded a level is checked as it ends.
                    world.answer_play();
                    return Pass::Ran;
                }
                Outcome::Quit => return Pass::Quit,
                Outcome::Stay => {}
            }
        }
        // The client's clock stands while the server's does, as the window's.
        world.read_messages(if ran { FRAME } else { 0.0 }, realtime, offscreen.as_ref());
        // AGPLAY-2.1, AGPLAY-3.2: once the client has read the frame, the advance's conditions
        // are checked, the copies made and the digests answered.
        world.answer_play();
        // QW-18.4: a `snap` reads the frame drawn offscreen, as `screenshot` does.
        if world.level.remote_shot.is_asked() {
            world.remote_screenshot(offscreen.as_mut());
        }
        if world.level.game.wants_screenshot() {
            match offscreen.as_mut().map(|drawer| world.draw(drawer)) {
                Some(Ok(frame)) => world.level.game.screenshot_taken(&frame),
                Some(Err(why)) => world.level.game.screenshot_failed(&why.to_string()),
                None => world.level.game.screenshot_failed("no GPU device"),
            }
        }
        // A renderer replaced by a level change or a swap is freed even with no frame drawn.
        if let Some(drawer) = offscreen.as_ref()
            && let Err(error) = drawer.free_dropped()
        {
            tracing::warn!(%error, "freeing the GPU memory of what was dropped");
        }
        Pass::Ran
    }
}

/// Whether the host goes on after a host frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pass {
    /// It ran; the next frame comes.
    Ran,
    /// The game asked the host to quit.
    Quit,
}

/// The frames of id's `timerefresh` (`R_TimeRefresh_f`, WinQuake/r_misc.c at
/// id-Software/Quake@bf4ac424): "for (i=0 ; i<128 ; i++) { r_refdef.viewangles[1] =
/// i/128.0*360.0; ... R_RenderView (); ... }", timed together and printed as
/// "%f seconds (%f fps)\n".
const TIMEREFRESH_FRAMES: u16 = 128;
/// The server frames run before a `timerefresh`, so the client has the map's entities, and
/// timed for the server-frame and QuakeC benchmarks: one second.
const SETTLE_FRAMES: u16 = 72;
/// How many times the 128 frames of a `timerefresh` are drawn back to back.
const PASSES: u16 = 16;

impl PlayedLevel {
    /// `--timerefresh <x> <y> <z>` (P3-29, ENG-17): the loaded map, which took `load` to load,
    /// run for a second with each server frame and its QuakeC timed, then id's `timerefresh` from
    /// `eye`, the 128 frames drawn offscreen at the window's first size with no server frame
    /// between them and finished on the GPU, [`PASSES`] times; then id's line for the first pass
    /// and a JSON line of every measurement, in seconds, for `cargo xtask bench`, on stdout. A
    /// pass's frame time is its mean, as QuakeSpasm's `timerefresh` reports it: offscreen nothing
    /// holds the CPU back to the GPU, so a frame's own submit time leaves the GPU's work out.
    ///
    /// # Errors
    ///
    /// Why the GPU device or a frame failed, or that the map asked the host to change level, start
    /// a game or quit in its first second, which would leave the frames measured on a server the
    /// host would not have kept.
    pub(crate) fn timerefresh(
        self: Box<Self>,
        load: std::time::Duration,
        eye: Vec3,
    ) -> Result<String, Error> {
        let offscreen = Offscreen::new(DEPTH).map_err(|error| Error::Draw(error.to_string()))?;
        let mut drawer = Drawer::new(offscreen);
        let mut world = Headless::new(self, Some(&drawer));
        let mut server = Vec::with_capacity(usize::from(SETTLE_FRAMES));
        let mut quakec = Vec::with_capacity(usize::from(SETTLE_FRAMES));
        for _ in 0..SETTLE_FRAMES {
            let before = world.level.game.world().qc_time();
            let start = std::time::Instant::now();
            let ran = world.level.game.frame(FRAME);
            server.push(start.elapsed().as_secs_f64());
            quakec.push(
                world
                    .level
                    .game
                    .world()
                    .qc_time()
                    .saturating_sub(before)
                    .as_secs_f64(),
            );
            if world.level.game.host_action().is_some() {
                return Err(Error::Load(
                    "the map changed level, started a game or quit in its first second".to_owned(),
                ));
            }
            // No demo is played here, so the clock a `timedemo` reads stands.
            world.read_messages(if ran { FRAME } else { 0.0 }, 0.0, Some(&drawer));
        }
        let map = world.level.game.world().map().to_owned();
        let yaw = |i: u16| f32::from(i) / f32::from(TIMEREFRESH_FRAMES) * FULL_TURN;
        let count = f64::from(TIMEREFRESH_FRAMES);
        let mut passes = Vec::with_capacity(usize::from(PASSES));
        for _ in 0..PASSES {
            // As `R_TimeRefresh_f` runs in QuakeSpasm (Quake/gl_rmisc.c at
            // sezero/quakespasm@c9c8ee98): the frames drawn back to back, then `glFinish ();`
            // before the clock stops.
            let start = std::time::Instant::now();
            for i in 0..TIMEREFRESH_FRAMES {
                let callback = world.callback(Some((eye, yaw(i))));
                drawer.submit(callback, SIZE);
            }
            drawer.finish()?;
            passes.push(start.elapsed().as_secs_f64());
        }
        let first = passes.first().copied().unwrap_or_default();
        let frames: Vec<f64> = passes.iter().map(|pass| pass / count).collect();
        let json = serde_json::json!({
            "map": map,
            "load": load.as_secs_f64(),
            "server_frame": server,
            "quakec": quakec,
            "frame": frames,
        });
        let fps = count / first.max(f64::MIN_POSITIVE);
        Ok(format!("{first:.6} seconds ({fps:.6} fps)\n{json}"))
    }
}

/// The run with no window: the level it plays and the other local players.
pub(crate) struct Headless {
    /// The level being played. With no window there is no key and no mouse, so `+forward`,
    /// `+attack` and `impulse` typed at the console, or sent over the bridge, are all that moves
    /// the player.
    pub(crate) level: Box<PlayedLevel>,
    /// The local players after the first (L-86), whose clients read their slots' messages
    /// each frame, with no window to draw them in.
    seats: Vec<Seat>,
    /// What the client's program drew of the last frame.
    drawing: Option<ProgramDrawing>,
}

/// The headless host's half of the game an agent plays (AGPLAY-3.5): its player's client, the
/// keys the console holds, the client's random source and the other local players' seats.
struct Side<'a> {
    client: &'a mut Client,
    input: &'a mut Input,
    rand: &'a mut Rand,
    seats: &'a mut Vec<Seat>,
    demo: bool,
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
            seats: self
                .seats
                .iter()
                .map(|seat| (seat.clone(), Input::default()))
                .collect(),
        }
    }

    fn put_back(&mut self, copy: PlayerCopy) {
        *self.client = copy.client;
        *self.input = copy.input;
        *self.rand = copy.rand;
        *self.seats = copy.seats.into_iter().map(|(seat, _)| seat).collect();
    }
}

impl Headless {
    /// What an agent's play does once the player's client has read the frame (AGPLAY-2.1,
    /// AGPLAY-3.2, AGPLAY-3.7).
    fn answer_play(&mut self) {
        let mut side = Side {
            client: &mut self.level.client,
            input: &mut self.level.input,
            rand: &mut self.level.rand,
            seats: &mut self.seats,
            demo: self.level.demos.playing(),
        };
        self.level.game.answer_play(&mut side);
    }

    /// The game of `loaded`, its map's renderer given to `drawer`'s device when there is one.
    pub(crate) fn new(mut level: Box<PlayedLevel>, drawer: Option<&Drawer>) -> Self {
        level.game.set_screen(match drawer {
            Some(_) => Screen::Offscreen,
            None => Screen::Headless,
        });
        let headless = Self {
            level,
            seats: Vec::new(),
            drawing: None,
        };
        if let Some(drawer) = drawer {
            headless.give_renderer(drawer);
        }
        headless
    }

    /// A seat for each local player after the first the game has (NET-7.13), each a new client
    /// for the level's signon; or on a level that kept the clients, its seat of `last`, the
    /// last level's seats (QW-22.4).
    pub(crate) fn seat_players(&mut self, mut last: Vec<Seat>, link: ClientLink) {
        let mut seats = Vec::new();
        for &player in self.level.game.local_players() {
            let kept = match link {
                ClientLink::Connected => None,
                ClientLink::Kept => last
                    .iter()
                    .position(|seat| seat.player() == player)
                    .map(|at| last.swap_remove(at)),
            };
            seats.push(match kept {
                Some(mut seat) => {
                    seat.keep(&self.level.client);
                    seat
                }
                None => Seat::new(player, &self.level.client),
            });
        }
        self.seats = seats;
    }

    /// The player for a frame of `seconds` (INPUT-2), as the window steers it with no key
    /// down and the mouse still: the buttons the console holds turn the client's view and
    /// make the command for the next server frame.
    fn steer(&mut self, seconds: f32) {
        let [pitch, yaw, _] = self.level.client.viewangles();
        self.level.steer(seconds, [pitch, yaw], [0.0; 2]);
    }

    /// The client's commands the console met, run in order (CON-6.1): the buttons and the
    /// impulse. The console, the menus and the bindings are the window's: with no screen and
    /// no key there is nothing for them to change.
    pub(crate) fn client_commands(&mut self, args: &Args) {
        for command in self.level.game.world_mut().take_client_commands() {
            match command {
                ClientCommand::Record(_)
                | ClientCommand::ReRecord(_)
                | ClientCommand::StopDemo
                | ClientCommand::PlayDemo(_)
                | ClientCommand::TimeDemo(_)
                | ClientCommand::StartDemos(_)
                | ClientCommand::DemoLoop
                | ClientCommand::StopPlayback => {
                    let _started = self.level.demo_command(args, &command);
                }
                ClientCommand::Press(button, key) => {
                    // What `KeyDown` prints goes to the console on the screen, which is the
                    // window's.
                    let _printed = self.level.input.press(button, key);
                }
                command => {
                    let events = self.level.client_command(args, command, KeyDest::Game);
                    self.print_events(events);
                }
            }
        }
    }

    /// `svc_print`: the text among `events`, for the game's console.
    fn print_events(&mut self, events: Vec<Event>) {
        for event in events {
            if let Event::Print(text) = event {
                self.level
                    .game
                    .console_line(&String::from_utf8_lossy(&text));
            }
        }
    }

    /// The map's renderer, made from its mesh and the play's models, given to `drawer`'s device.
    fn give_renderer(&self, drawer: &Drawer) {
        let state = drawer.offscreen().state();
        let renderer = MapRenderer::new(
            &state.device,
            &state.queue,
            (state.target_format, DEPTH),
            &self.level.mesh,
            &self.level.play.assets(),
        );
        state.renderer.write().callback_resources.insert(renderer);
    }

    pub(crate) fn draw(&mut self, drawer: &mut Drawer) -> Result<Frame, Error> {
        let callback = self.callback(None);
        drawer.draw(callback, SIZE)
    }

    /// `SCR_RSShot_f` of the client's view drawn on `drawer`, as `screenshot` draws it (QW-18.4),
    /// what it prints given to the game's console.
    fn remote_screenshot(&mut self, drawer: Option<&mut Drawer>) {
        let name = self
            .level
            .game
            .world()
            .local_userinfo_value(qs_sim::ClientId::FIRST, b"name");
        let callback = self.callback(None);
        let events =
            self.level
                .remote_shot
                .take(&mut self.level.client, &self.level.play, &name, || {
                    drawer.and_then(|drawer| {
                        drawer
                            .draw(callback, SIZE)
                            .inspect_err(|error| tracing::warn!(%error, "remote screenshot"))
                            .ok()
                    })
                });
        self.print_events(events);
    }

    /// The paint callback of the client's view, from `eye` at its yaw when one is given, as
    /// `timerefresh` turns the view, else from the client's own eye.
    fn callback(&mut self, eye: Option<(Vec3, f32)>) -> qs_render::MapCallback {
        // The view size and gamma first: the scene places the weapon and blends by them.
        self.level.apply_settings();
        let mut scene = self.level.client.scene();
        // H2-17.8: a drawn frame measures Hexen II's light at the view model.
        self.level
            .bsp
            .measure_light_level(&mut self.level.client, &scene);
        if let Some((origin, yaw)) = eye {
            scene.view.origin = origin;
            scene.view.angles = [0.0, yaw, 0.0];
        }
        // VIEW-4.10: `R_SetupFrame` tints the view by the drawn map's leaf at this frame's eye.
        let contents = contents_at(self.level.bsp.bsp(), scene.view.origin);
        self.level.client.tint(&mut scene, contents);
        self.level.play.screen = Look::GlQuake.layer([0; 2], ASPECT);
        // No console or menu is open over a headless frame: the keys are the game's.
        let hud = self.level.client.hud(self.level.play.screen, KeyDest::Game);
        let eye = eye.map_or(FrameEye::Players, |_| FrameEye::Turned);
        self.level
            .frame(scene, hud, self.drawing.as_ref(), (ASPECT, eye))
    }

    /// The client's frame: it reads what the server wrote, and the eye `pick` looks from is
    /// the client's view.
    pub(crate) fn read_messages(&mut self, frametime: f64, realtime: f64, drawer: Option<&Drawer>) {
        if self.level.apply_surface_settings()
            && let Some(drawer) = drawer
        {
            self.give_renderer(drawer);
        }
        // The console on the screen is the window's; with none, what it would show goes.
        self.level.game.take_printed();
        let seconds = frametime_f32(frametime);
        if let Some(events) = self.level.read_server(frametime, frametime, realtime) {
            // QW-14.2: a QuakeWorld client's models arrive after its level loaded.
            if events
                .iter()
                .any(|event| matches!(event, Event::NewMap { .. }))
            {
                self.level.load_models();
                if let Some(drawer) = drawer {
                    self.give_renderer(drawer);
                }
            }
            // The sound is mixed only when it is kept, for `--view-script`.
            if self.level.audio.captures() {
                self.level.audio.handle(&events, &mut self.level.rand);
            }
        }
        for seat in &mut self.seats {
            if let Err(error) = seat.read(
                self.level.game.world_mut(),
                (seconds, frametime),
                (&mut self.level.files, &mut self.level.rand),
            ) {
                tracing::warn!(%error, player = seat.player().number, "client");
            }
        }
        let view = self.level.client.scene().view;
        if let (Some(last), Some(program)) = (&self.drawing, &self.level.files.program) {
            program.pass_over(last);
        }
        self.drawing = self.level.draw_program(SIZE, KeyDest::Game);
        // `S_Update (r_origin, vpn, vright, vup)`, once a host frame.
        if self.level.audio.captures() {
            self.level.mix(view.origin, view.angles, frametime);
        }
        self.level.game.set_eye(Eye {
            origin: view.origin,
            angles: view.angles,
            // The view's width as it is drawn, widened by the look (REND-13.6).
            fov_x: self.level.mesh.look.fov_x(
                view.fov_x,
                ASPECT,
                self.level.play.canvases.fov_adapt,
            ),
            aspect: ASPECT,
        });
    }
}

#[cfg(test)]
mod tests;
