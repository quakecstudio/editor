// SPDX-License-Identifier: GPL-3.0-or-later

//! The view script `--view-script` plays (P3-28): the map, then frames run, the player
//! placed and the view shot, as `oracles/engine/view_host.c` reads the same file for id's
//! engine, so the two frames and sounds can be compared (VIEWDIFF-1).

use std::path::{Path, PathBuf};

use qs_client::{
    Connection, Console, ConsoleHold, ConsoleSpeed, GameState, Hud, KeyDest, Menu, MenuEvent,
    MenuFrame, MenuGame, MenuKey, MenuSettings, Random, ScreenSettings,
};
use qs_render::{Canvases, Look, Offscreen};
use qs_sim::client_program::DrawnAs;
use qs_units::Vec3;

use crate::Error;
use crate::args::Args;
use crate::contents::contents_at;
use crate::game::Server;
use crate::headless::{DEPTH, Headless};
use crate::keys::focus;
use crate::load::Outcome;
use crate::played_level::{FrameEye, PlayedLevel};
use crate::screenshot::{Drawer, Frame};
use crate::settings::{DrawingSettings, HostSettings};
use crate::window::{FRAME, frametime_f32};

/// The bytes of an RGBA pixel.
const RGBA_BYTES: usize = 4;

/// One step of a view script after its map (VIEWDIFF-1.4).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Step {
    /// `frames <n>`: n frames of 1/72 of a second.
    Frames(u32),
    /// `place <x> <y> <z> <pitch> <yaw>`: the player moved there, looking that way, at rest.
    Place {
        /// Where.
        origin: Vec3,
        /// Pitch and yaw, in degrees.
        angles: [f32; 2],
    },
    /// `shot <file>`: the view written to the file as a binary PPM.
    Shot(PathBuf),
    /// `toggleconsole`: the console opened or closed (CON-4.8).
    ToggleConsole,
    /// `togglemenu`: the main menu opened or closed (MENU-1.1).
    ToggleMenu,
    /// `fog <density>`: QuakeSpasm's `fog` command with one argument (REND-10.6).
    Fog(f32),
    /// `key <name>`: a key pressed and let go in the menus (VIEWDIFF-1.5).
    Key(MenuKey),
    /// `hud`: the shots after it draw the status bar and the view model (VIEWDIFF-1.5).
    Hud,
}

/// The names `key` takes: `Key_StringToKeynum`'s, in any case (VIEWDIFF-1.5).
const KEY_NAMES: [(&str, MenuKey); 6] = [
    ("enter", MenuKey::Enter),
    ("escape", MenuKey::Escape),
    ("uparrow", MenuKey::Up),
    ("downarrow", MenuKey::Down),
    ("leftarrow", MenuKey::Left),
    ("rightarrow", MenuKey::Right),
];

/// A view script: its map and its steps (VIEWDIFF-1).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ViewScript {
    /// `map <name>`, the first line.
    pub(crate) map: String,
    /// The lines after it, in order.
    pub(crate) steps: Vec<Step>,
}

impl ViewScript {
    /// The script `text` says, its blank lines and `#` comments skipped (VIEWDIFF-1.1,
    /// VIEWDIFF-1.4).
    ///
    /// # Errors
    ///
    /// The line that is not one of VIEWDIFF-1.4's, or a first line that is not `map`.
    pub(crate) fn parse(text: &str) -> Result<Self, Error> {
        let mut lines = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'));
        let map = lines
            .next()
            .and_then(|line| line.strip_prefix("map "))
            .map(str::trim)
            .filter(|map| !map.is_empty() && !map.contains(char::is_whitespace))
            .ok_or("a view script starts with `map <name>`")
            .map_err(|reason| Error::Script(reason.to_owned()))?
            .to_owned();
        let mut steps = Vec::new();
        for line in lines {
            steps.push(
                step(line)
                    .ok_or_else(|| format!("not a view script line: {line}"))
                    .map_err(Error::Script)?,
            );
        }
        Ok(Self { map, steps })
    }
}

