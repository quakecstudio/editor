// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: QW/client/view.c, V_CalcRefdef, V_RenderView, DropPunchAngle

//! QuakeWorld's client (`docs/spec/quakeworld.md`, QW-14): it reads the packets of its own end
//! of the connection, protocol 28's messages, into the client's state and its frames, answers
//! the signon with the string commands id's client sends, runs the client commands of the text
//! the server stuffs, sends its commands (`send`), predicts its own move and the other players'
//! (`predict`), and each frame places the players and the entities as `CL_LinkPlayers` and
//! `CL_LinkPacketEntities` do, so the client's relink and the renderer draw them.

use self::entities::Frame;
use qc_builtins::info::{InfoString, MAX_INFO_STRING, MAX_SERVERINFO_STRING};
use qs_sim::protocol::quakeworld::{MAX_CLIENTS, PF_DEAD, PF_GIB, UPDATE_MASK};
use qs_sim::quakeworld_client::{MoveCmd, NetAdr, Netchan, Side};
use qs_units::Vec3;

use super::{Client, Event, GameState, ModelIndex, ParseError, Score, SentEntity, stat};
use crate::entity::Baseline;
use crate::hud::{Board, NET_GRAPH_SIZE};
use crate::models::{Models, Random};
use crate::view::{Body, Footing, QuakeWorldView};

mod bar;
mod cam;
mod connection;
mod connectionless;
mod demo;
mod download;
mod entities;
mod fteqw;
mod link;
mod messages;
mod net_graph;
mod packets;
mod predict;
mod send;
mod skin;
mod temp_entities;
#[cfg(test)]
mod tests;
mod upload;

use self::connection::Connection;
pub use self::demo::QuakeWorldDemo;
use self::link::Placed;
use self::packets::Packets;
use self::predict::Prediction;
pub use self::send::QuakeWorldSettings;
pub use self::skin::{SKIN_HEIGHT, SKIN_WIDTH, SkinFault, SkinPic};

/// `MAX_EDICTS`, the baselines the client keeps, `cl_baselines[MAX_EDICTS]`.
pub const QW_MAX_EDICTS: usize = 768;
/// `MAX_EXPLOSIONS`.
const MAX_EXPLOSIONS: usize = 8;
/// The high bit of `svc_serverdata`'s player byte, a spectator's: `if (cl.playernum & 128)`.
const SPECTATOR_BIT: i32 = 128;
/// `NET_TIMINGS`, the sequences `CL_CalcNet` keeps a latency for, which the net graph's
/// columns are (QW-17.2).
const NET_TIMINGS: usize = NET_GRAPH_SIZE[0];
/// The models the client loads itself, `Mod_ForName (..., true)`: the beams' and the explosion
/// sprite, after the server's (QW-14.6).
pub(super) const EXPLOSION_SPRITE: &str = "progs/s_explod.spr";
/// `progs/player.mdl`, whose entities wear their client's colours.
pub(super) const PLAYER_MODEL: &str = "progs/player.mdl";
/// The models whose file's CRC the client sends the server, each with its userinfo key:
/// `Mod_LoadAliasModel`'s `!strcmp(loadmodel->name, "progs/player.mdl") ? pmodel_name :
/// emodel_name` for `progs/player.mdl` and `progs/eyes.mdl` (QW-14.2).
const CHECKED_MODELS: [(&str, &str); 2] = [(PLAYER_MODEL, "pmodel"), ("progs/eyes.mdl", "emodel")];
/// `ent->angles[PITCH] = -state->viewangles[PITCH]/3;`.
const PITCH_SCALE: f32 = 3.0;
/// `ent->angles[ROLL] = V_CalcRoll (ent->angles, state->velocity)*4;`.
const ROLL_SCALE: f32 = 4.0;
/// `R_RunParticleEffect (pos, vec3_origin, 73, 20*cnt)`: blood's colour.
const BLOOD_COLOR: i32 = 73;
/// A muzzle flash: `dl->radius = 200 + (rand()&31); dl->minlight = 32; dl->die = cl.time +
/// 0.1;`, 18 units ahead of the player's origin.
const FLASH_RADIUS: f32 = 200.0;
/// See [`FLASH_RADIUS`].
const FLASH_MINLIGHT: f32 = 32.0;
/// See [`FLASH_RADIUS`].
const FLASH_TIME: f32 = 0.1;
/// See [`FLASH_RADIUS`].
const FLASH_AHEAD: f32 = 18.0;
/// `cl.gametype`: QuakeWorld's status bar is always a deathmatch's (QW-14.5).
const GAME_DEATHMATCH: i32 = 1;

