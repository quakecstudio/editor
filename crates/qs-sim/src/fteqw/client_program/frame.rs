// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/cl_parse.c, CL_ProcessUserInfo, CL_SetStatMovevar, CL_SetStatNumeric, CL_SetStatString
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/sbar.c, Sbar_SortFrags
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/client/r_2d.c, R2D_Console_Resize

//! What the client shows a client program of the game (CSM-6): the time, the players, the
//! numbers of the status bar and the moves that the player has made.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use qc_builtins::engine_state::Cvars;
use qc_edict::EdictNumber;
use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::{Bounds, Vec3};

use super::view::SkyRoom;
use crate::fteqw::consoles::Consoles;
use crate::fteqw::keys::KeyBinds;
use crate::fteqw::pmove::Coordinates;
use crate::fteqw::sent::{SentEntity, SentPlayer};
use crate::fteqw::stats::stat;
use crate::protocol::Protocol;
use crate::spawn::{c_atof, c_atoi};

/// `MAX_CL_STATS`: how many numbers of the status bar a player has.
pub const MAX_STATS: usize = 256;
/// `MAX_SPLITS`: how many players one client may have.
pub const MAX_SEATS: usize = 4;
/// The frags that a spectator is sorted by.
const WATCHING: i32 = -999;
/// `LEFT`, `RIGHT` and `HEAD` of `usercmd_t.vr`.
pub const DEVICES: usize = 3;

/// The numbers and texts that the server sends of one player, `stats`, `statsf` and `statsstr`.
#[derive(Clone, Debug, PartialEq)]
pub struct Stats {
    whole: Vec<i32>,
    numbers: Vec<f32>,
    texts: Vec<Vec<u8>>,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            whole: vec![0; MAX_STATS],
            numbers: vec![0.0; MAX_STATS],
            texts: vec![Vec::new(); MAX_STATS],
        }
    }
}

impl Stats {
    /// `CL_SetStatInt`: a stat that is sent as a whole number is a float too.
    pub fn set_whole(&mut self, stat: usize, value: i32) {
        self.set(stat, value, int_to_float(value));
    }

    /// `CL_SetStatFloat`: a stat that is sent as a float is a whole number too.
    pub fn set_number(&mut self, stat: usize, value: f32) {
        self.set(stat, float_to_int(value), value);
    }

    fn set(&mut self, stat: usize, whole: i32, number: f32) {
        if let (Some(kept), Some(kept_number)) =
            (self.whole.get_mut(stat), self.numbers.get_mut(stat))
        {
            *kept = whole;
            *kept_number = number;
        }
    }

    /// `CL_SetStatString`.
    pub fn set_text(&mut self, stat: usize, value: &[u8]) {
        if let Some(kept) = self.texts.get_mut(stat) {
            *kept = value.to_vec();
        }
    }

    /// Stat `stat` as a whole number, 0 for one that there is not.
    #[must_use]
    pub fn whole(&self, stat: usize) -> i32 {
        self.whole.get(stat).copied().unwrap_or(0)
    }

    /// Stat `stat` as a float, 0 for one that there is not.
    #[must_use]
    pub fn number(&self, stat: usize) -> f32 {
        self.numbers.get(stat).copied().unwrap_or(0.0)
    }

    /// Whether the server has said how players move (FTENET-5.2).
    fn has_rules(&self) -> bool {
        self.whole(stat::MOVE_FLAGS) != 0
    }

    /// Stat `stat` as a text.
    #[must_use]
    pub fn text(&self, stat: usize) -> &[u8] {
        self.texts.get(stat).map_or(&[], Vec::as_slice)
    }
}

/// A colour of a player's clothes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClothesColor {
    /// A row of the palette, from 0 to 15.
    Row(u8),
    /// Red, green and blue.
    Mixed([u8; 3]),
}

impl ClothesColor {
    /// `TOP_DEFAULT` and `BOTTOM_DEFAULT`.
    pub(in crate::fteqw) const SHIRT: Self = Self::Row(1);
    pub(in crate::fteqw) const TROUSERS: Self = Self::Row(6);
    /// The rows of the palette, which a program for DarkPlaces has both colours in one number by.
    pub(super) const ROWS: u32 = 16;

