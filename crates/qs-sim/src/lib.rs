// SPDX-License-Identifier: GPL-3.0-or-later

//! The game's server: it loads a map, creates the map's entities, and runs the game frame by frame
//! as id's server does, for Quake, QuakeWorld and Hexen II. [`World`] is one level being played and
//! [`World::frame`] is one frame of it. `README.md` says where everything is and follows a frame
//! from start to end.

mod builtins;
mod clients;
pub mod collision;
mod console;
pub mod debug;
#[cfg(test)]
mod fixtures;
mod fteqw;
pub mod input;
pub mod keys;
mod messages;
mod monster_move;
mod offsets;
mod parms;
mod physics;
mod plain;
mod player;
mod pmove;
pub mod protocol;
pub mod quakeworld_client;
pub mod reading;
pub mod rerelease;
pub mod scenario;
mod server;
mod settings;
pub mod spawn;
mod user_commands;
mod world;

use qs_units::Vec3;

/// A point's extent: a trace with no mins or maxs (WORLD-4).
const POINT: Vec3 = Vec3::ZERO;
/// Half: an edict's centre is its origin plus half its mins and maxs (BUILTIN-12.3, WORLD-8.8).
const HALF: f32 = 0.5;

pub use clients::connection::NetAdr;
pub use clients::{
    ADDBOT_NO_ROOM, ClientId, LISTEN_SLOTS, MAX_LOCAL_PLAYERS, MAX_SCOREBOARD, MaxPlayers, SlotKind,
};
pub use console::{CommandLine, ConsoleName, command_words, next_line};
pub use fteqw::client_program;
pub use fteqw::consoles as fteqw_consoles;
pub use fteqw::keys as fteqw_keys;
pub use fteqw::network as fteqw_network;
pub use fteqw::{GameFolder as FteqwFolder, Start as FteqwGameStart};
pub use messages::{
    ClientMessages, DEFAULT_VIEWHEIGHT, GameKind, Message, NET_FAT_PVS_DISTANCE, NET_GAME_COOP,
    NET_GAME_DEATHMATCH, NET_MAX_DATAGRAM, NET_MAX_FORWARD, NET_MAX_MSGLEN, NET_PACKET_SLACK,
    NET_SIGNON_SIZE, NET_VERSION, Overflow, PacketSize, ServerCounts,
};
pub use offsets::{FieldOffset, GlobalOffset};
pub use physics::Sound;
pub use plain::plain_text;
pub use player::motion::{
    JUMP_SPEED, Motion, PLAYER_FEET, PLAYER_HALF_WIDTH, PLAYER_HEAD, STEP_HEIGHT,
};
pub use player::{CommandTimes, UserCmd, angle_vectors};
pub use protocol::NET_PROTOCOL_VERSION;
pub use qc_builtins::engine_state::EngineProfile;
pub use qc_builtins::hexen2_strings;
pub use qc_builtins::localization;
pub use qc_edict::EdictNumber;
pub use server::{ModelFiles, Server};
pub use spawn::{ParseRules, c_atof};
pub use user_commands::{Words, atoi, tokenize};
pub use world::{
    Arrival, BOT_NAMES, BarCommand, Body, BotChange, CLIENT_EDICT, Callback, Change, ChangeKind,
    Cheats, ClientCommand, EdictChange, EditError, Entity, EvalError, FIRE_MAX_SECONDS,
    FIRE_SECONDS, FileRefused, Files, FireBy, FireError, FireOptions, FireTrace, FteqwStart,
    GameBody, GamestateScope, Hexen2Body, Hexen2Save, HostCommand, HostState, Hub, KeyFocus,
    LineHit, LoadOptions, MapPlace, MemoryFiles, Migration, NamedValue, ObjectiveMasks, QcValue,
    RawState, Reason, RestartFrom, RestoreMode, Room, SAVEGAME_VERSION, SaveError, SaveGame,
    SaveStamp, SavedLevel, ServerFiles, Signon, Skill, SpawnParms, State, SwapError, Team,
    TraceEnd, TraceEvent, Tracking, World, WorldError, read_state,
};