/// Whether the client plays or watches, the high bit of `svc_serverdata`'s player byte.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    /// A player.
    #[default]
    Player,
    /// A spectator, `cl.spectator`.
    Spectator,
}

/// A player's slot on the server, `cl.playernum`: its place in each frame's player states,
/// and one less than its entity's number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerNum(usize);

impl PlayerNum {
    /// The player in slot `slot`.
    #[must_use]
    pub const fn new(slot: usize) -> Self {
        Self(slot)
    }

    /// The slot, the player's place in `cl.players` and each frame's `playerstate`.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0
    }

    /// The player's entity, `cl.playernum + 1`.
    #[must_use]
    pub const fn entity(self) -> usize {
        self.0.saturating_add(1)
    }
}

/// How far the client is through its connection and signon, `cls.state` (QW-14.2, QW-21.10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    /// `ca_disconnected`: no link with a server; connecting asks for a challenge.
    Disconnected,
    /// `ca_demostart`: a demo opened, its first message not yet read (QW-26.5).
    DemoStart,
    /// `ca_connected`: connected, the serverdata not yet read.
    #[default]
    Connected,
    /// `ca_onserver`: the serverdata read, the lists and signon buffers coming.
    OnServer,
    /// `ca_active`: the first frame after the signon was read.
    Active,
}

impl Stage {
    /// `cls.state >= ca_connected`.
    #[must_use]
    pub const fn connected(self) -> bool {
        match self {
            Self::Disconnected | Self::DemoStart => false,
            Self::Connected | Self::OnServer | Self::Active => true,
        }
    }
}

/// When a frame's packet came back, `frame_t`'s `receivedtime` (QW-14.11).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reply {
    /// The time it was read, from `realtime`; 0 before any.
    At(f64),
    /// `-1`: sent, and no reply read.
    Waiting,
    /// `-2`: the server choked its reply.
    Choked,
}

/// `struct predicted_player` (QW-14.15): where a player of the latest packet is, for the
/// players' boxes the prediction clips against.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PredictedPlayer {
    /// `active`: present in the latest packet with a model.
    active: Presence,
    flags: i32,
    /// `origin`, predicted.
    origin: Vec3,
}

/// Whether a player is in the latest packet with a model, `predicted_player`'s `active`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Presence {
    /// Not in it, or with no model.
    #[default]
    Absent,
    /// In it.
    Present,
}

/// A player's details, `player_info_t` (QW-14.4).
#[derive(Clone, Debug, PartialEq)]
struct PlayerInfo {
    userid: i32,
    userinfo: InfoString,
    ping: i32,
    pl: i32,
    entertime: f32,
    /// `topcolor` and `bottomcolor`, `atoi` of the userinfo's (QW-25.6).
    topcolor: i32,
    bottomcolor: i32,
    /// `sc->skin`, its place in `skin.c`'s cache, `None` for none (QW-25.2).
    skin: Option<usize>,
    /// `_topcolor` and `_bottomcolor`: the colours its texture was last made in (QW-25.6).
    translated: [i32; 2],
}

impl PlayerInfo {
    /// `player->spectator`: a spectator when its userinfo's `*spectator` is not empty
    /// (`CL_ProcessUserInfo`, QW-14.4).
    fn role(&self) -> Role {
        if self.userinfo.value_for_key(b"*spectator").is_empty() {
            Role::Player
        } else {
            Role::Spectator
        }
    }
}

impl Default for PlayerInfo {
    fn default() -> Self {
        Self {
            userid: 0,
            userinfo: InfoString::new(MAX_INFO_STRING),
            ping: 0,
            pl: 0,
            entertime: 0.0,
            topcolor: 0,
            bottomcolor: 0,
            skin: None,
            translated: [0; 2],
        }
    }
}

