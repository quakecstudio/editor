// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, CSQC_Init, CSQC_CheckHeaderCrc, CSQC_FindGlobals, CSQC_RendererRestarted, CSQC_WorldLoaded, CSQC_Shutdown, CSQC_DrawView, CSQC_DrawHud, CSQC_DrawScores
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/common.c, version_number

//! A client's own program, `csprogs.dat`, which draws the view and the status bar (CSM-6).
//!
//! It runs as FTEQW runs it: in a world of its own, which has the server's map and none of the
//! server's entities but those that the server sends.

mod answers;
mod computer;
mod console_links;
mod console_view;
mod consoles;
mod devices;
mod dynamic_lights;
mod effects;
mod entities;
mod events;
mod frame;
mod incoming;
mod input;
mod lights;
mod locations;
mod matrix;
mod models;
mod moves;
mod moving;
mod pictures;
mod players;
mod polygons;
mod properties;
mod scene;
mod sent;
mod server_list;
mod side;
mod skins;
mod sounds;
mod text;
mod videos;
mod view;

#[cfg(test)]
mod tests;

use core::fmt;

use qc_builtins::EngineState;
use qc_builtins::engine_state::{Cvars, EngineProfile, EngineStrings, Precache};
use qc_builtins::fte::ProgramKind;
use qc_builtins::fte::extensions::Logic;
use qc_builtins::fte::system::Host;
use qc_builtins::info::InfoTable;
use qc_edict::{EdictCapacity, EdictNumber};
use qc_progs::{OpcodeSet, Progs};
use qc_types::Slot;
use qc_vm::convert::{double_to_float, float_to_int, int_to_float};
use qc_vm::{Machine, MachineError, RunError, ServerState};
use qs_bsp::Bsp;
use qs_units::Vec3;

pub use devices::{
    ClientDevices, Completion, Completions, Controller, Devices, EffectText, GameDir, GameDirPlace,
};
pub use dynamic_lights::DynamicLight;
pub use effects::{
    Beam, BeamKind, Burst, Cube, Effect, Fall, Flash, ModelEffect, ModelTrail, PlainParticles,
    Scatter, Spread, Trail, Weather, WeatherKind,
};
pub use events::{Event, Going, Input, Length, Packet, ServerSound, Turn};
pub use frame::{
    ClientFrame, ClothesColor, Connection, Cover, DEVICES, Device, Footing, Heard, Hosting,
    MAX_SEATS, MAX_STATS, Mouse, Move, MoveRules, Pace, Part, Pause, Playback, Player, Screen,
    Seat, SentMoves, SentShape, SentSolid, Stats, UserInfo,
};
pub use lights::LightStyle;
pub use pictures::{Image, ImageFormat};
pub use polygons::{Mixing, PolygonStyle, Polygons, Shape, Sides, Vertex};
pub use scene::{
    Decal, Drawing, DrawnAs, DrawnEntity, EnginesOwn, Lighting, Scene, ScenePart, Shader,
    StaticEntity, TextureFilter, TextureSize, TextureUse,
};
pub use sent::{ClothesUse, FrameChange, SentEntity, SentPlayer, Shifted, SolidSize};
pub use side::{Access, Asked, Clipboard, ControllerEffect, Cursor, MouseUse, Scores};
pub(super) use side::{ClientSide, Flavour};
pub use skins::{SkinFile, SkinLayer, SkinPart};
pub use sounds::{ClientSound, Listener, QueuedAudio, Reverb};
pub use text::{Font, PlacedGlyph, Text};
pub use videos::{Video, VideoState};
pub use view::{Fov, Lens, Rect, RoomPlace, SkyRoom, TextureSlot, View, Visibility};

pub use super::programs::Beside;
use super::programs::ENGINE_VERSION;
pub use super::skeletons::Shown;

use crate::clients::Clients;
use crate::messages::{ProgsCrc, ServerMessages};
use crate::reading::Reader;
use crate::rerelease::BuiltinTable;
use crate::server::{ModelFiles, Server, ServerCall};

use super::spawning::SOLID_BSP;
use scene::DrawnLast;
use side::Canvas;

