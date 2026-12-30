// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/pr_csqc.c, CSQC_ChangeLocalPlayer, CSQC_FindGlobals, CSQC_CheckHeaderCrc

//! What a client's program knows of the client that runs it, and how the engine calls it.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use qc_builtins::fte::ProgramKind;
use qc_edict::EdictNumber;
use qc_types::Slot;
use qc_vm::RunError;
use qs_units::Vec3;

use super::console_links::ShortNames;
use super::devices::ClientDevices;
use super::dynamic_lights::DynamicLights;
use super::effects::Effect;
use super::entities::Followed;
use super::frame::{ClientFrame, MAX_SEATS, Pause, Seat};
use super::incoming::Incoming;
use super::lights::Style;
use super::locations::Locations;
use super::models::World;
use super::polygons::Pen;
use super::scene::{Drawing, DrawnLast, SceneParts, Shader};
use super::server_list::ServerList;
use super::skins::Skins;
use super::text::Fonts;
use super::view::View;
use crate::fteqw::keys::KeyNumber;
use crate::server::ServerCall;

/// How much of the game a client's program may see, `csqc_nogameaccess`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Access {
    /// All that the client knows.
    #[default]
    Game,
    /// Only what a status bar shows: the program is the server's `progs.dat`, or one that the
    /// server does not know of.
    HudOnly,
}

/// Whether the player holds the key for the scoreboard, `sb_showscores` and `sb_showteamscores`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scores {
    #[default]
    Hidden,
    Players,
    Teams,
    Both,
}

impl Scores {
    pub(super) const fn to_float(self) -> f32 {
        const BOTH: f32 = 3.0;
        match self {
            Self::Hidden => 0.0,
            Self::Players => 1.0,
            Self::Teams => 2.0,
            Self::Both => BOTH,
        }
    }
}

/// Whose rules the program is written for, `csqc_isdarkplaces`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::fteqw) enum Flavour {
    #[default]
    Fte,
    DarkPlaces,
}

impl Flavour {
    /// `PROGHEADER_CRC_CSQC_DP`, and another that programs for DarkPlaces have.
    const DARKPLACES_CRCS: [i32; 2] = [52195, 23147];

    /// `CSQC_CheckHeaderCrc`: whose rules a program with the header checksum `crc` is written for.
    pub(super) fn of(crc: i32) -> Self {
        if Self::DARKPLACES_CRCS.contains(&crc) {
            Self::DarkPlaces
        } else {
            Self::Fte
        }
    }
}

/// `r_refdef.warndraw`: whether what the program draws is seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Canvas {
    /// No frame is being drawn.
    #[default]
    Missing,
    Screen,
}

/// The globals that a program without access to the game does not see set.
const GAME_GLOBALS: &[&str] = &[
    "view_angles",
    "physics_mode",
    "pmove_org",
    "pmove_vel",
    "pmove_onground",
];

/// The start of the names of a move's globals, of which such a program sees only these set.
const MOVE_GLOBALS: &str = "input_";
const SEEN_OF_MOVES: &[&str] = &[
    "input_timelength",
    "input_head_velocity",
    "input_head_avelocity",
    "input_left_velocity",
    "input_left_avelocity",
    "input_right_velocity",
    "input_right_avelocity",
];

/// The functions that such a program does not have called.
const GAME_FUNCTIONS: &[&str] = &[
    "CSQC_UpdateView",
    "CSQC_UpdateViewLoading",
    "CSQC_Parse_StuffCmd",
    "CSQC_Parse_SetAngles",
    "CSQC_Input_Frame",
    "CSQC_Event_Sound",
    "CSQC_ServerSound",
    "CSQC_Parse_TempEntity",
];