/// What a QuakeWorld client keeps beside the client's state (QW-14).
#[derive(Clone, Debug)]
pub struct QuakeWorld {
    /// The map's `checksum2`, which `prespawn` sends (QW-13.8): the host loads the map the
    /// client would.
    map_check: u32,
    /// `cls.qport`, which every packet it sends carries (QW-21.1).
    qport: u16,
    /// `cl.servercount`.
    servercount: i32,
    /// `cl.playernum`.
    playernum: PlayerNum,
    role: Role,
    sound_names: Vec<String>,
    model_names: Vec<String>,
    baselines: Vec<Baseline>,
    /// `cl.movemessages`, the commands made this level (QW-14.10).
    movemessages: u32,
    /// The client's settings.
    settings: QuakeWorldSettings,
    players: Vec<PlayerInfo>,
    /// `cl.serverinfo`.
    serverinfo: InfoString,
    /// `cl.punchangle`.
    punch: f32,
    /// `cl.completed_time`, the int `realtime` the intermission or finale began (QW-16.6).
    completed_time: i32,
    /// What the scoreboard keeps between frames (QW-16.7).
    board: Board,
    /// `upload_data` and `upload_pos`, the upload being sent, `None` for none (QW-18.6).
    upload: Option<upload::Upload>,
    /// The spectator camera, `cl_cam.c`'s statics (QW-19.1).
    cam: cam::Cam,
    /// `cls`'s download (QW-24.1).
    download: download::Download,
    /// The client's game directory and files (QW-24.6).
    gamedir: download::GameDir,
    /// `skin.c`'s cache and `allskins` (QW-25.1).
    skins: skin::Skins,
    /// `cls`'s demo being recorded or played (QW-26).
    demos: demo::Demos,
    /// The model of the server's list that could not be loaded, which disconnected the client
    /// (QW-14.2), until it next connects.
    missing_model: Option<String>,
    /// Its end of the connection, which outlasts a level.
    connection: Connection,
    /// The server's packets, as far back as one can be read against.
    packets: Packets,
    /// Where its own player and the others are thought to be.
    prediction: Prediction,
    /// What this frame drew beside the players.
    placed: Placed,
}

impl QuakeWorld {
    /// Adds the server's model `name` to the list when it is the next one, `index`
    /// (FTEBI-30.3).
    pub(in crate::client) fn name_model(&mut self, model: ModelIndex, name: &str) {
        if self.model_names.len().saturating_add(1) == model.get() {
            self.model_names.push(name.to_owned());
        }
    }

    /// The players and the entities of the packet last read (AGPLAY-2.6): each player of
    /// `cl.frames[cl.parsecount]` whose state that packet held, numbered from 1, and its packet
    /// entities.
    pub(in crate::client) fn sent_entities(&self) -> Vec<SentEntity> {
        let Some(frame) = self.frame(self.packets.parsecount) else {
            return Vec::new();
        };
        let players = (1..)
            .zip(&frame.playerstate)
            .filter(|(_, state)| {
                state.messagenum == self.packets.parsecount && state.modelindex != 0
            })
            .map(|(number, state)| SentEntity {
                number,
                origin: state.origin,
                model: ModelIndex::new(state.modelindex),
                frame: state.frame,
            });
        let entities = frame.packet_entities.iter().map(|state| SentEntity {
            number: state.number,
            origin: state.origin,
            model: ModelIndex::new(state.modelindex),
            frame: state.frame,
        });
        players.chain(entities).collect()
    }

    /// A client that has read nothing, for a map whose `checksum2` is `map_check`, with
    /// `qport` its `cls.qport` (QW-21.1).
    fn new(map_check: u32, qport: u16) -> Self {
        Self {
            map_check,
            qport,
            servercount: 0,
            playernum: PlayerNum::default(),
            role: Role::Player,
            sound_names: Vec::new(),
            model_names: Vec::new(),
            baselines: vec![Baseline::default(); QW_MAX_EDICTS],
            movemessages: 0,
            settings: QuakeWorldSettings::default(),
            players: vec![PlayerInfo::default(); MAX_CLIENTS],
            serverinfo: InfoString::new(MAX_SERVERINFO_STRING),
            punch: 0.0,
            completed_time: 0,
            board: Board::default(),
            upload: None,
            cam: cam::Cam::default(),
            download: download::Download::default(),
            gamedir: download::GameDir::default(),
            skins: skin::Skins::default(),
            demos: demo::Demos::default(),
            missing_model: None,
            connection: Connection::new(qport),
            packets: Packets::default(),
            prediction: Prediction::default(),
            placed: Placed::default(),
        }
    }

    /// `cl.simorg`, the predicted origin (QW-14.14).
    pub(super) const fn simorg(&self) -> Vec3 {
        self.prediction.simorg
    }

    /// `CL_ClearState`: `cl` cleared, the models' hulls with it, and what is not `cl`'s kept:
    /// the map's checksum, how far the signon is, the connection, its latency and clock
    /// (`cls`), the net timings, the move being made, the packets to send, what `pmove.c`'s
    /// globals hold, the settings, the upload, `cl_parse.c`'s own, the camera, `cl_cam.c`'s,
    /// `cls`'s out-of-band state, the download and the game directory, `skin.c`'s cache, the
    /// players' textures and the base skin.
    fn cleared(&mut self) -> Self {
        Self {
            connection: self.connection.clone(),
            prediction: Prediction {
                pmove: self.prediction.pmove,
                ..Prediction::default()
            },
            settings: self.settings,
            board: self.board.cleared(),
            upload: self.upload.take(),
            cam: self.cam,
            download: core::mem::take(&mut self.download),
            gamedir: self.gamedir.clone(),
            skins: core::mem::take(&mut self.skins),
            demos: core::mem::take(&mut self.demos),
            ..Self::new(self.map_check, self.qport)
        }
    }