    /// A colour as a text has it: `0x` and red, green and blue, or a row of the palette. `None` for
    /// the number that stands for no colour.
    #[must_use]
    pub fn read(word: &[u8]) -> Option<Self> {
        const NO_COLOR: u32 = 0x00ff_ffff;
        const MIXED: u32 = 0xff00_0000;
        const HEX: u32 = 16;
        let number = match word.strip_prefix(b"0x") {
            Some(digits) => {
                let digits = digits
                    .iter()
                    .map_while(|byte| char::from(*byte).to_digit(HEX));
                MIXED | digits.fold(0, |number: u32, digit| number.wrapping_mul(HEX) | digit)
            }
            None => c_atoi(word).cast_unsigned(),
        };
        if number == NO_COLOR {
            return None;
        }
        let [kind, red, green, blue] = number.to_be_bytes();
        Some(if kind == u8::MAX {
            Self::Mixed([red, green, blue])
        } else {
            Self::Row(blue)
        })
    }

    /// `dtopcolor`: the number that FTE keeps it as.
    pub(super) const fn number(self) -> u32 {
        match self {
            Self::Row(row) => u32::from_le_bytes([row, 0, 0, 0]),
            Self::Mixed([red, green, blue]) => u32::from_be_bytes([u8::MAX, red, green, blue]),
        }
    }
}

impl Default for ClothesColor {
    fn default() -> Self {
        Self::Row(0)
    }
}

/// Whether a player plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    Playing,
    /// `spectator` 1: watches only.
    Watching,
}

/// One player of the game, `player_info_t`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Player {
    /// Empty for a slot that no one has.
    pub name: Vec<u8>,
    pub userid: i32,
    pub frags: i32,
    /// How long a message takes to come back, in milliseconds.
    pub ping: i32,
    /// How many of a hundred messages are lost.
    pub lost: i32,
    /// When the player came in, by the client's own clock.
    pub entered_at: f64,
    pub shirt: ClothesColor,
    pub trousers: ClothesColor,
    pub part: Part,
    pub stats: Stats,
    /// `ip`: the player's address, when the server tells it.
    pub address: Vec<u8>,
    /// Whether the player here reads what this one says, and hears its voice, `ignored` and
    /// `vignored`. A link of the console changes them.
    pub words: Heard,
    pub voice: Heard,
}

/// Whether something that another player says is let through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Heard {
    #[default]
    Yes,
    Ignored,
}

impl Heard {
    pub(super) const fn other(self) -> Self {
        match self {
            Self::Yes => Self::Ignored,
            Self::Ignored => Self::Yes,
        }
    }
}

/// Whether a player stands on something.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Footing {
    #[default]
    InAir,
    OnGround,
}

impl Footing {
    /// `onground`, as the program sees it.
    pub(super) const fn to_float(self) -> f32 {
        match self {
            Self::InAir => 0.0,
            Self::OnGround => 1.0,
        }
    }
}

/// One of the players that this client shows, `playerview_t`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seat {
    /// `playernum`: the player's place in the list of players.
    pub player: usize,
    /// `viewentity`: the entity whose eyes the view is from.
    pub view_entity: i32,
    /// Where the player looks.
    pub view_angles: [f32; 3],
    /// `simorg` and `simvel`: where the client puts the player, and how it moves.
    pub origin: Vec3,
    pub velocity: Vec3,
    /// How the server's last message said that it moves.
    pub sent_velocity: Vec3,
    pub footing: Footing,
    /// How fast the server lets the player go, and how it falls.
    pub pace: Pace,
    /// `vrdev`: where the parts of the player's body are.
    pub devices: [Device; DEVICES],
    /// Where the engine itself would have the view (`V_CalcRefdef`).
    pub eye: Vec3,
    pub eye_angles: [f32; 3],
    pub stats: Stats,
}

/// `maxspeed` and `entgravity`: how fast the server lets a player go, and its share of the gravity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    pub top_speed: f32,
    pub gravity: f32,
}

