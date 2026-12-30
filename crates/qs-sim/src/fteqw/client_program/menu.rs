// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_menu.c, MP_Init, MP_MouseMove, MP_JoystickAxis, MP_KeyEvent, MP_Shutdown, MP_TryRelease, MP_GameCommand_f, MP_ConsoleCommand, MP_GetServerCategory, MP_RendererRestarted, MP_Draw, MP_Toggle

//! The menu's own program, `menu.dat`, which draws the menus and has the keys while one is open
//! (CSM-30).

use qc_builtins::fte::ProgramKind;
use qc_builtins::fte::system::Host;
use qc_edict::EdictCapacity;
use qc_progs::Progs;
use qc_types::Slot;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{RunError, ServerState};
use qs_bsp::Bsp;

use super::events::{Going, Input};
use super::frame::Cover;
use super::hosted::{Hosted, HostedStart};
use super::side::{Access, Asked, Canvas, Cursor};
use super::{Beside, ClientDevices, Lent, ProgramError, StartError};
use crate::fteqw::keys::KeyNumber;
use crate::server::{ModelFiles, ServerCall};

/// How many entities a menu has room for.
const ENTITIES: usize = 8192;
/// The program's file.
const FILE: &str = "menu.dat";
/// The setting that turns menu programs off.
const DISABLED: &str = "forceqmenu";

/// What a menu's program is started with.
pub struct MenuStart {
    pub devices: ClientDevices,
    /// Reads the game's models and its other files.
    pub models: ModelFiles,
    pub system: Host,
}

/// What the screen shows when the menu is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drawn {
    /// The game, or nothing.
    Game,
    /// The picture of a level that loads.
    Loading,
    /// The same, while nothing else is drawn: `scr_disabled_for_loading`.
    LoadingAlone,
}

/// What a menu is asked to do, `mode` of `m_toggle`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    Close,
    Open,
}

/// Whether a menu that was told to close let go of the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Letting {
    Gone,
    /// It took them again, so the client ends it.
    Kept,
}

/// A menu's program at work.
///
/// When one of its functions fails, the client prints the error and ends the program.
pub struct MenuProgram {
    hosted: Hosted,
}

impl MenuProgram {
    /// `MP_Init`: starts `progs`, a program whose fields [`qc_edict::FittedProgram::for_menu`] has
    /// numbered.
    ///
    /// # Errors
    ///
    /// [`StartError`] when it is no program for a menu, the player wants none, or it fails.
    pub fn start(
        progs: &Progs<'_>,
        start: MenuStart,
        lent: &mut Lent<'_>,
    ) -> Result<Self, StartError> {
        let disabled = lent.settings.value(DISABLED);
        if disabled.is_some_and(|disabled| disabled != 0.0) {
            return Err(ProgramError::NoMenus.into());
        }
        let bsp = Bsp::empty(b"");
        let mut hosted = Hosted::new(
            progs,
            HostedStart {
                kind: ProgramKind::Menu,
                capacity: EdictCapacity::at_least_ids(ENTITIES),
                map: "",
                bsp: &bsp,
                devices: start.devices,
                models: start.models,
                system: start.system,
                access: Access::Game,
            },
            lent,
        )?;
        if let Some(side) = &mut hosted.server.fteqw.client {
            side.world.name = String::new();
            side.asked.cursor = Some(Cursor {
                picture: b"none".to_vec(),
                hotspot: [0.0; 2],
                scale: 1.0,
            });
        }
        FILE.clone_into(&mut hosted.server.builtins.engine_mut().fte.program);
        let crc = progs.header().crc;
        let started = hosted.lend(progs, lent, |call| call.start_menu(crc));
        match started {
            Ok(()) => {
                hosted.server.run_state = ServerState::Active;
                Ok(Self { hosted })
            }
            Err(error) => Err(StartError {
                error,
                printed: hosted.take_console(),
            }),
        }
    }

    /// `MP_Draw`: draws the menu, also when none is open.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails.
    pub fn draw(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
        shown: Drawn,
    ) -> Result<(), RunError> {
        self.hosted.lend(progs, lent, |call| call.draw_menu(shown))
    }

    /// Tells the program of what the player did: whether it has seen to it, so that the client
    /// need not.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails.
    pub fn tell(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
        input: Input,
    ) -> Result<bool, RunError> {
        self.hosted.lend(progs, lent, |call| call.tell_menu(input))
    }

    /// `MP_Toggle`: opens or closes the menu. Whether the program was asked to, which it is not
    /// when there is no menu to close.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails.
    pub fn toggle(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
        toggle: Toggle,
    ) -> Result<bool, RunError> {
        self.hosted
            .lend(progs, lent, |call| call.toggle_menu(toggle))
    }