/// `CSQC_API_VERSION`.
const API_VERSION: f32 = 1.0;
/// `FULLENGINENAME`.
const ENGINE_NAME: &[u8] = b"FTE QW";
/// `version_number`: version 1.7.
/// `pr_csqc_maxedicts`: how many entities the program has room for, when no setting says.
const ENTITIES: usize = 65536;
/// `physicstime` before the first frame.
const STARTS_AT: f64 = 0.1;
/// `mintic` and `maxtic`: the shortest and the longest frame of the program's own physics.
const SHORTEST_TIC: f64 = 0.01;
const LONGEST_TIC: f64 = 0.1;
/// `ticlimit`, less the one that gives up: the most such frames before one is drawn.
const TICS: usize = 9;
/// The most that `frametime` says of one drawn frame.
const LONGEST_FRAME: f64 = 0.1;

/// The entry points of a program that only draws a status bar.
const HUD_ENTRY_POINTS: [&str; 2] = ["CSQC_DrawHud", "CSQC_DrawScores"];

/// Why a client's program does not start, or cannot go on.
#[derive(Debug)]
pub enum ProgramError {
    /// The program has no room for the engine's fields.
    Machine(MachineError),
    /// A program that is not a client's draws no status bar.
    NoHud,
    /// The program itself failed.
    Run(Box<RunError>),
    /// The server sends an event, which starts with this byte, and the program reads none.
    NoEvents(i32),
    /// The server sends entities, and the program reads none.
    NoEntities,
    /// The server says that the world goes.
    RemovesWorld,
}

impl fmt::Display for ProgramError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Machine(error) => error.fmt(f),
            Self::NoHud => {
                f.write_str("progs.dat is not suitable for SimpleCSQC - no CSQC_DrawHud")
            }
            Self::Run(error) => error.fmt(f),
            Self::NoEvents(first) => write!(
                f,
                "Loaded CSQC module is unable to parse events (lead byte {first})."
            ),
            Self::NoEntities => f.write_str("CSQC has no CSQC_Ent_Update function"),
            Self::RemovesWorld => f.write_str("CSQC cannot remove world!"),
        }
    }
}

impl core::error::Error for ProgramError {}

impl From<MachineError> for ProgramError {
    fn from(error: MachineError) -> Self {
        Self::Machine(error)
    }
}

impl From<RunError> for ProgramError {
    fn from(error: RunError) -> Self {
        Self::Run(Box::new(error))
    }
}

/// What a client's program is started with.
pub struct ClientStart<'s, 'b> {
    /// The map, such as `e1m1`, and what the level is called.
    pub map: &'s str,
    pub level_name: &'s [u8],
    pub bsp: &'s Bsp<'b>,
    /// The server's lists of its models and sounds, which start with an empty name.
    pub model_names: &'s [String],
    pub sound_names: &'s [String],
    /// The same of its particle effects.
    pub effect_names: &'s [String],
    pub devices: ClientDevices,
    /// Reads the game's models and its other files.
    pub models: ModelFiles,
    pub system: Host,
    pub access: Access,
    pub beside: Beside,
    /// `rf->description`: what draws the game.
    pub renderer: &'s [u8],
}

/// What the client lends its program for as long as a call takes.
pub struct Lent<'s> {
    pub frame: &'s mut ClientFrame,
    /// The console's settings, which the server and the program share.
    pub settings: &'s mut Cvars,
}

/// A client's own program at work.
pub struct ClientProgram {
    machine: Machine,
    server: Server,
}