    /// The map's `checksum2` it sends with `prespawn`.
    #[must_use]
    pub const fn map_check(&self) -> u32 {
        self.map_check
    }

    /// `cls.qport` (QW-21.1).
    #[must_use]
    pub const fn qport(&self) -> u16 {
        self.qport
    }

    /// The model of the server's list that could not be loaded, which disconnected it
    /// (QW-14.2), until it next connects.
    pub(crate) fn missing_model(&self) -> Option<&str> {
        self.missing_model.as_deref()
    }

    /// The client's state in the signon (QW-14.2).
    #[must_use]
    pub const fn stage(&self) -> Stage {
        self.connection.stage
    }

    /// Whether it plays or watches.
    #[must_use]
    pub const fn role(&self) -> Role {
        self.role
    }

    /// `cl.serverinfo`.
    #[must_use]
    pub fn serverinfo(&self) -> &[u8] {
        self.serverinfo.as_bytes()
    }

    /// `cl.simvel`.
    pub(super) const fn predicted_velocity(&self) -> Vec3 {
        self.prediction.simvel
    }

    /// `cl.playernum`, its slot on the server.
    #[must_use]
    pub const fn playernum(&self) -> PlayerNum {
        self.playernum
    }

    /// `cls.netchan.outgoing_sequence - cls.netchan.incoming_acknowledged`, the sequences
    /// sent the server has not answered (VIEW-7.4).
    pub(in crate::client) const fn unacknowledged(&self) -> u32 {
        self.connection
            .netchan
            .outgoing()
            .wrapping_sub(self.connection.netchan.acknowledged())
    }

    /// The frame of sequence `sequence`, `cl.frames[sequence & UPDATE_MASK]`.
    fn frame(&self, sequence: u32) -> Option<&Frame> {
        self.packets.frames.get(frame_index(sequence))
    }

    /// The frame of sequence `sequence`, to write.
    fn frame_mut(&mut self, sequence: u32) -> Option<&mut Frame> {
        self.packets.frames.get_mut(frame_index(sequence))
    }
}

/// `UPDATE_BACKUP-1`: a frame this many sequences old, or older, is not used.
const UPDATE_BACKUP_LIMIT: u32 = 63;

/// `later - earlier >= UPDATE_BACKUP-1`: `earlier`'s frame is too old to use. id's sequences
/// are `int`s and the two may count different ends' packets, so `earlier` past `later` is a
/// negative difference, never too old.
fn too_old(later: u32, earlier: u32) -> bool {
    i64::from(later).saturating_sub(i64::from(earlier)) >= i64::from(UPDATE_BACKUP_LIMIT)
}

/// `sequence & UPDATE_MASK`, a frame's place.
fn frame_index(sequence: u32) -> usize {
    usize::try_from(sequence & UPDATE_MASK).unwrap_or(0)
}

/// What QuakeWorld's `V_CalcRefdef` builds the view from (VIEW-5.1): the predicted player,
/// `cl.simorg`, `cl.simangles` and `cl.simvel`, and the drift's `forwardmove` (VIEW-5.3).
#[derive(Clone, Copy, Debug)]
pub(super) struct SimulatedView {
    /// The own player's body and role, and the ground the last move left.
    pub(super) view: QuakeWorldView,
    /// `cl.simorg`.
    pub(super) origin: Vec3,
    /// `cl.simangles`, its roll zeroed.
    pub(super) angles: [f32; 3],
    /// `cl.simvel`.
    pub(super) velocity: Vec3,
    /// The last command sent's `forwardmove`.
    pub(super) forwardmove: f32,
}

impl Client {
    /// A QuakeWorld client (QW-14) that has read nothing, playing `game` on a map whose
    /// `checksum2` is `map_check`, with `qport` its `cls.qport` (QW-21.1): it is connected, and
    /// waits for the serverdata.
    #[must_use]
    pub fn quake_world(game: super::MissionPacks, map_check: u32, qport: u16) -> Self {
        let mut client = Self::new(game);
        client.state = GameState::QuakeWorld(Box::new(QuakeWorld::new(map_check, qport)));
        client
    }