impl Pace {
    /// `sv_maxspeed`, until the server says another.
    const TOP_SPEED: f32 = 320.0;

    /// What the stats say of it, once the server has sent those (`CL_SetStatMovevar`).
    #[must_use]
    pub fn told_by(self, stats: &Stats) -> Self {
        if !stats.has_rules() {
            return self;
        }
        Self {
            top_speed: stats.number(stat::MAX_SPEED),
            gravity: stats.number(stat::OWN_GRAVITY),
        }
    }
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            top_speed: Self::TOP_SPEED,
            gravity: 1.0,
        }
    }
}

/// `movevars`: how players move, as the server says when a client joins. The defaults are for a
/// server that does not say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoveRules {
    pub gravity: f32,
    pub stop_speed: f32,
    pub spectator_speed: f32,
    pub accelerate: f32,
    pub water_accelerate: f32,
    pub friction: f32,
    pub water_friction: f32,
    pub coordinates: Coordinates,
}

impl MoveRules {
    const GRAVITY: f32 = 800.0;
    const STOP_SPEED: f32 = 100.0;
    const SPECTATOR_SPEED: f32 = 500.0;
    const ACCELERATE: f32 = 10.0;
    const FRICTION: f32 = 6.0;

    /// What the stats say of them, once the server has sent those (`CL_SetStatMovevar`).
    #[must_use]
    pub fn told_by(self, stats: &Stats) -> Self {
        if !stats.has_rules() {
            return self;
        }
        Self {
            gravity: stats.number(stat::GRAVITY),
            stop_speed: stats.number(stat::STOP_SPEED),
            spectator_speed: stats.number(stat::SPECTATOR_MAX_SPEED),
            accelerate: stats.number(stat::ACCELERATE),
            water_accelerate: stats.number(stat::WATER_ACCELERATE),
            friction: stats.number(stat::FRICTION),
            water_friction: stats.number(stat::WATER_FRICTION),
            coordinates: self.coordinates,
        }
    }
}

impl Default for MoveRules {
    fn default() -> Self {
        Self {
            gravity: Self::GRAVITY,
            stop_speed: Self::STOP_SPEED,
            spectator_speed: Self::SPECTATOR_SPEED,
            accelerate: Self::ACCELERATE,
            water_accelerate: Self::ACCELERATE,
            friction: Self::FRICTION,
            water_friction: 1.0,
            coordinates: Coordinates::Eighths,
        }
    }
}

/// What a solid entity of the server's is to the things that a client moves, `solidsize`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SentShape {
    /// A box about its origin.
    Box(Bounds),
    /// The model of this number, which is a brush model.
    Model(i32),
}

/// An entity that the server has sent, and that is solid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SentSolid {
    pub entity: EdictNumber,
    pub shape: SentShape,
    pub origin: Vec3,
    pub angles: [f32; 3],
    /// Below 0 it is what the entity is filled with.
    pub skin: f32,
}

impl SentSolid {
    /// Its number as a program has it in `entnum`.
    pub(in crate::fteqw) fn number(&self) -> i32 {
        i32::try_from(self.entity.index()).unwrap_or(0)
    }
}

/// Where the server of a game runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hosting {
    /// On another computer.
    #[default]
    Elsewhere,
    /// In this program, with room for one player or for more.
    Alone,
    Shared,
}

/// A part of the player's body that the engine knows the place of.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Device {
    pub status: u32,
    pub origin: Vec3,
    pub angles: [i16; 3],
    pub velocity: Vec3,
    pub turning: [i16; 3],
    pub weapon: u64,
}

/// What a player asked for over a moment, `usercmd_t`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Move {
    pub sequence: i32,
    /// How long it lasts.
    pub milliseconds: f32,
    /// 65536 is a whole turn.
    pub angles: [i16; 3],
    pub forward: i32,
    pub side: i32,
    pub up: i32,
    pub buttons: u64,
    pub impulse: u64,
    pub light_level: u32,
    pub weapon: u64,
    pub server_time: f64,
    pub client_time: f64,
    pub cursor: [f32; 2],
    pub cursor_start: Vec3,
    pub cursor_end: Vec3,
    pub cursor_entity: u32,
    pub devices: [Device; DEVICES],
}