/// What a client's program is run with.
#[derive(Clone, Debug, Default)]
pub(in crate::fteqw) struct ClientSide {
    /// The game, as the client lends it.
    pub(in crate::fteqw) frame: ClientFrame,
    pub(in crate::fteqw) access: Access,
    pub(in crate::fteqw) flavour: Flavour,
    /// `cl.mapstarttime`, by the client's own clock.
    pub(in crate::fteqw) map_started_at: f64,
    /// `csqc_playerseat`: the player whose view the program is at.
    pub(in crate::fteqw) seat: Option<usize>,
    /// `net_message`, while the program may read it.
    pub(super) incoming: Incoming,
    /// What the program asks of the client that runs it.
    pub(in crate::fteqw) asked: Asked,
    /// The map that the program is in.
    pub(in crate::fteqw) world: World,
    /// `cl.model_csqcname`: the models that only the program has, the first of them number -1.
    pub(super) models: Vec<String>,
    pub(in crate::fteqw) skins: Skins,
    /// `cl.particle_csname`: the particle effects that only the program has, the first of them
    /// number -1.
    pub(super) effects: Vec<Vec<u8>>,
    /// When the program was last told that `boxparticles` does not know its flags.
    pub(super) flags_warned: Option<f64>,
    /// `cl_lightstyle`.
    pub(super) styles: Vec<Style>,
    pub(super) devices: ClientDevices,
    /// `r_refdef`: the view that the program is setting up, and what it has put into it.
    pub(super) view: View,
    pub(super) scene: SceneParts,
    pub(super) lights: DynamicLights,
    pub(super) pen: Pen,
    pub(super) drawn_last: DrawnLast,
    /// `r_shaders`: the shaders that the program has asked for, the first of them number 1.
    pub(super) shaders: Vec<Rc<Shader>>,
    /// The size of each texture that the program has made.
    pub(super) texture_sizes: BTreeMap<Vec<u8>, [i32; 2]>,
    /// The pictures that the program has asked for.
    pub(super) pictures: BTreeSet<Vec<u8>>,
    pub(super) fonts: Fonts,
    pub(super) canvas: Canvas,
    /// `csqcent`: the program's entity for each of the server's that it was told of.
    pub(super) entities: BTreeMap<EdictNumber, EdictNumber>,
    /// The entities that the server sends for the engine to draw, and the program shows.
    pub(super) followed: Followed,
    pub(super) locations: Locations,
    /// The keys that are down, each on its device.
    pub(super) held: BTreeSet<(KeyNumber, u32)>,
    /// Whether a menu's program has its menu open.
    pub(super) has_menu: bool,
    /// `qcinput_scan` and `qcinput_unicode`: the key that the program is being told of.
    pub(super) told_key: [f32; 2],
    /// The short names for pictures that a player may type, once they are read.
    pub(super) short_names: Option<ShortNames>,
    pub(super) server_list: ServerList,
    /// `csqc_printbuffer`: what is printed of a line that has not ended.
    pub(super) printed: Vec<u8>,
    /// `csqc_deprecated_warned`: how often the program did what it should no longer do.
    pub(super) warned: u32,
    /// `gfx/palette.lmp`.
    pub(super) palette: Vec<u8>,
    /// The text of the map's entities.
    pub(super) map_text: Vec<u8>,
    /// The text that `getentitytoken` reads, and how far it is.
    pub(super) words: Option<(Vec<u8>, usize)>,
}

/// What a client's program asks of the client that runs it.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    /// `cl.implicitpause`.
    pub pause: Pause,
    /// `in_sensitivityscale`: what the mouse's moves are multiplied by.
    pub sensitivity: f32,
    /// Bytes for the server.
    pub to_server: Vec<u8>,
    /// Texts for the middle of a player's screen, the older first.
    pub centre: Vec<(usize, Vec<u8>)>,
    /// Texts for the players of the server that runs here, each for the one in this slot or for all.
    pub to_players: Vec<(Option<usize>, Vec<u8>)>,
    /// Sounds to load, before they are played.
    pub sounds: Vec<Vec<u8>>,
    /// What to show and play, in the order that the program asked for it.
    pub effects: Vec<Effect>,
    /// What to draw, in the program's order.
    pub drawings: Vec<Drawing>,
    /// The file of another map, which the view is of from now on.
    pub world: Option<String>,
    /// How the program has the mouse.
    pub mouse: MouseUse,
    /// The picture that the mouse points with, `None` for the client's own.
    pub cursor: Option<Cursor>,
    /// Where the mouse is to be put.
    pub mouse_to: Option<[f32; 2]>,
    /// The title of the window, empty for the client's own.
    pub caption: Vec<u8>,
    /// What to copy, in the order that the program asked for it.
    pub copied: Vec<(Clipboard, Vec<u8>)>,
    pub controllers: Vec<ControllerEffect>,
}