    /// The `checksum2` of the map the server goes on to, which a QuakeWorld client kept over
    /// the level change sends with its next `prespawn` (QW-22.6): id's client reads it from
    /// the map it loads, `cl.worldmodel->checksum2`, and the host, which reads the map, gives
    /// it. Nothing for a client of Quake's protocol.
    pub fn set_map_check(&mut self, map_check: u32) {
        if let Some(qw) = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        } {
            qw.map_check = map_check;
        }
    }

    /// The client's QuakeWorld state, which a client reading QuakeWorld's messages has; `None`
    /// for another game's client, which is never given one.
    fn qw_mut(&mut self) -> Option<&mut QuakeWorld> {
        match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
    }

    /// [`Self::qw_mut`] for a reader of QuakeWorld's messages.
    ///
    /// # Errors
    ///
    /// [`ParseError::NotQuakeWorld`] for another game's client.
    fn qw_reading(&mut self) -> Result<&mut QuakeWorld, ParseError> {
        self.qw_mut().ok_or(ParseError::NotQuakeWorld)
    }

    /// Player `i`'s details: `if (i >= MAX_CLIENTS) Host_EndGame (...)`.
    fn player_mut(&mut self, i: i32) -> Result<&mut PlayerInfo, ParseError> {
        usize::try_from(i)
            .ok()
            .and_then(|i| self.qw_mut()?.players.get_mut(i))
            .ok_or(ParseError::Scoreboard(i))
    }

    /// Player `i`'s score, as the status bar draws it.
    fn score_quakeworld(&mut self, i: i32) -> Result<&mut Score, ParseError> {
        usize::try_from(i)
            .ok()
            .and_then(|i| self.level.scores.get_mut(i))
            .ok_or(ParseError::Scoreboard(i))
    }

    /// What QuakeWorld's `V_RenderView` reads (VIEW-5.1 to VIEW-5.3): the own player's body in
    /// the frame read last, `view_message`, whether it watches, the ground the last player
    /// move left, `cl.simangles` with its roll zeroed, "`cl.simangles[ROLL] = 0; // FIXME @@@`",
    /// and the last command sent's `forwardmove`, which the drift reads; the eye is `cl.simorg`,
    /// never the view entity, which has no model before a mod gives the player one.
    pub(super) fn quakeworld_view(&mut self) -> Option<SimulatedView> {
        let qw = match &mut self.state {
            GameState::QuakeWorld(state) => Some(&mut **state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }?;
        qw.prediction.simangles[2] = 0.0;
        // FTENET-9.7: FTE's servers may have the player see from where another entity is shown.
        let viewentity = self.level.viewentity;
        let other = self
            .entities
            .get(viewentity)
            .filter(|_| self.fteqw.is_some() && viewentity != qw.playernum.entity());
        let flags = qw
            .frame(qw.connection.netchan.incoming())
            .and_then(|f| f.playerstate.get(qw.playernum.index()))
            .map_or(0, |state| state.flags);
        let body = if flags & PF_GIB != 0 {
            Body::Gibbed
        } else if flags & PF_DEAD != 0 {
            Body::Dead
        } else {
            Body::Alive
        };
        let moved = match qw.prediction.pmove.onground() {
            Some(_) => Footing::OnGround,
            None => Footing::InAir,
        };
        let forwardmove = qw
            .frame(qw.connection.netchan.outgoing().wrapping_sub(1))
            .and_then(|f| f.cmd.moves.first().copied())
            .map_or(0.0, f32::from);
        let view = QuakeWorldView {
            body,
            role: qw.role,
            moved,
        };
        Some(SimulatedView {
            view,
            origin: other.map_or(qw.prediction.simorg, |entity| entity.origin),
            angles: qw.prediction.simangles,
            velocity: qw.prediction.simvel,
            forwardmove,
        })
    }

    /// The precache index of the server's model `name`, 0 when it has none (`cl_playerindex`
    /// and `cl_spikeindex` are -1 then, which draws nothing).
    fn model_index(&self, name: &str) -> usize {
        match &self.state {
            GameState::QuakeWorld(state) => Some(&**state),
            GameState::Quake | GameState::Hexen2(_) => None,
        }
        .and_then(|qw| qw.model_names.iter().position(|n| n == name))
        .map_or(0, |i| i.saturating_add(1))
    }
}

/// `topcolor`'s place in a score's colours byte, shirt high.
const COLOR_SHIFT: u32 = 4;
/// `MAX_SCOREBOARDNAME - 1`, the characters of a player's name the client keeps.
const SCOREBOARD_NAME: usize = 15;