/// The moves that one message to the server had, `outframe_t`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SentMoves {
    pub sequence: i32,
    /// When it was sent, by the client's own clock.
    pub sent_at: f64,
    /// Each seat's.
    pub moves: Vec<Move>,
}

/// How far the client is into a game, `cls.state`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connection {
    #[default]
    None,
    Connecting,
    Active,
}

/// Whether the game goes on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pause {
    #[default]
    Running,
    Paused,
}

/// `keydestmask_t`: what may have the keys instead of the game, the least first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cover {
    /// The line that a player types a message in.
    Message,
    Menu,
    Console,
}

/// Where the mouse is, and how far it has moved since it was last asked, in the units that pictures
/// are drawn in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mouse {
    /// `mousecursor_x` and `mousecursor_y`.
    pub place: [f32; 2],
    /// `mousemove_x` and `mousemove_y`.
    pub moved: [f32; 2],
}

/// Whether the game that is shown is a recording.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Playback {
    #[default]
    Live,
    Demo,
    /// A recording of every player, `DPB_MVD`.
    MultiView,
}

/// The keys that a player tells the server, each with its value, which may have any bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserInfo(BTreeMap<Vec<u8>, Vec<u8>>);

impl UserInfo {
    /// The value of `key`, empty when it has none.
    #[must_use]
    pub fn get(&self, key: &[u8]) -> &[u8] {
        self.0.get(key).map_or(&[], Vec::as_slice)
    }

    /// `InfoBuf_SetStarBlobKey`: an empty value takes the key out.
    pub fn set(&mut self, key: &[u8], value: &[u8]) {
        if value.is_empty() {
            self.0.remove(key);
        } else {
            self.0.insert(key.to_vec(), value.to_vec());
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&[u8], &[u8])> {
        self.0.iter().map(|(key, value)| (&**key, &**value))
    }
}

/// The size of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    /// `vid.width` and `vid.height`: in the units that pictures are drawn in.
    pub size: [f32; 2],
    /// `vid.pixelwidth` and `vid.pixelheight`.
    pub pixels: [f32; 2],
    /// `vid.dpi_x` and `vid.dpi_y`: how many pixels an inch has.
    pub density: [f32; 2],
}

impl Screen {
    /// `vid.dpi_x` when the system does not say.
    const DENSITY: f32 = 96.0;
    /// The height that pictures are drawn for when no setting says.
    const HEIGHT: f32 = 480.0;
    /// The least size that `vid_minsize` starts with, and that FTE itself needs.
    const LEAST: [i32; 2] = [320, 200];

    /// `R2D_Console_Resize`: a screen of `pixels`, in the units that `settings` ask for (CSM-32).
    #[must_use]
    pub fn of(pixels: [f32; 2], settings: &Cvars) -> Self {
        let whole = |name: &str| settings.value(name).map_or(0, float_to_int);
        let words = |name: &str| {
            let text = settings.text(name).unwrap_or_default();
            let words = text.split_ascii_whitespace();
            words
                .map(|word| c_atof(word.as_bytes()))
                .collect::<Vec<_>>()
        };
        let [across, down] = pixels.map(float_to_int);
        let least = words("vid_minsize");
        let least: [f32; 2] = [0, 1].map(|axis| {
            let own = Self::LEAST.get(axis).copied().map_or(0.0, int_to_float);
            let first = if least.is_empty() { own } else { 0.0 };
            least.get(axis).copied().unwrap_or(first)
        });
        let scales = words("vid_conautoscale");
        let scale = scales.first().copied().unwrap_or(0.0);
        let size = if scale > 0.0 {
            let second = scales.get(1).copied().filter(|second| *second > 0.0);
            let shares = [scale, second.unwrap_or(scale)].map(|scale| 1.0 / scale);
            let [width, height] = [across, down].map(int_to_float);
            let [wide, tall] = shares;
            [width * wide, height * tall].map(float_to_int)
        } else {
            let part = |of: i32, by: i32, whole: i32| of.wrapping_mul(by).checked_div(whole);
            let mut size = [whole("vid_conwidth"), whole("vid_conheight")];
            if size == [0; 2] {
                let [_, least_height] = least;
                let art = words("vid_baseheight").into_iter();
                let art = art.filter(|art| *art < int_to_float(down) && *art >= least_height);
                size = [0, Self::height_for(down, art.fold(0.0, f32::max))];
            }
            let [width, height] = size;
            match (width, height) {
                (0, height) => [part(height, across, down).unwrap_or(across), height],
                (width, 0) => [width, part(width, down, across).unwrap_or(down)],
                size => size.into(),
            }
        };
        let mut shown = [0.0; 2];
        let bounds = size.into_iter().zip(least).zip(Self::LEAST);
        for (shown, ((size, least), own)) in shown.iter_mut().zip(bounds) {
            let size = if int_to_float(size) < least {
                float_to_int(least)
            } else {
                size
            };
            *shown = int_to_float(size.max(own));
        }
        Self {
            size: shown,
            pixels,
            density: [Self::DENSITY; 2],
        }
    }

