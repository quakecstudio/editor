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
use std::path::Path;

use qs_client::GameState;
use qs_client::{
    Client, Connection, Console, ConsoleHold, ConsoleSpeed, Event, Hud, KeyDest, Menu, MenuEvent,
    MenuFrame, MenuGame, MenuKey, MenuSettings, Random, ScreenSettings,
};
use qs_render::{Canvases, Look, MapRenderer, Offscreen};
use qs_sim::ClientCommand;
use qs_sim::input::Input;

use crate::Error;
use crate::args::Args;
use crate::bridge::Bridge;
use crate::contents::contents_at;
use crate::demos::Demos;
use crate::game::{AdvanceEnd, Eye, PlayerCopy, PlayerSide, Screen, Server};
use crate::keys::focus;
use crate::load::{Acted, ClientLink, Rand};
use crate::played_level::PlayedLevel;
use crate::screenshot::{Drawer, Frame};
use crate::seats::Seat;
use crate::settings::{DrawingSettings, HostSettings};
use crate::view_script::{Step, ViewScript};
use crate::window::{FRAME, frametime_f32};

/// The bytes of an RGBA pixel.
const RGBA_BYTES: usize = 4;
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
    pub(crate) fn run_headless(&self, level: PlayedLevel, mut bridge: Bridge) -> Result<(), Error> {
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
                Acted::Load(loaded) => {
                    let link = loaded.client_link;
                    let next = Headless::new(*loaded, offscreen.as_ref());
                    let old = core::mem::replace(world, next);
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
                Acted::Quit => return Pass::Quit,
                Acted::Stay => {}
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
    pub(crate) fn timerefresh(self, load: std::time::Duration, eye: Vec3) -> Result<String, Error> {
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

    /// `--view-script <script> <audio>` (P3-28): the loaded map played as `script` says, its
    /// shots written as binary PPMs and the sound mixed meanwhile written to `audio` as 16-bit
    /// little-endian stereo at 11025 Hz, as the view oracle writes them (VIEWDIFF-1, VIEWDIFF-2).
    /// A level the game or the menus start is loaded as `args` loads it in the window
    /// (VIEWDIFF-1.5).
    ///
    /// # Errors
    ///
    /// Why the GPU device, a frame, the player's place, a level or a file failed, that the map
    /// asked the host to quit, or that the script pressed a key outside the menus.
    pub(crate) fn view_script(
        self,
        args: &Args,
        script: &ViewScript,
        audio: &Path,
        size: [u32; 2],
    ) -> Result<(), Error> {
        let offscreen = Offscreen::new(DEPTH).map_err(|error| Error::Draw(error.to_string()))?;
        let mut drawer = Drawer::new(offscreen);
        let mut world = Headless::new(self, Some(&drawer));
        let mut sound = world.level.audio.take_captured();
        let [width, height] = size;
        let aspect = f32::from(u16::try_from(width).unwrap_or(1))
            / f32::from(u16::try_from(height).unwrap_or(1).max(1));
        // REND-13.7, H2-28.4: the look's 2D layer on the image.
        let screen = world.level.mesh.look.layer(
            [width, height].map(|n| i32::try_from(n).unwrap_or(0)),
            aspect,
        );
        let mut overlay = Overlay {
            menu: world.level.describer.menu(&world.level.client),
            ..Overlay::default()
        };
        let mut view = ScriptView::Alone;
        // The status bar the last frame drew, which a shot shows as the oracle's does.
        let mut last_hud = None;
        overlay.console.set_font(world.level.client.console_font());
        for text in core::mem::take(&mut world.level.printed) {
            overlay.console.print(&text, 0.0);
        }
        for step in &script.steps {
            match step {
                Step::Frames(count) => {
                    for _ in 0..*count {
                        // PHYS-11.9: the menu or the console up pauses the game.
                        world.level.game.world_mut().set_focus(focus(overlay.dest));
                        let ran = world.level.game.frame(FRAME);
                        if let Some(action) = world.level.game.host_action() {
                            if action.removes_console(args.definition) {
                                overlay.dest = KeyDest::Game;
                            }
                            let demos = (&mut world.level.demos, &mut world.level.client);
                            match args.act(&mut world.level.game, action, demos) {
                                Acted::Load(loaded) => {
                                    sound.extend(world.level.audio.take_captured());
                                    let next = Headless::new(*loaded, Some(&drawer));
                                    let old = core::mem::replace(&mut world, next);
                                    world.level.game.carry_from(old.level.game);
                                    world.set_script_view(view);
                                    continue;
                                }
                                Acted::Quit => {
                                    return Err(Error::Script("the map quit".to_owned()));
                                }
                                Acted::Stay => {}
                            }
                        }
                        // No demo is played here, so the clock a `timedemo` reads stands.
                        world.read_messages(if ran { FRAME } else { 0.0 }, 0.0, Some(&drawer));
                        let game = world.level.game.world();
                        let setting = |name: &str| game.setting(name).unwrap_or(0.0);
                        let settings = (
                            ScreenSettings::read(setting),
                            MenuSettings::read(&setting, &|name| {
                                game.setting_text(name).map(str::to_owned)
                            }),
                        );
                        overlay.frame(
                            screen,
                            (settings, world.level.game.server().connection()),
                            (world.level.mesh.look, &world.level.play.canvases),
                            &mut world.level.rand,
                        );
                        // VIEWDIFF-1.5: the status bar is drawn at each frame, as the window's
                        // is and the oracle's `Sbar_Draw`, below the screen at a view size of
                        // 130, so it and its chain have moved as they would at a shot.
                        last_hud = Some(world.level.client.hud(screen, overlay.dest));
                    }
                }
                Step::Place { origin, angles } => {
                    world
                        .level
                        .game
                        .place_player(*origin, [angles[0], angles[1], 0.0])?;
                    view = ScriptView::Alone;
                    world.set_script_view(view);
                }
                Step::Hud => {
                    view = ScriptView::Hud;
                    world.set_script_view(view);
                }
                Step::Key(key) => world.script_key(*key, &mut overlay, args)?,
                Step::ToggleConsole => {
                    overlay.dest = overlay
                        .console
                        .toggle(overlay.dest, world.level.game.server().connection());
                }
                Step::ToggleMenu => overlay.toggle_menu(world.level.game.server().connection()),
                Step::Fog(density) => {
                    let now = world.level.client.time();
                    // A density never prints the usage.
                    drop(world.level.play.fog.command(&[*density], now));
                }
                Step::Shot(path) => {
                    world.level.play.screen = screen;
                    let game = world.level.game.world();
                    let settings =
                        MenuSettings::read(&|name| game.setting(name).unwrap_or(0.0), &|name| {
                            game.setting_text(name).map(str::to_owned)
                        });
                    let overlaid = overlay.hud(
                        screen,
                        (world.level.mesh.look, &world.level.play.canvases),
                        settings,
                        world.level.client.download_progress(),
                        &mut world.level.rand,
                    );
                    // The view's rectangle is the view size's, as `SCR_CalcRefdef` makes it.
                    let drawn = last_hud
                        .take()
                        .unwrap_or_else(|| world.level.client.hud(screen, overlay.dest));
                    let hud = match view {
                        ScriptView::Alone => Hud {
                            view_size: drawn.view_size,
                            bar_layout: drawn.bar_layout,
                            ..overlaid
                        },
                        // VIEWDIFF-1.5: the status bar and the centre print, as the window's.
                        ScriptView::Hud => {
                            let mut hud = drawn;
                            hud.set_console(overlaid.console);
                            hud.menu = overlaid.menu;
                            hud
                        }
                    };
                    let callback = world.view_callback(aspect, &hud, view);
                    let frame = drawer.draw(callback, size)?;
                    std::fs::write(path, frame.ppm())
                        .map_err(|error| Error::Script(format!("{}: {error}", path.display())))?;
                }
            }
            sound.extend(world.level.audio.take_captured());
        }
        let bytes: Vec<u8> = sound.iter().flat_map(|s| s.to_le_bytes()).collect();
        std::fs::write(audio, bytes)
            .map_err(|error| Error::Script(format!("{}: {error}", audio.display())))
    }
}

/// The size the view oracle draws at: 320 by 240, square pixels at 4:3 (VIEWDIFF-2.1).
pub(crate) const VIEW_SIZE: [u32; 2] = [320, 240];

/// The console and the menu a view script opens over the view (CON, MENU), and the time and
/// height the console has slid to.
#[derive(Default)]
struct Overlay {
    console: Console,
    menu: Menu,
    dest: KeyDest,
    realtime: f64,
    lines: i32,
    /// The `screen.c` and `console.c` settings of the last frame (VIEW-7.1).
    settings: ScreenSettings,
    /// Whether the console is forced down, with no level running.
    hold: Hold,
}

/// [`ConsoleHold`] for an overlay, sliding until a frame says no level runs.
#[derive(Clone, Copy, Debug)]
struct Hold(ConsoleHold);

impl Default for Hold {
    fn default() -> Self {
        Self(ConsoleHold::Sliding)
    }
}

/// What a view script's shots draw over the 3D view (VIEWDIFF-2.2, VIEWDIFF-1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScriptView {
    /// The view alone, as the oracle draws it after a `place`: the largest view, no crosshair,
    /// no weapon, no notify lines.
    Alone,
    /// After `hud`: the view at `viewsize 100`, the status bar and the weapon drawn.
    Hud,
}

/// `viewsize` for the whole frame, no status bar (VIEWDIFF-2.2): id's 120.
const QUAKE_VIEWSIZE_ALONE: f32 = 120.0;
/// uHexen2's 130, its largest (VIEWDIFF-7.2).
const HEXEN2_VIEWSIZE_ALONE: f32 = 130.0;
/// `viewsize` for the whole status bar (VIEWDIFF-1.5).
const VIEWSIZE_HUD: f32 = 100.0;

impl ScriptView {
    /// The settings the oracle sets for it, in `game`.
    const fn settings(self, game: qc_progs::Game) -> [(&'static str, f32); 4] {
        let (viewsize, viewmodel) = match (self, game) {
            (Self::Alone, qc_progs::Game::Hexen2) => (HEXEN2_VIEWSIZE_ALONE, 0.0),
            (Self::Alone, qc_progs::Game::Quake | qc_progs::Game::QuakeWorld) => {
                (QUAKE_VIEWSIZE_ALONE, 0.0)
            }
            (Self::Hud, _) => (VIEWSIZE_HUD, 1.0),
        };
        [
            ("viewsize", viewsize),
            ("crosshair", 0.0),
            ("r_drawviewmodel", viewmodel),
            ("con_notifytime", 0.0),
        ]
    }
}

impl Overlay {
    /// One frame of 1/72 of a second: the console slides as `settings` say (CON-3.1, VIEW-7.1),
    /// and a menu open moves its titles a frame, as uHexen2's `M_Draw` does in each frame it
    /// draws (H2-27.2, VIEWDIFF-7.8).
    /// `togglemenu`, or Escape outside the menus, as `M_ToggleMenu_f` does: the console down
    /// goes up, anything else opens or closes the main menu (MENU-1.1, CON-4.8).
    fn toggle_menu(&mut self, connection: Connection) {
        self.dest = match self.dest {
            KeyDest::Console => self.console.toggle(self.dest, connection),
            dest => self.menu.toggle(dest),
        };
    }

    fn frame(
        &mut self,
        screen: [i32; 2],
        ((settings, menu_settings), connection): ((ScreenSettings, MenuSettings), Connection),
        (look, canvases): (Look, &Canvases),
        random: &mut dyn Random,
    ) {
        self.settings = settings;
        // CON-3.1, H2-27.15: `con_forcedup` while no level runs.
        self.hold = Hold(match connection {
            Connection::Connected => ConsoleHold::Sliding,
            Connection::Disconnected => ConsoleHold::Forced,
        });
        self.realtime += FRAME;
        let [con_width, _] = look.console_size(screen, canvases);
        let [_, height] = screen;
        self.console.resize(con_width);
        self.lines = self.console.slide(
            height,
            (self.hold.0, self.dest),
            frametime_f32(FRAME),
            // REND-13.13: the run's frame is the time passed, which `host_timescale` would
            // scale and the console divide back out.
            ConsoleSpeed {
                conspeed: self.settings.conspeed,
                timescale: 1.0,
            },
            look.layout(),
        );
        if self.dest == KeyDest::Menu {
            let _drawn = self.draw_menu(height, menu_settings, Some(FRAME), random);
        }
    }

    /// The menu drawn on a screen `height` high after `frametime`, Hexen II's fade's specks
    /// from `random` (MENU, H2-27).
    fn draw_menu(
        &mut self,
        height: i32,
        settings: MenuSettings,
        frametime: Option<f64>,
        random: &mut dyn Random,
    ) -> Vec<qs_client::Placed> {
        let down = self.lines > 0 && self.dest != KeyDest::Game;
        let (menu, _) = self.menu.draw(
            &MenuFrame {
                dest: self.dest,
                host_time: self.realtime,
                realtime: self.realtime,
                frametime,
                console_down: down,
                console_forced: self.hold.0,
                screen_height: height,
                settings,
                bound: Vec::new(),
            },
            random,
        );
        menu
    }

    /// The console and the menu as the window draws them on `screen`, in QuakeSpasm's layout
    /// on `look`'s 2D layer (CON-5, H2-28.4), the options showing `settings`.
    fn hud(
        &mut self,
        screen: [i32; 2],
        (look, canvases): (Look, &Canvases),
        settings: MenuSettings,
        download: Option<(&str, i32)>,
        random: &mut dyn Random,
    ) -> Hud {
        let native = look.layout() == qs_client::Layout::QuakeSpasm;
        let [_, height] = screen;
        let console = if self.lines > 0 && native {
            let version = format!("QuakeC Studio {}", env!("CARGO_PKG_VERSION"));
            let typing = self.dest.input_line();
            // REND-13.10: on `vid.conwidth` by `vid.conheight`, "`con_vislines = lines *
            // vid.conheight / glheight;`".
            let [_, con_height] = look.console_size(screen, canvases);
            self.console.draw_quakespasm(
                self.lines
                    .saturating_mul(con_height)
                    .checked_div(height)
                    .unwrap_or(self.lines),
                con_height,
                self.realtime,
                typing,
                version.as_bytes(),
            )
        } else if self.lines > 0 {
            let typing = self.dest.input_line();
            let mut drawn = self.console.draw(self.lines, height, self.realtime, typing);
            // H2-28.5: uHexen2's version on its background, this host's here.
            if look.watermarks_console() {
                let version = format!("QuakeC Studio {}", env!("CARGO_PKG_VERSION"));
                let [con_width, _] = look.console_size(screen, canvases);
                Console::watermark(&mut drawn, self.lines, con_width, version.as_bytes());
            }
            // QW-24.5: the download bar under the console's text.
            if let Some((name, percent)) = download {
                drawn.extend(self.console.download_bar(self.lines, name, percent));
            }
            drawn
        } else {
            self.console.notify(self.realtime, self.settings.notifytime)
        };
        // The frames before moved the menu; the shot draws it where it is.
        let menu = self.draw_menu(height, settings, None, random);
        Hud {
            console,
            menu,
            ..Hud::default()
        }
    }
}

impl Frame {
    /// The frame as a binary PPM, `P6`, its alpha dropped (VIEWDIFF-1.4).
    fn ppm(&self) -> Vec<u8> {
        let mut bytes = format!("P6\n{} {}\n255\n", self.width, self.height).into_bytes();
        for &[r, g, b, _] in self.rgba.as_chunks::<RGBA_BYTES>().0 {
            bytes.extend([r, g, b]);
        }
        bytes
    }
}

/// The run with no window: the level it plays and the other local players.
pub(crate) struct Headless {
    /// The level being played. With no window there is no key and no mouse, so `+forward`,
    /// `+attack` and `impulse` typed at the console, or sent over the bridge, are all that moves
    /// the player.
    pub(crate) level: PlayedLevel,
    /// The local players after the first (L-86), whose clients read their slots' messages
    /// each frame, with no window to draw them in.
    seats: Vec<Seat>,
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
    pub(crate) fn new(mut level: PlayedLevel, drawer: Option<&Drawer>) -> Self {
        level.game.set_screen(match drawer {
            Some(_) => Screen::Offscreen,
            None => Screen::Headless,
        });
        let headless = Self {
            level,
            seats: Vec::new(),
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
    fn client_commands(&mut self, args: &Args) {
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
        self.level.play.frame(
            &scene,
            &hud,
            self.level.bsp.bsp(),
            &mut self.level.mesh,
            ASPECT,
        )
    }

    /// The settings the view oracle sets for `view`, at a `place` or a `hud` (VIEWDIFF-2.2,
    /// VIEWDIFF-7.2, VIEWDIFF-1.5), set and read into the client's view as `SCR_CalcRefdef`
    /// reads them.
    fn set_script_view(&mut self, view: ScriptView) {
        for (name, value) in view.settings(self.level.game.world().game()) {
            self.level.game.set_setting(name, value);
        }
        let world = self.level.game.world();
        let read = HostSettings::read(|name| world.setting(name), self.level.mesh.look);
        for (name, value) in self.level.client.set_view_settings(read.view) {
            self.level.game.set_setting(name, value);
        }
    }

    /// A script's `key` (VIEWDIFF-1.5): into the menus, as the window's `menu_key`, what they
    /// ask done; Escape with them closed opens them, as `M_ToggleMenu_f`.
    ///
    /// # Errors
    ///
    /// Another key with the menus closed, which would reach the bindings.
    fn script_key(
        &mut self,
        key: MenuKey,
        overlay: &mut Overlay,
        args: &Args,
    ) -> Result<(), Error> {
        if overlay.dest != KeyDest::Menu {
            if key != MenuKey::Escape {
                return Err(Error::Script(format!("{key:?} pressed outside the menus")));
            }
            overlay.toggle_menu(self.level.game.server().connection());
            return Ok(());
        }
        let random = self.level.rand.rand();
        let world = self.level.game.world();
        let settings = MenuSettings::read(&|name| world.setting(name).unwrap_or(0.0), &|name| {
            world.setting_text(name).map(str::to_owned)
        });
        let slots = || args.saves();
        let game = MenuGame {
            random,
            server_active: self.level.game.server() == Server::Active,
            can_save: self.level.client.intermission() == 0,
            settings,
            saves: &slots,
            keys_bound: &|_| 0,
        };
        let (dest, events) = overlay.menu.key(key, &game);
        overlay.dest = dest;
        for event in events {
            match event {
                MenuEvent::Sound(name) => self.level.audio.local(name, &mut self.level.rand),
                MenuEvent::Set { name, value } => self.level.game.set_setting(name, value),
                MenuEvent::Run(line) => {
                    self.level.game.type_console(line.as_bytes());
                    self.client_commands(args);
                }
                // No bindings without a window.
                MenuEvent::Unbind(_) => {}
                // H2-27.3: `BGM_RestartMusic` by the music type the options left.
                MenuEvent::RestartMusic => {
                    self.level.audio.follow_settings(self.level.game.world());
                    let midi = match self.level.client.game_state() {
                        GameState::Hexen2(hexen2) => hexen2.midi_name().to_vec(),
                        GameState::Quake | GameState::QuakeWorld(_) => Vec::new(),
                    };
                    self.level
                        .audio
                        .restart_music(self.level.client.cdtrack(), &midi);
                }
                // H2-27.7: `Host_DeleteSave`, then `M_ScanSaves`.
                MenuEvent::DeleteSave(slot) => {
                    args.delete_hexen2_save(slot);
                    overlay.menu.scan(&game);
                }
                // H2-27.6: `CL_SetupIntermission (12)`.
                MenuEvent::MissionPackStart => {
                    if !self.level.client.start_menu_intermission() {
                        tracing::warn!("no intermission 12 for a client that is not Hexen II's");
                    }
                }
                MenuEvent::PlayCd { track } => self.level.audio.play_cd_once(track),
            }
        }
        Ok(())
    }

    /// The later engines' drawing settings alone (CON-7.6), for the view oracle's frames, whose
    /// view size and gamma are the script's.
    fn apply_drawing_settings(&mut self) {
        let world = self.level.game.world();
        DrawingSettings::read(|name| world.setting(name)).apply(&mut self.level.play);
    }

    /// The client's view on an image `aspect` wide per unit of height, under `hud`: with no
    /// weapon unless `view` draws it, as the view oracle draws it with `r_drawviewmodel 0`
    /// (P3-28, VIEWDIFF-1.5).
    fn view_callback(
        &mut self,
        aspect: f32,
        hud: &Hud,
        view: ScriptView,
    ) -> qs_render::MapCallback {
        let mut scene = self.level.client.scene();
        // H2-17.8: a drawn frame measures Hexen II's light at the view model.
        self.level
            .bsp
            .measure_light_level(&mut self.level.client, &scene);
        // VIEW-4.10: `R_SetupFrame` tints the view by the drawn map's leaf at this frame's eye.
        let contents = contents_at(self.level.bsp.bsp(), scene.view.origin);
        self.level.client.tint(&mut scene, contents);
        if view == ScriptView::Alone {
            scene.view.weapon.model = qs_client::ModelIndex::NONE;
        }
        self.apply_drawing_settings();
        self.level.play.frame(
            &scene,
            hud,
            self.level.bsp.bsp(),
            &mut self.level.mesh,
            aspect,
        )
    }

    /// The client's frame: it reads what the server wrote, and the eye `pick` looks from is
    /// the client's view.
    fn read_messages(&mut self, frametime: f64, realtime: f64, drawer: Option<&Drawer>) {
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
                (&mut self.level.describer, &mut self.level.rand),
            ) {
                tracing::warn!(%error, player = seat.player().number, "client");
            }
        }
        let view = self.level.client.scene().view;
        // `S_Update (r_origin, vpn, vright, vup)`, once a host frame.
        if self.level.audio.captures() {
            self.level
                .audio
                .update(self.level.bsp.bsp(), view.origin, view.angles, frametime);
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