impl ClientProgram {
    /// `CSQC_Init` and `CSQC_WorldLoaded`: starts `progs`, a program whose fields
    /// [`qc_edict::FittedProgram`] has numbered.
    ///
    /// # Errors
    ///
    /// [`ProgramError`] when it is no program for a client, or it fails.
    pub fn start(
        progs: &Progs<'_>,
        start: ClientStart<'_, '_>,
        lent: &mut Lent<'_>,
    ) -> Result<Self, ProgramError> {
        let has = |name: &str| progs.find_function_index(name.as_bytes()).is_some();
        match start.access {
            Access::HudOnly if !HUD_ENTRY_POINTS.into_iter().any(has) => {
                return Err(ProgramError::NoHud);
            }
            Access::HudOnly | Access::Game => {}
        }
        let setting = lent.settings.value("pr_csqc_maxedicts");
        let room = setting
            .and_then(|room| usize::try_from(float_to_int(room)).ok())
            .filter(|room| *room > 0);
        let capacity = EdictCapacity::at_least_ids(room.unwrap_or(ENTITIES));
        let mut machine = Machine::for_client_program(progs, capacity)?;
        let game = machine.edicts().layout().game();
        let flavour = Flavour::of(progs.header().crc);

        let submodels = start.bsp.models.len().saturating_sub(1);
        let mut engine = EngineState::new(start.map, submodels, 0);
        engine.strings = EngineStrings::for_opcodes(OpcodeSet::Fteqw);
        engine.clock = 0.0;
        engine.server_active = false;
        engine.profile = EngineProfile::Fteqw;
        core::mem::swap(&mut engine.cvars, lent.settings);
        engine.start_fteqw(ProgramKind::Client, game, Logic::Original);
        core::mem::swap(&mut engine.cvars, lent.settings);
        engine.fte.host = start.system;
        engine.fte.entity_clock = Some(lent.frame.now);
        machine.name_builtins(progs, |name| {
            u32::try_from(engine.fte.numbers.map_named(name)?).ok()
        });
        let crc = ProgsCrc {
            header: progs.header().crc,
            file: 0,
        };
        let messages = ServerMessages::new(start.bsp, crc, game);
        let mut server = Server::new(
            engine,
            start.map,
            start.bsp,
            start.models,
            BuiltinTable::default(),
            Clients::none(),
            messages,
        );
        server.fteqw.client = Some(Box::new(ClientSide::new(
            start.access,
            flavour,
            lent.frame.now,
        )));
        if let Some(side) = &mut server.fteqw.client {
            let host = &server.builtins.engine().fte.host;
            side.palette = host.system().read(b"gfx/palette.lmp").unwrap_or_default();
            side.map_text = start.bsp.entities().to_vec();
            side.devices = start.devices;
            side.world.name = format!("maps/{}.bsp", start.map);
        }
        for (kind, names) in [
            (Precache::Model, start.model_names),
            (Precache::Sound, start.sound_names),
        ] {
            for (number, name) in names.iter().enumerate() {
                server.learn(kind, number, name, game);
            }
        }
        for (number, name) in start.effect_names.iter().enumerate() {
            server.learn_effect(number, name.as_bytes());
        }
        // The program may change the world until the map is there.
        server.run_state = ServerState::Loading;
        let mut program = Self { machine, server };
        program.lend(progs, lent, |call| {
            call.start_program(start.map, start.level_name, start.renderer, start.beside)?;
            call.load_world(start.map)
        })?;
        Ok(program)
    }