    /// How high a screen of `down` pixels is for pictures that were drawn for a height of `art`: a
    /// half, a quarter and so on of the pixels, as long as no picture gets smaller.
    fn height_for(down: i32, art: f32) -> i32 {
        let art = float_to_int(art);
        if art == 0 {
            return float_to_int(Self::HEIGHT);
        }
        let mut height = down;
        while height >> 1 >= art {
            height >>= 1;
        }
        height
    }

    /// A place among the dots of the screen, in the units that pictures are drawn in.
    pub(super) fn on_screen(self, [across, down]: [f32; 2]) -> [f32; 2] {
        let ([width, height], [dots_across, dots_down]) = (self.size, self.pixels);
        [across * width / dots_across, down * height / dots_down]
    }

    /// `Font_Transform`: a place on the screen in whole pixels.
    pub(super) fn to_pixels(self, [x, y]: [f32; 2]) -> [i32; 2] {
        let ([width, height], [across, down]) = (self.size, self.pixels);
        [x * across / width, y * down / height].map(float_to_int)
    }
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            size: [0.0; 2],
            pixels: [0.0; 2],
            density: [Self::DENSITY; 2],
        }
    }
}

/// The game as the client has it in one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClientFrame {
    /// `realtime`: the client's own clock.
    pub now: f64,
    /// `cl.time`, now and in the frame before, and `cl.servertime`.
    pub time: f64,
    pub last_time: f64,
    pub server_time: f64,
    /// `host_frametime`.
    pub frame_time: f64,
    /// When the last two messages about the entities were for, the older first.
    pub message_times: Option<[f64; 2]>,
    /// `cl.gamespeed`: 1 for a game that runs as fast as the clock.
    pub game_speed: f32,
    pub pause: Pause,
    pub connection: Connection,
    /// What is open over the game.
    pub covers: BTreeSet<Cover>,
    pub screen: Screen,
    pub mouse: Mouse,
    /// The commands of the keys, which the program may change.
    pub keys: KeyBinds,
    /// The consoles of the client, those of its programs among them.
    pub consoles: Consoles,
    pub playback: Playback,
    /// `cls.userinfo`: what each seat tells the server of its player, which the program may change.
    pub user_info: [UserInfo; MAX_SEATS],
    /// `cl.intermissionmode` and `cl.completed_time`.
    pub intermission: i32,
    pub completed_at: f64,
    pub seats: Vec<Seat>,
    /// As many as the server has room for.
    pub players: Vec<Player>,
    /// How players move, and what they can run into.
    pub rules: MoveRules,
    pub solids: Rc<[SentSolid]>,
    /// The entities of the server's last message, by rising numbers. `None` before the first.
    pub entities: Option<Rc<[SentEntity]>>,
    /// `cl.currentpacktime`: the moment of the server's clock that they are shown at.
    pub entities_at: f64,
    /// `cl.maxlerpents`: one more than the highest number that the client has room for.
    pub entity_room: usize,
    /// Each player that the server's last message has, in a game that sends players apart from its
    /// other entities.
    pub sent_players: Rc<[Option<SentPlayer>]>,
    pub hosting: Hosting,
    /// `cl.deathmatch`.
    pub deathmatch: i32,
    /// The room that the map has for its sky.
    pub sky_room: Option<SkyRoom>,
    /// The address of the server, and the name that it was asked for by.
    pub address: Vec<u8>,
    pub server_name: Vec<u8>,
    /// What the client and the server speak.
    pub protocol: Protocol,
    /// The number that the server let the client in with.
    pub challenge: u32,
    /// `cl.movesequence`: the number of the move that is being made now.
    pub sequence: i32,
    /// `cl.ackedmovesequence`: the last move that the server has answered.
    pub answered: i32,
    /// The moves that have been sent, the older first.
    pub sent: Vec<SentMoves>,
    /// `cl_pendingcmd`: what each seat has asked for since.
    pub pending: Vec<Move>,
}