    /// `MP_TryRelease`, by force: closes the menu, which must let go of the keys.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails.
    pub fn release(&mut self, progs: &Progs<'_>, lent: &mut Lent<'_>) -> Result<Letting, RunError> {
        self.hosted.lend(progs, lent, |call| {
            // Its menu is closed already when it is asked.
            call.side().has_menu = false;
            call.toggle_menu(Toggle::Close)?;
            let side = call.side();
            if !side.has_menu {
                side.frame.covers.remove(&Cover::Menu);
                return Ok(Letting::Gone);
            }
            call.con_printf(b"^&C0Menuqc retook key grabs when ordered to yield. Killing.\n")?;
            Ok(Letting::Kept)
        })
    }

    /// `MP_ConsoleCommand`: whether the program has run the console's line.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails.
    pub fn run_command(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
        line: &[u8],
    ) -> Result<bool, RunError> {
        self.hosted.lend(progs, lent, |call| {
            let line = call.temporary(line);
            call.ask_program("m_consolecommand", [line])
        })
    }

    /// `MP_GameCommand_f`: gives the words of the console command `menu_cmd` to the program.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails.
    pub fn game_command(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
        words: &[u8],
    ) -> Result<(), RunError> {
        self.hosted.lend(progs, lent, |call| {
            let words = call.temporary(words);
            call.tell_program("GameCommand", [words])
        })
    }

    /// `MP_GetServerCategory`: the part of the server list that server `index` of it belongs to, or
    /// for -1 the one that the client reads just now.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails.
    pub fn server_category(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
        place: i32,
    ) -> Result<i32, RunError> {
        self.hosted.lend(progs, lent, |call| {
            let parms = [Slot::from_f32(int_to_float(place))];
            let has = call.call_program("m_gethostcachecategory", parms)?;
            Ok(if has {
                float_to_int(call.returned().as_f32())
            } else {
                0
            })
        })
    }

    /// `MP_RendererRestarted`: what draws the game has begun again, and its textures are gone.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails.
    pub fn renderer_restarted(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
        renderer: &[u8],
    ) -> Result<(), RunError> {
        self.hosted.lend(progs, lent, |call| {
            let renderer = call.temporary(renderer);
            call.tell_program("Menu_RendererRestarted", [renderer])?;
            call.end_view();
            Ok(())
        })
    }

    /// `MP_Shutdown`: tells the program of its end, unless it has failed, and lets go of the keys.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails at the last.
    pub fn shut_down(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
        failed: Option<&RunError>,
    ) -> Result<(), RunError> {
        let done = match failed {
            Some(_) => Ok(()),
            None => self
                .hosted
                .lend(progs, lent, |call| call.tell_program("m_shutdown", [])),
        };
        lent.frame.covers.remove(&Cover::Menu);
        self.hosted.end();
        done
    }

    /// What the program asks of the client. The bytes and the texts are given once.
    pub fn take_asked(&mut self) -> Asked {
        self.hosted.take_asked()
    }

    /// What the program has printed since this was last asked.
    pub fn take_console(&mut self) -> Vec<u8> {
        self.hosted.take_console()
    }

    /// The commands that the program has given the console since this was last asked.
    pub fn take_commands(&mut self) -> Vec<u8> {
        self.hosted.take_commands()
    }

    /// The names of the console commands that the program has made.
    #[must_use]
    pub fn commands(&self) -> &[Vec<u8>] {
        self.hosted.commands()
    }
}