    /// Runs `body` with what the client lends.
    fn lend<T, E>(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
        body: impl FnOnce(&mut ServerCall<'_, '_, '_>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.swap(lent);
        let fte = &mut self.server.builtins.engine_mut().fte;
        fte.entity_clock = Some(lent.frame.now);
        let mut call = ServerCall::in_frame(&mut self.machine, progs, &mut self.server);
        let fte = &mut call.server.builtins.engine_mut().fte;
        fte.entity_clock = call.server.fteqw.client.as_ref().map(|side| side.frame.now);
        let done = body(&mut call);
        self.server.print_ftes();
        self.swap(lent);
        done
    }

    fn swap(&mut self, lent: &mut Lent<'_>) {
        core::mem::swap(&mut self.server.builtins.engine_mut().cvars, lent.settings);
        if let Some(side) = &mut self.server.fteqw.client {
            core::mem::swap(&mut side.frame, lent.frame);
        }
    }

    /// `CSQC_DrawView`: whether the program draws the whole view, which it then has.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails.
    pub fn draw_view(&mut self, progs: &Progs<'_>, lent: &mut Lent<'_>) -> Result<bool, RunError> {
        self.lend(progs, lent, |call| call.draw_view())
    }

    /// `CSQC_DrawHud`, or `CSQC_DrawScores` for `scores`: whether the program has such a function.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails.
    pub fn draw_hud(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
        (function, scores): (HudFunction, Scores),
    ) -> Result<bool, RunError> {
        self.lend(progs, lent, |call| call.draw_hud(function, scores))
    }

    /// `CSQC_Shutdown`: the client leaves the game.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails.
    pub fn shut_down(&mut self, progs: &Progs<'_>, lent: &mut Lent<'_>) -> Result<(), RunError> {
        let done = self.lend(progs, lent, |call| {
            let done = call.tell_program("CSQC_Shutdown", []);
            call.count_deprecated();
            done
        });
        self.server.end_fteqw(&self.machine);
        done
    }

    /// The server gives its model or sound of number `number` a name.
    pub fn learn(&mut self, kind: Precache, number: usize, name: &str) {
        let game = self.machine.edicts().layout().game();
        self.server.learn(kind, number, name, game);
    }

    /// The server gives its particle effect of number `number` a name.
    pub fn learn_effect(&mut self, number: usize, name: &[u8]) {
        self.server.learn_effect(number, name);
    }

    /// The server changes a light style. What is given back is the style as it now is, `None` when
    /// there is no style of the number.
    pub fn set_light_style(&mut self, style: LightStyle) -> Option<LightStyle> {
        self.server.fteqw.client.as_mut()?.set_style(style)
    }

    /// Has the program see to the server's entities that it listens for, and gives those that it draws
    /// itself. A program that draws the whole view does so by `addentities`, so this is for one that
    /// leaves the view to the client.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails.
    pub fn follow_entities(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
    ) -> Result<Vec<EdictNumber>, RunError> {
        self.lend(progs, lent, |call| call.follow_entities())
    }

    /// Tells the program of `event`: whether it has seen to it, so that the client need not.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails.
    pub fn tell(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
        event: Event<'_>,
    ) -> Result<bool, RunError> {
        self.lend(progs, lent, |call| call.tell_of(event))
    }

    /// Has the program read its part of the server's message, from where `reader` is; whether it
    /// did. `reader` then goes on after that part.
    ///
    /// # Errors
    ///
    /// [`ProgramError`] when the program fails, or cannot read what the server sends.
    pub fn read(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
        reader: &mut Reader<'_>,
        packet: Packet,
    ) -> Result<bool, ProgramError> {
        self.lend(progs, lent, |call| call.read_packet(reader, packet))
    }

    /// `CSQC_Input_Frame`: what player `seat` asks for once the program has seen `asked`.
    ///
    /// # Errors
    ///
    /// [`RunError`] when the program fails.
    pub fn change_move(
        &mut self,
        progs: &Progs<'_>,
        lent: &mut Lent<'_>,
        (seat, asked): (usize, Move),
    ) -> Result<Move, RunError> {
        self.lend(progs, lent, |call| call.change_move(seat, asked))
    }

    /// What the program asks of the client. The bytes and the texts are given once.
    pub fn take_asked(&mut self) -> Asked {
        let Some(side) = &mut self.server.fteqw.client else {
            return Asked::default();
        };
        let kept = Asked {
            pause: side.asked.pause,
            sensitivity: side.asked.sensitivity,
            mouse: side.asked.mouse,
            cursor: side.asked.cursor.clone(),
            caption: side.asked.caption.clone(),
            ..Asked::default()
        };
        core::mem::replace(&mut side.asked, kept)
    }

    /// What the program has printed since this was last asked.
    pub fn take_console(&mut self) -> Vec<u8> {
        core::mem::take(&mut self.server.console_out)
    }

    /// The commands that the program has given the console since this was last asked.
    pub fn take_commands(&mut self) -> Vec<u8> {
        let buffer = &mut self.server.builtins.engine_mut().command_buffer;
        core::mem::take(buffer)
    }
}

/// Which function draws over the view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudFunction {
    /// `CSQC_DrawHud`: the status bar.
    Bar,
    /// `CSQC_DrawScores`: the scoreboard.
    Scores,
}

impl HudFunction {
    const fn name(self) -> &'static str {
        match self {
            Self::Bar => "CSQC_DrawHud",
            Self::Scores => "CSQC_DrawScores",
        }
    }
}

