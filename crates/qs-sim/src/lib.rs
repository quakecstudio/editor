// SPDX-License-Identifier: GPL-3.0-or-later

//! The preview host's server simulation (P3-24): a map's entities spawned through the progs
//! (`spawn`, id's `ED_LoadFromFile`, EDICT-8), and the world they live in.
//!
//! Implements `docs/spec/edicts.md` EDICT-4.1, EDICT-8 and EDICT-11.4.

mod builtins;
mod client;
mod clients;
pub mod collision;
mod console;
pub mod debug;
#[cfg(test)]
mod fixtures;
mod host_commands;
pub mod input;
pub mod keys;
mod messages;
mod motion;
mod movement;
mod offsets;
mod physics;
mod plain;
mod pmove;
pub mod protocol;
pub mod quakeworld_client;
pub mod rerelease;
pub mod scenario;
mod settings;
pub mod spawn;
mod world;

/// A point's extent: a trace with no mins or maxs (WORLD-4).
const POINT: [f32; 3] = [0.0; 3];
/// A vector of zeros: no velocity, or a vector not found.
const ZERO: [f32; 3] = [0.0; 3];
/// Half: an edict's centre is its origin plus half its mins and maxs (BUILTIN-12.3, WORLD-8.8).
const HALF: f32 = 0.5;

pub use builtins::{ModelFiles, SimBuiltins};
pub use client::UserCmd;
pub use clients::connection::NetAdr;
pub use clients::{
    ADDBOT_NO_ROOM, ClientId, LISTEN_SLOTS, MAX_LOCAL_PLAYERS, MAX_SCOREBOARD, MaxPlayers, SlotKind,
};
pub use console::{CommandLine, ConsoleName, next_line};
pub use host_commands::{Words, atoi, tokenize};
pub use messages::{
    ClientMessages, DEFAULT_VIEWHEIGHT, GameKind, Message, NET_FAT_PVS_DISTANCE, NET_GAME_COOP,
    NET_GAME_DEATHMATCH, NET_MAX_DATAGRAM, NET_MAX_FORWARD, NET_MAX_MSGLEN, NET_PACKET_SLACK,
    NET_SIGNON_SIZE, NET_VERSION, Overflow, PacketSize, ServerCounts,
};
pub use motion::{JUMP_SPEED, Motion, PLAYER_FEET, PLAYER_HALF_WIDTH, PLAYER_HEAD, STEP_HEIGHT};
pub use offsets::{FieldOffset, GlobalOffset};
pub use physics::Sound;
pub use plain::plain_text;
pub use protocol::NET_PROTOCOL_VERSION;
pub use qc_builtins::hexen2_strings;
pub use qc_builtins::localization;
pub use qc_builtins::mock::EngineProfile;
pub use qc_edict::EdictNumber;
pub use spawn::ParseRules;
pub use world::{
    Arrival, BOT_NAMES, BarCommand, Body, BotChange, BotSkill, CLIENT_EDICT, Callback, Change,
    ChangeKind, Cheats, ClientCommand, EdictChange, EditError, Entity, EvalError, FIRE_MAX_SECONDS,
    FIRE_SECONDS, FileRefused, Files, FireBy, FireError, FireOptions, FireTrace, GameBody,
    GamestateScope, Hexen2Body, Hexen2Save, HostCommand, HostState, Hub, KeyFocus, LineHit,
    LoadOptions, MapPlace, MemoryFiles, Migration, NamedValue, ObjectiveMasks, QcValue, RawState,
    Reason, RestartFrom, RestoreMode, Room, SAVEGAME_VERSION, SaveError, SaveGame, SaveStamp,
    SavedLevel, ServerFiles, Signon, SpawnParms, State, SwapError, Team, TraceEnd, TraceEvent,
    Tracking, World, WorldError, command_words, read_state,
};