impl ServerCall<'_, '_, '_> {
    fn start_menu(&mut self, crc: i32) -> Result<(), ProgramError> {
        self.con_dprintf(b"Initializing menu.dat\n")?;
        if !self.accepts(ProgramKind::Menu, FILE, crc)? {
            return Err(ProgramError::NotMenu);
        }
        self.show_menu_time();
        self.load_client_programs(Beside::Nothing)?;
        self.check_wide_globals()?;
        self.tell_program("m_init", [])?;
        self.con_dprintf(b"Initialized menu.dat\n")?;
        Ok(())
    }

    /// `menutime`: the program's clock is that of the client.
    fn show_menu_time(&mut self) {
        let now = self.side().frame.now;
        self.server.builtins.engine_mut().clock = now;
        self.show_time("time", now);
    }

    fn draw_menu(&mut self, shown: Drawn) -> Result<(), RunError> {
        self.show_menu_time();
        let frame = &self.side().frame;
        let (screen, frame_time) = (frame.screen, frame.frame_time);
        self.show_time("frametime", frame_time);
        self.run_threads()?;
        let point = |[x, y]: [f32; 2]| [x, y, 0.0].map(Slot::from_f32);
        let alone = match shown {
            Drawn::Game => None,
            Drawn::Loading => Some(0.0),
            Drawn::LoadingAlone => Some(1.0),
        };
        let (name, parms) = match alone {
            Some(alone) => {
                let alone = [alone, 0.0, 0.0].map(Slot::from_f32);
                ("m_drawloading", [point(screen.size), alone])
            }
            None if self.draws_in_pixels() => {
                let [width, height] = screen.pixels;
                ("m_draw", [point([width, 0.0]), point([height, 0.0])])
            }
            None => ("m_draw", [point(screen.size), point(screen.pixels)]),
        };
        let function = self.function_named(name.as_bytes());
        if function != 0 {
            self.side().canvas = Canvas::Screen;
            self.set_parm_slots(&parms);
            self.run(function)?;
            self.side().canvas = Canvas::Missing;
        }
        self.end_view();
        Ok(())
    }

    /// `mpfuncs.fuckeddrawsizes`: whether `m_draw` takes the width and the height as two numbers,
    /// as DarkPlaces gives them.
    fn draws_in_pixels(&self) -> bool {
        let function = self.function_named(b"m_draw");
        let machine = self.vm.machine_view();
        let function = machine.function(self.vm.progs(), function);
        function.is_some_and(|function| {
            let [first, second, ..] = function.parm_size;
            function.numparms == 2 && (first, second) == (1, 1)
        })
    }

    fn toggle_menu(&mut self, toggle: Toggle) -> Result<bool, RunError> {
        let mode = match toggle {
            Toggle::Close if !self.side().frame.covers.contains(&Cover::Menu) => {
                return Ok(false);
            }
            Toggle::Close => 0.0,
            Toggle::Open => 1.0,
        };
        self.show_menu_time();
        self.tell_program("m_toggle", [Slot::from_f32(mode)])?;
        self.end_polygons();
        Ok(true)
    }

    fn tell_menu(&mut self, input: Input) -> Result<bool, RunError> {
        let done = match input {
            Input::Key {
                going,
                key,
                character,
                device,
            } => self.tell_menu_of_key(going, key, [int_to_float(character), as_float(device)]),
            Input::MouseMoved { by: at, device } | Input::MouseAt { place: at, device } => {
                let [across, down] = self.side().frame.screen.on_screen(at);
                self.ask_menu(input, [across, down, as_float(device)])
            }
            Input::Stick {
                axis,
                value,
                device,
            } => self.ask_menu(input, [int_to_float(axis), value, as_float(device)]),
            Input::Accelerated(_) | Input::Turned(_) => Ok(false),
        }?;
        self.end_polygons();
        Ok(done)
    }

    /// `Menu_InputEvent`: whether the program has such a function, and has seen to the event.
    fn ask_menu(&mut self, input: Input, about: [f32; 3]) -> Result<bool, RunError> {
        let [a, b, c] = about;
        let kind = int_to_float(input.kind());
        self.ask_program("Menu_InputEvent", [kind, a, b, c].map(Slot::from_f32))
    }

    /// `MP_KeyEvent` (CSM-30.5).
    fn tell_menu_of_key(
        &mut self,
        going: Going,
        key: KeyNumber,
        [character, device]: [f32; 2],
    ) -> Result<bool, RunError> {
        let held = &mut self.side().held;
        let was_down = match going {
            Going::Down => {
                held.insert((key, 0));
                true
            }
            Going::Up => held.remove(&(key, 0)) || key == KeyNumber::default(),
        };
        if !was_down {
            return Ok(false);
        }
        self.show_menu_time();
        let as_mouse = if key == KeyNumber::TOUCH {
            KeyNumber::MOUSE
        } else {
            key
        };
        let number = |key: KeyNumber| int_to_float(key.for_program());
        if self.function_named(b"Menu_InputEvent") != 0 {
            let input = |key| Input::Key {
                going,
                key,
                character: 0,
                device: 0,
            };
            match going {
                Going::Down => self.side().told_key = [number(key), character],
                Going::Up => {}
            }
            let mut done = self.ask_menu(input(key), [number(key), character, device]);
            // A touch that the program does not know is the mouse's.
            if as_mouse != key && matches!(done, Ok(false)) {
                done = self.ask_menu(input(as_mouse), [number(as_mouse), character, device]);
            }
            self.side().told_key = [0.0; 2];
            return done;
        }
        let parms = [number(as_mouse), character].map(Slot::from_f32);
        match going {
            // The function answers nothing, so every key is the menu's.
            Going::Down => self.call_program("m_keydown", parms),
            Going::Up => {
                self.tell_program("m_keyup", parms)?;
                Ok(false)
            }
        }
    }
}

fn as_float(number: u32) -> f32 {
    double_to_float(number.into())
}