impl ServerCall<'_, '_, '_> {
    /// The rest of `CSQC_Init`, once the program is loaded.
    fn start_program(
        &mut self,
        map: &str,
        level_name: &[u8],
        renderer: &[u8],
        beside: Beside,
    ) -> Result<(), RunError> {
        self.load_client_programs(beside)?;
        self.check_wide_globals()?;
        self.find_globals();
        self.init_client_programs()?;

        let named = self.new_text(level_name);
        self.set_extra_slots(0, "message", [named]);
        let side = self.side();
        let deathmatch = side.frame.deathmatch;
        let places = side.frame.players.len();
        let of_server = self.info_text(InfoTable::Server, b"map");
        let map = if of_server.is_empty() {
            self.new_text(format!("maps/{map}.bsp").as_bytes())
        } else {
            self.new_text(&of_server)
        };
        self.set_named_global("mapname", [map]);
        self.set_named_global("deathmatch", [Slot::from_f32(int_to_float(deathmatch))]);
        let coop = if deathmatch == 0 && places > 1 {
            1.0
        } else {
            0.0
        };
        self.set_named_global("coop", [Slot::from_f32(coop)]);
        self.call_init()?;
        self.server.builtins.engine_mut().clock = STARTS_AT;
        let renderer = self.temporary(renderer);
        self.tell_program("CSQC_RendererRestarted", [renderer])?;
        self.end_view();
        Ok(())
    }

    /// `CSQC_Init (float apilevel, string enginename, float engineversion)`.
    fn call_init(&mut self) -> Result<(), RunError> {
        let name = self.temporary(ENGINE_NAME);
        self.tell_program(
            "CSQC_Init",
            [
                Slot::from_f32(API_VERSION),
                name,
                Slot::from_f32(ENGINE_VERSION),
            ],
        )
    }

    /// What `CSQC_FindGlobals` sets, once it knows where the program has each global.
    fn find_globals(&mut self) {
        let side = self.side();
        let frame = &side.frame;
        let time = frame.server_time;
        let since = frame.now - side.map_started_at;
        let players = frame.players.len();
        self.show_time("time", time);
        self.show_time("cltime", since);
        self.choose_seat(Some(0));
        self.show_number("maxclients", i32::try_from(players).unwrap_or(i32::MAX));
    }

    /// `CSQC_WorldLoaded`.
    fn load_world(&mut self, map: &str) -> Result<(), RunError> {
        self.load_locations(map);
        self.set_float(0, "solid", SOLID_BSP);
        let model = self.new_text(format!("maps/{map}.bsp").as_bytes());
        self.set_extra_slots(0, "model", [model]);
        self.set_float(0, "modelindex", 1.0);
        let world = self.server.collision.model(1.0);
        if let Some(bounds) = world.map(|model| model.bounds) {
            self.set_vector(0, "mins", bounds.mins());
            self.set_vector(0, "maxs", bounds.maxs());
            self.set_vector(0, "size", bounds.size());
        }
        match self.side().flavour {
            Flavour::Fte => {}
            // DarkPlaces starts its program when the map is there.
            Flavour::DarkPlaces => self.call_init()?,
        }
        self.tell_program("CSQC_WorldLoaded", [])?;
        self.server.run_state = ServerState::Active;
        Ok(())
    }

    /// `CSQC_DrawView`: the program's own physics, then the picture.
    fn draw_view(&mut self) -> Result<bool, RunError> {
        if self.client_function("CSQC_UpdateView") == 0 {
            return Ok(false);
        }
        let frame_time = self.side().frame.frame_time;
        self.show_time("frametime", frame_time);
        self.run_program_frames()?;

        let side = self.side();
        let since = side.frame.now - side.map_started_at;
        let ClientFrame {
            time,
            last_time,
            server_time,
            pause,
            intermission,
            completed_at,
            sequence,
            answered,
            game_speed,
            message_times,
            ..
        } = side.frame;
        let seats = i32::try_from(side.frame.seats.len()).unwrap_or(i32::MAX);
        let (drawn, speed) = match pause {
            Pause::Running => ((time - last_time).clamp(0.0, LONGEST_FRAME), game_speed),
            Pause::Paused => (0.0, 0.0),
        };
        self.show_time("frametime", drawn);
        self.show_time("clframetime", frame_time);
        self.show_number("numclientseats", seats);
        self.show_number("intermission", intermission);
        self.show_time("intermission_time", completed_at);
        self.show_time("cltime", since);
        self.show_time("time", server_time);
        self.show_number("clientcommandframe", sequence);
        self.show_number("servercommandframe", answered);
        self.show_time("gamespeed", f64::from(speed));
        if let Some([before, latest]) = message_times {
            self.show_time("servertime", latest);
            self.show_time("serverprevtime", before);
            self.show_time("serverdeltatime", latest - before);
        }
        self.choose_seat(Some(0));

        let side = self.side();
        let screen = side.frame.screen;
        let [width, height] = match side.flavour {
            Flavour::Fte => screen.size,
            Flavour::DarkPlaces => screen.pixels,
        };
        let not_menu = match side.frame.cover {
            Cover::Open => 1.0,
            Cover::Menu | Cover::Console => 0.0,
        };
        let loading = match side.frame.connection {
            Connection::Connecting => self.client_function("CSQC_UpdateViewLoading") != 0,
            Connection::None | Connection::Active => false,
        };
        let [of_width, of_height] = screen.size;
        self.show_time("autocvar_vid_conwidth", f64::from(of_width));
        self.show_time("autocvar_vid_conheight", f64::from(of_height));
        let function = if loading {
            "CSQC_UpdateViewLoading"
        } else {
            "CSQC_UpdateView"
        };
        let side = self.side();
        side.drawn_last = DrawnLast::Flat;
        side.canvas = Canvas::Screen;
        self.tell_program(function, [width, height, not_menu].map(Slot::from_f32))?;
        self.side().canvas = Canvas::Missing;
        self.end_view();
        Ok(true)
    }

    /// The frames of the program's own world, up to the time of the server's.
    fn run_program_frames(&mut self) -> Result<(), RunError> {
        let server_time = self.side().frame.server_time;
        let mode = match self.side().access {
            Access::Game => self.named_global("physics_mode"),
            Access::HudOnly => None,
        };
        let moves = match (mode, self.side().flavour) {
            (Some(mode), _) => mode.as_f32() != 0.0,
            (None, Flavour::Fte) => false,
            (None, Flavour::DarkPlaces) => true,
        };
        if !moves {
            self.server.builtins.engine_mut().clock = server_time;
            self.frame_function("StartFrame")?;
            self.run_threads()?;
            return self.frame_function("EndFrame");
        }
        for _ in 0..TICS {
            let lasts = server_time - self.clock();
            if lasts < SHORTEST_TIC {
                return Ok(());
            }
            self.physics_fteqw(lasts.min(LONGEST_TIC))?;
        }
        if server_time - self.clock() >= SHORTEST_TIC {
            self.server.builtins.engine_mut().clock = server_time;
        }
        Ok(())
    }

    /// Runs `StartFrame` or `EndFrame`, for the world.
    fn frame_function(&mut self, name: &str) -> Result<(), RunError> {
        let world = Slot::from_i32(self.value_of(0));
        self.set_named_global("self", [world]);
        self.set_named_global("other", [world]);
        let clock = self.clock();
        self.show_time("time", clock);
        self.tell_program(name, [])
    }

    fn draw_hud(&mut self, function: HudFunction, scores: Scores) -> Result<bool, RunError> {
        if self.client_function(function.name()) == 0 {
            return Ok(false);
        }
        self.choose_seat(Some(0));
        let side = self.side();
        let since = side.frame.now - side.map_started_at;
        let ClientFrame {
            time, frame_time, ..
        } = side.frame;
        let seats = i32::try_from(side.frame.seats.len()).unwrap_or(i32::MAX);
        let [width, height] = side.frame.screen.size;
        self.show_number("numclientseats", seats);
        self.show_time("time", time);
        self.show_time("frametime", frame_time);
        self.show_time("cltime", since);
        self.set_parms(&[
            [width, height, 0.0].into(),
            [scores.to_float(), 0.0, 0.0].into(),
            Vec3::ZERO,
        ]);
        let function = self.client_function(function.name());
        self.side().canvas = Canvas::Screen;
        self.run(function)?;
        self.side().canvas = Canvas::Missing;
        self.end_polygons();
        Ok(true)
    }

    /// Shows the program a time, in a global that it may not have.
    pub(super) fn show_time(&mut self, name: &str, value: f64) {
        self.show_slots(name, [Slot::from_f32(double_to_float(value))]);
    }

    /// The same for a whole number.
    pub(super) fn show_number(&mut self, name: &str, value: i32) {
        self.show_slots(name, [Slot::from_f32(int_to_float(value))]);
    }
}