impl ClientFrame {
    /// Whether a menu or the console has the keys.
    pub(super) fn is_covered(&self) -> bool {
        self.covers.contains(&Cover::Menu) || self.covers.contains(&Cover::Console)
    }

    /// `Sbar_SortFrags (true, false)`: the players, the one with the most frags first.
    pub(super) fn by_frags(&self) -> Vec<usize> {
        let named = self.players.iter().enumerate();
        let mut sorted: Vec<_> = named
            .filter(|(_, player)| !player.name.is_empty())
            .map(|(place, player)| match player.part {
                Part::Playing => (place, player.frags),
                Part::Watching => (place, WATCHING),
            })
            .collect();
        // Players of the same frags change places as the first is taken for each place in turn.
        for first in 0..sorted.len() {
            for other in first.saturating_add(1)..sorted.len() {
                let frags = |place: usize| sorted.get(place).map(|(_, frags)| *frags);
                if frags(first) < frags(other) {
                    sorted.swap(first, other);
                }
            }
        }
        sorted.into_iter().map(|(place, _)| place).collect()
    }

    /// The entity of number `entity` as the server's last message has it.
    pub(super) fn sent_entity(&self, entity: EdictNumber) -> Option<&SentEntity> {
        let sent = self.entities.as_deref()?;
        sent.iter().find(|sent| sent.entity == entity)
    }

    /// The moves that were sent as number `sequence`.
    pub(super) fn sent_as(&self, sequence: i32) -> Option<&SentMoves> {
        self.sent
            .iter()
            .rev()
            .find(|sent| sent.sequence == sequence)
    }
}

#[cfg(test)]
mod tests {
    use super::{ClientFrame, Part, Player, Stats};

    fn player(name: &str, frags: i32) -> Player {
        Player {
            name: name.into(),
            frags,
            ..Player::default()
        }
    }

    // spec CSM-6.3: the players are sorted by their frags, a spectator is below them, and a slot
    // that no one has is not there
    #[test]
    fn players_are_sorted_by_frags() {
        let watcher = Player {
            part: Part::Watching,
            ..player("watcher", 100)
        };
        let frame = ClientFrame {
            players: vec![
                player("low", -3),
                player("", 50),
                watcher,
                player("high", 9),
                player("mid", 4),
            ],
            ..ClientFrame::default()
        };
        assert_eq!(frame.by_frags(), [3, 4, 0, 2]);
        assert!(ClientFrame::default().by_frags().is_empty());
    }

    // spec CSM-7.1: a stat is a whole number and a float, whichever it is sent as
    #[test]
    fn a_stat_is_a_whole_number_and_a_float() {
        let mut stats = Stats::default();
        stats.set_whole(3, 7);
        stats.set_number(4, 2.75);
        stats.set_text(5, b"text");
        // One past the last is not there.
        stats.set_whole(256, 1);
        stats.set_text(256, b"none");
        assert_eq!(
            (stats.whole(3), stats.whole(4), stats.whole(256)),
            (7, 2, 0)
        );
        assert_eq!(
            [3, 4, 256].map(|stat| stats.number(stat).to_bits()),
            [7.0_f32, 2.75, 0.0].map(f32::to_bits)
        );
        assert_eq!((stats.text(5), stats.text(256)), (&b"text"[..], &b""[..]));
    }
}