/// Whether a program has the mouse's moves or its place, `key_dest_absolutemouse`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseUse {
    /// The mouse turns the player, and no cursor is seen.
    #[default]
    Moves,
    Place,
}

/// `key_customcursor`: a picture that the mouse points with.
#[derive(Clone, Debug, PartialEq)]
pub struct Cursor {
    pub picture: Vec<u8>,
    /// The pixel of the picture that points.
    pub hotspot: [f32; 2],
    pub scale: f32,
}

/// `clipboardtype_t`: what the system keeps a copied text as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clipboard {
    Copied,
    /// The text that is selected, which some systems paste with the middle button of the mouse.
    Selected,
}

/// What a program has a game controller do.
#[derive(Clone, Debug, PartialEq)]
pub enum ControllerEffect {
    /// How strongly the slow and the fast motor shake it, and for how many milliseconds.
    Rumble(i32, [u16; 2], u32),
    /// The same of the left and the right trigger.
    RumbleTriggers(i32, [u16; 2], u32),
    /// The colour of its light.
    Light(i32, Vec3),
    /// What its triggers do, in the controller's own bytes.
    Triggers(i32, Vec<u8>),
}

impl Default for Asked {
    fn default() -> Self {
        Self {
            pause: Pause::Running,
            sensitivity: 1.0,
            to_server: Vec::new(),
            centre: Vec::new(),
            to_players: Vec::new(),
            sounds: Vec::new(),
            effects: Vec::new(),
            drawings: Vec::new(),
            world: None,
            mouse: MouseUse::Moves,
            cursor: None,
            mouse_to: None,
            caption: Vec::new(),
            copied: Vec::new(),
            controllers: Vec::new(),
        }
    }
}

impl ClientSide {
    pub(super) fn new(access: Access, flavour: Flavour, now: f64) -> Self {
        Self {
            access,
            flavour,
            map_started_at: now,
            ..Self::default()
        }
    }

    /// `csqc_playerview`: the player at whose view the program is, `None` when it is at none.
    pub(in crate::fteqw) fn player(&self) -> Option<&Seat> {
        self.frame.seats.get(self.seat?)
    }

    /// Whether the program does not have its function `name` called.
    fn hides(&self, name: &str) -> bool {
        match self.access {
            Access::Game => false,
            Access::HudOnly => GAME_FUNCTIONS.contains(&name),
        }
    }
}