/// The step `line` is, if it is one.
fn step(line: &str) -> Option<Step> {
    match line {
        "toggleconsole" => return Some(Step::ToggleConsole),
        "togglemenu" => return Some(Step::ToggleMenu),
        "hud" => return Some(Step::Hud),
        _ => {}
    }
    let (word, rest) = line.split_once(' ')?;
    match word {
        "frames" => rest.trim().parse().ok().map(Step::Frames),
        "place" => {
            let numbers: Vec<f32> = rest
                .split_whitespace()
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()?;
            let [x, y, z, pitch, yaw] = <[f32; 5]>::try_from(numbers).ok()?;
            [x, y, z, pitch, yaw]
                .iter()
                .all(|n| n.is_finite())
                .then_some(Step::Place {
                    origin: Vec3::new(x, y, z),
                    angles: [pitch, yaw],
                })
        }
        "fog" => rest
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|density| density.is_finite())
            .map(Step::Fog),
        "shot" => {
            let file = rest.trim();
            (!file.is_empty()).then(|| Step::Shot(PathBuf::from(file)))
        }
        "key" => {
            let name = rest.trim();
            let named = KEY_NAMES
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|&(_, key)| key);
            // A single letter or digit is its own key, lower case as `Key_Event` reads it.
            named
                .or_else(|| match name.as_bytes() {
                    &[c] if c.is_ascii_alphanumeric() => {
                        Some(MenuKey::Char(c.to_ascii_lowercase()))
                    }
                    _ => None,
                })
                .map(Step::Key)
        }
        _ => None,
    }
}

impl PlayedLevel {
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
        self: Box<Self>,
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
            menu: world.level.files.menu(&world.level.client),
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
                                Outcome::Load(loaded) => {
                                    sound.extend(world.level.audio.take_captured());
                                    let next = Headless::new(loaded, Some(&drawer));
                                    let mut old = core::mem::replace(&mut world, next);
                                    world.level.end_program_of(&mut old.level);
                                    world.level.game.carry_from(old.level.game);
                                    world.set_script_view(view);
                                    continue;
                                }
                                Outcome::Quit => {
                                    return Err(Error::Script("the map quit".to_owned()));
                                }
                                Outcome::Stay => {}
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
                    let callback = world.view_callback((size, aspect), hud, (view, overlay.dest));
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
    /// `togglemenu`, or Escape outside the menus, as `M_ToggleMenu_f` does: the console down
    /// goes up, anything else opens or closes the main menu (MENU-1.1, CON-4.8).
    fn toggle_menu(&mut self, connection: Connection) {
        self.dest = match self.dest {
            KeyDest::Console => self.console.toggle(self.dest, connection),
            dest => self.menu.toggle(dest),
        };
    }

    /// One frame of 1/72 of a second: the console slides as `settings` say (CON-3.1, VIEW-7.1),
    /// and a menu open moves its titles a frame, as uHexen2's `M_Draw` does in each frame it
    /// draws (H2-27.2, VIEWDIFF-7.8).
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

impl Headless {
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

    /// The client's view on an image of `size`, `aspect` wide per unit of height, under `hud`
    /// and what the client's program draws while the keys go to `dest`: with no
    /// weapon unless `view` draws it, as the view oracle draws it with `r_drawviewmodel 0`
    /// (P3-28, VIEWDIFF-1.5).
    fn view_callback(
        &mut self,
        (size, aspect): ([u32; 2], f32),
        hud: Hud,
        (view, dest): (ScriptView, KeyDest),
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
            scene
                .drawn
                .retain(|drawn| !drawn.drawn_as.has(DrawnAs::WEAPON));
        }
        self.apply_drawing_settings();
        let drawing = match view {
            ScriptView::Alone => None,
            ScriptView::Hud => self.level.draw_program(size, dest),
        };
        self.level
            .frame(scene, hud, drawing.as_ref(), (aspect, FrameEye::Players))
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

#[cfg(test)]
mod tests;