impl ServerCall<'_, '_, '_> {
    /// What the program that runs is run with.
    pub(in crate::fteqw) fn side(&mut self) -> &mut ClientSide {
        self.server.fteqw.client.get_or_insert_default()
    }

    /// Whether the program is a menu's.
    pub(super) fn is_menu(&self) -> bool {
        match self.server.builtins.engine().fte.numbers.kind() {
            ProgramKind::Menu => true,
            ProgramKind::Client | ProgramKind::Server(_) => false,
        }
    }

    /// The function that the engine calls as `name`, 0 when there is none to call.
    pub(super) fn client_function(&mut self, name: &str) -> i32 {
        const HUD: [&str; 2] = ["CSQC_DrawHud", "CSQC_DrawScores"];
        const WHOLE_VIEW: [&str; 2] = ["CSQC_UpdateView", "CSQC_UpdateViewLoading"];
        if self.side().hides(name) {
            return 0;
        }
        // A program that draws the whole view draws its own status bar.
        if HUD.contains(&name)
            && WHOLE_VIEW
                .into_iter()
                .any(|whole| self.client_function(whole) != 0)
        {
            return 0;
        }
        self.function_named(name.as_bytes())
    }

    /// Calls the program's function `name` with `parms`, one slot each; whether it has one.
    pub(super) fn call_program<const N: usize>(
        &mut self,
        name: &str,
        parms: [Slot; N],
    ) -> Result<bool, RunError> {
        let function = self.client_function(name);
        if function == 0 {
            return Ok(false);
        }
        let parms = parms.map(|slot| [slot, Slot::ZERO, Slot::ZERO]);
        self.set_parm_slots(&parms);
        self.run(function)?;
        Ok(true)
    }

    /// The same, when what it answers says nothing.
    pub(super) fn tell_program<const N: usize>(
        &mut self,
        name: &str,
        parms: [Slot; N],
    ) -> Result<(), RunError> {
        self.call_program(name, parms).map(|_| ())
    }

    /// The same, for a function that answers whether it has seen to the matter.
    pub(super) fn ask_program<const N: usize>(
        &mut self,
        name: &str,
        parms: [Slot; N],
    ) -> Result<bool, RunError> {
        Ok(self.call_program(name, parms)? && self.returned().as_f32() != 0.0)
    }

    /// `PR_TempString`: a text for the program that it need not keep.
    pub(in crate::fteqw) fn temporary(&mut self, text: &[u8]) -> Slot {
        let strings = &mut self.server.builtins.engine_mut().strings;
        Slot::from_i32(strings.set_temp(text.to_vec()))
    }

    /// `PR_NewString`: a text that lasts as long as the program.
    pub(super) fn new_text(&mut self, text: &[u8]) -> Slot {
        let strings = &mut self.server.builtins.engine_mut().strings;
        Slot::from_i32(strings.make(text.to_vec()))
    }

    /// `CSQC_ChangeLocalPlayer`: the program is at the view of player `seat` of this client's
    /// (CSM-6.7).
    pub(in crate::fteqw) fn choose_seat(&mut self, seat: Option<usize>) {
        let side = self.side();
        side.seat = seat.filter(|seat| *seat < MAX_SEATS);
        let player = side.player().cloned();
        let access = side.access;
        let pending = side
            .seat
            .and_then(|seat| side.frame.pending.get(seat).copied());
        let is_there = side.seat.is_some();
        let seen = player.unwrap_or_default();
        let place = i32::try_from(seen.player).unwrap_or(i32::MAX);
        let entity = if seen.view_entity != 0 {
            seen.view_entity
        } else if is_there {
            place.saturating_add(1)
        } else {
            0
        };
        self.show_number("player_localentnum", entity);
        self.show_number("player_localnum", place);
        match access {
            Access::Game => {}
            Access::HudOnly => return,
        }
        self.show_slots("view_angles", seen.view_angles.map(Slot::from_f32));
        if !is_there {
            return;
        }
        self.show_move(&pending.unwrap_or_default());
        self.show_slots("pmove_org", seen.origin.get().map(Slot::from_f32));
        self.show_slots("pmove_vel", seen.velocity.get().map(Slot::from_f32));
        self.show_slots("pmove_onground", [Slot::from_f32(seen.footing.to_float())]);
    }

    /// Sets a global of the program's that the engine shows it something in, unless the program may
    /// not see it.
    pub(super) fn show_slots<const N: usize>(&mut self, name: &str, slots: [Slot; N]) {
        if self.sees(name) {
            self.set_named_global(name, slots);
        }
    }

    /// Whether the program sees the global `name` set.
    fn sees(&mut self, name: &str) -> bool {
        match self.side().access {
            Access::Game => true,
            Access::HudOnly => {
                let is_moves = name.starts_with(MOVE_GLOBALS);
                !GAME_GLOBALS.contains(&name) && (!is_moves || SEEN_OF_MOVES.contains(&name))
            }
        }
    }
}
