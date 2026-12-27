// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2007-2008 Kristian Duske
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_SpawnServer, SV_SaveSpawnparms
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/host_cmd.c, Host_Changelevel_f
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/cmd.c, Cbuf_Execute
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/pr_edict.c, ED_Alloc, ED_Free, ED_FindField, ED_FindFunction
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/host.c, Host_Init, Host_ServerFrame
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/sv_main.c, SV_Init, SV_SpawnServer
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/cl_main.c, CL_SignonReply
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_SaveSpawnparms, SV_SpawnServer
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/cl_main.c, CL_SignonReply
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/host_cmd.c, Host_Spawn_f

//! A map's world: the progs' VM with a map's entities spawned in it, as `SV_SpawnServer` spawns
//! them (EDICT-4.1, EDICT-8, EDICT-11.4), and what each entity in use shows.
//!
//! The builtins are `qc-builtins`' mock engine for now, which keeps the state a spawn function
//! sets (the model list, `setmodel`'s `modelindex`) without the engine's physics: the server
//! frames that drop monsters to the floor and run their thinks are the rest of P3-24.

use qc_builtins::MockEngine;
use qc_builtins::info::{InfoString, InfoTable};
use qc_builtins::math::q_atof;
use qc_builtins::mock::{Cvars, EngineProfile, LevelState, Rng, SetString};
use qc_edict::system::SystemDefs;
use qc_edict::{Allocation, EdictNumber};
use qc_progs::{Definitions, Game, Progs};
use qc_types::{DefType, Etype, Slot};
use qc_vm::convert::{double_to_float, float_to_int};
use qc_vm::{Machine, NoObserver, Observer, RunError, ServerState};
use qs_bsp::Bsp;
use qs_units::Vec3;
use qs_vfs::GameEdition;
use std::collections::{BTreeMap, BTreeSet};

use self::quakeworld::{KeptClients, Reconnect};
use crate::builtins::{self, ModelFiles, SimBuiltins, SimCall};
use crate::client::{UserCmd, move_angle};
use crate::clients::{
    ClientId, ConnectParms, Driver, Lifecycle, MaxPlayers, NUM_SPAWN_PARMS, SlotKind,
};
use crate::console::{CommandLine, ConsoleKind};
use crate::debug::Debugger;
use crate::host_commands::{COLOR_MASK, COLOR_SHIFT, ClientStage, KickBy, SignonCommand, Words};
use crate::input::Button;
use crate::messages::{
    ClientMessages, GameKind, Listeners, ProgsCrc, ServerCounts, ServerMessages,
};
use crate::offsets::{FieldOffset, GlobalOffset};
use crate::physics::MoveType;
use crate::physics::Sound;
use crate::physics::quakeworld::{ModelChecks, QuakeWorldServer};
use crate::protocol::{EntAlpha, Protocol, ProtocolVersion};
use crate::rerelease::BuiltinTable;
use crate::settings::{
    ARCHIVED, HEXEN2_ARCHIVED, MAX_EDICTS, QUAKEWORLD_ARCHIVED, QUAKEWORLD_SERVERINFO,
    QUAKEWORLD_VERSION, registered_settings, server_settings,
};
use qc_builtins::hexen2_strings::HostStrings;
use qc_builtins::localization::Localization;
use qs_bytes::crc::crc_block;

use crate::spawn::{
    self, Deathmatch, EdictPlace, FieldDef, Hexen2Play, Inhibit, LoadError, MusicKey, ParseRules,
    Parser, PlayerClass, SpawnError, SpawnHost, Token, ftoi,
};

/// `info_mask2 = 0x80000000` for a new deathmatch, `Host_Map_f` (H2-13.14).
const H2_DEATHMATCH_OBJECTIVES: u32 = 0x8000_0000;

/// `MAP_START_TIME` (EDICT-8.1): the server's clock while the map's entities spawn.
const MAP_START_TIME: f64 = 1.0;
/// `SOLID_BSP` (EDICT-10.3): the world is solid.
pub(crate) const SOLID_BSP: f32 = 4.0;
/// The first client's edict, the host's own player (EDICT-5.1).
pub const CLIENT_EDICT: usize = ClientId::FIRST.edict();
/// The first client's edict, as the world's own code names it.
const CLIENT: usize = CLIENT_EDICT;
/// The random source's first state (MOVE-6.1).
const RANDOM_SEED: u32 = 1;
/// `EDICT_SETTLE_FRAMETIME`: the two frames the server runs before play (EDICT-8.9).
const SETTLE_FRAMETIME: f64 = 0.1;

/// Why a world could not be made.
#[derive(Debug)]
pub enum WorldError {
    /// The progs cannot back an edict store.
    Progs(String),
    /// Spawning the map's entities failed (EDICT-8).
    Spawn(LoadError),
    /// A server frame failed (PHYS-1).
    Frame(RunError),
    /// QuakeWorld's server found no such model to check, which crashes id's (QW-13.8).
    MissingModel(&'static str),
    /// Hexen II's level states could not be written to or read from the hub (H2-16.7).
    Hub(SaveError),
}

impl core::fmt::Display for WorldError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Progs(message) => write!(f, "the progs cannot run: {message}"),
            Self::Spawn(LoadError::Spawn(error)) => write!(f, "spawning failed: {error}"),
            Self::Spawn(LoadError::Run(error)) => {
                write!(f, "a spawn function failed: {}", error.message())
            }
            Self::Frame(error) => write!(f, "a server frame failed: {}", error.message()),
            Self::MissingModel(name) => {
                write!(f, "QuakeWorld's server cannot start without {name}")
            }
            Self::Hub(error) => write!(f, "{error}"),
        }
    }
}

impl core::error::Error for WorldError {}

/// What an entity in use shows: its model and where and how it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Entity {
    /// The edict's number.
    pub number: EdictNumber,
    /// The model `modelindex` names in the model list, `maps/<map>.bsp`, `*n` for a brush
    /// submodel, or a file such as `progs/soldier.mdl`.
    pub model: String,
    /// `origin`.
    pub origin: Vec3,
    /// `angles`: pitch, yaw and roll in degrees.
    pub angles: [f32; 3],
    /// `frame`.
    pub frame: f32,
    /// `skin`.
    pub skin: f32,
}

/// Where the client's keys go, as the server's frame reads it (PHYS-11.9): `key_dest` is
/// `key_game` or not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyFocus {
    /// To the game.
    #[default]
    Game,
    /// To the console or a menu.
    Elsewhere,
}

/// Whether the console or a menu holds a single-player game still this frame (PHYS-11.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConsoleHold {
    /// The game runs.
    Free,
    /// The keys go elsewhere in single player: no client thinks and no physics runs.
    Held,
}

/// The map's entities a prepared world spawns, with the deathmatch and skill they are chosen
/// at (EDICT-8.4, DIFF-3.5).
#[derive(Clone)]
struct PendingSpawn {
    /// The entity lump's text.
    entities: Vec<u8>,
    /// What the spawn frees by the settings (EDICT-8.4, QW-7.2).
    inhibit: Inhibit,
}

/// A map's world: the VM with its entities spawned, linked in the world's collision. A clone
/// is a snapshot the debugger replays a frame from (WORLD-9).
#[derive(Clone)]
pub struct World {
    machine: Machine,
    pub(crate) builtins: SimBuiltins,
    /// Where the client's keys go, which in single player pauses the game when not to it
    /// (PHYS-11.9).
    focus: KeyFocus,
    /// A host command the console asked for, waiting for the host (PHYS-13.6).
    pub(crate) pending_host: Option<HostCommand>,
    /// The client's commands the console met, in order, waiting for the host (CON-6.1).
    pub(crate) client_commands: Vec<ClientCommand>,
    /// The console's aliases, newest first (PHYS-13.12).
    pub(crate) aliases: Vec<(String, String)>,
    /// [`LoadOptions::command_line`].
    pub(crate) command_line: CommandLine,
    /// The search path the host gave, for `path` (PHYS-13.7).
    pub(crate) search_path: Vec<String>,
    /// [`LoadOptions::packed_files`].
    pub(crate) packed_files: BTreeSet<String>,
    /// The spawn parms the level the clients left kept, each used in place of
    /// `SetNewParms`' (PHYS-10.4).
    carried: Option<SpawnParms>,
    /// The map's name, `sv.name`.
    map: String,
    /// Hexen II's `sv.startspot` (H2-16.1): empty for none.
    startspot: String,
    /// What Hexen II keeps between the levels of a unit (H2-16.7).
    hub: hub::Hub,
    /// The clients' state each client is restored from as it enters (H2-16.7).
    arriving: Option<hub::Arriving>,
    /// The edict each of the map's entities became, for the editor's live edits (MAP-12).
    map_entities: map_entities::MapEntities,
    /// The map's entities waiting to spawn, from [`World::prepare`] until
    /// [`World::spawn_map`] (WORLD-9.7).
    pending_spawn: Option<PendingSpawn>,
    /// The entity text the map spawned from: the lump's, or the `.ent` file's (BSP-19.1).
    map_text: Vec<u8>,
    /// QuakeSpasm's `sv_protocol`, which the console's `sv_protocol` sets and the next map
    /// is written in (NET-6.11).
    pub(crate) protocol: ProtocolVersion,
    /// The bots that came and went, waiting for the host (BOT-1.5).
    bot_changes: Vec<bots::BotChange>,
    /// The local client whose console runs the buffer, the one `Cmd_ForwardToServer` sends
    /// to: the first, but while another local player's console runs (NET-7.12).
    pub(crate) console_client: ClientId,
    /// Whose console runs the buffer: the host's, or a local client's own (QW-15.7, BOT-1.8).
    pub(crate) console_kind: ConsoleKind,
    /// The userinfo each local QuakeWorld client keeps, `cls.userinfo`, which its console's
    /// settings set and it connects with (QW-15.9).
    pub(crate) local_userinfo: BTreeMap<ClientId, InfoString>,
    /// Each other local player's console: its buffer, which a `wait` leaves to the next frame,
    /// and the client's commands it met, waiting for the host (NET-7.12).
    pub(crate) local_consoles: BTreeMap<ClientId, LocalConsole>,
    /// Whether the clients the last level kept are told to sign on again once the level has
    /// spawned (QW-22.5).
    reconnect: Reconnect,
}

/// Another local player's console (NET-7.12), as each local client of id's engine is a host
/// with its own `Cbuf`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LocalConsole {
    /// The text waiting to run, `Cbuf`'s.
    pub(crate) buffer: Vec<u8>,
    /// The client's commands its lines met, oldest first.
    pub(crate) commands: Vec<ClientCommand>,
    /// The settings its lines set, by name, over the host's.
    pub(crate) settings: BTreeMap<String, String>,
    /// The aliases its lines made, newest first, over the host's.
    pub(crate) aliases: Vec<(String, String)>,
}

/// What the host gives a world besides its map and progs.
#[derive(Clone, Debug, Default)]
pub struct LoadOptions {
    /// The rerelease's localized strings, from `localization/loc_english.txt`; with none the
    /// builtins send their text as id's engine does (RRE-1.6).
    pub localization: Localization,
    /// Hexen II's `strings.txt`, which the host loads for each new map after the progs
    /// (H2-6.1); empty for the other games.
    pub host_strings: HostStrings,
    /// The builtin table, as [`crate::rerelease::patch_builtins`] chose it for the progs
    /// (RRE-4.2).
    pub builtins: BuiltinTable,
    /// What the level the player left carries into this one, `None` for a new game
    /// (PHYS-10.4).
    pub carried: Option<SpawnParms>,
    /// The install's edition, whose settings the progs read: `registered` (FS-4.5), and for
    /// Hexen II `oem` (H2-8.7).
    pub edition: GameEdition,
    /// What the last level's host had, kept for this one: `None` for a new game, where the
    /// random source starts at 1 and the settings at their defaults (MOVE-6.3, PHYS-12.3).
    pub host: Option<HostState>,
    /// The search path's elements as the engine names them, most important first, for the
    /// console's `path` (PHYS-13.7).
    pub search_path: Vec<String>,
    /// The state the random source starts at in a new game, a scenario's `seed` (SCN-1.3);
    /// `None` for MOVE-6.1's 1. A level carrying the last one's host state keeps its source.
    pub seed: Option<u32>,
    /// Settings given before the map loads, each a name and a value, such as `skill` and
    /// `deathmatch`, which choose the entities the load keeps (DIFF-3.2, EDICT-8.4).
    pub settings: Vec<(String, String)>,
    /// The protocol a new host starts with, QuakeSpasm's `-protocol` (NET-6.11); a level
    /// carrying the last one's host state keeps that one's `sv_protocol`.
    pub protocol: ProtocolVersion,
    /// Console text a new host runs before the map's settings are read, as QuakeSpasm's
    /// `Host_Init` runs `exec quake.rc` before the first map (INPUT-3.7); empty for none.
    pub startup: Vec<u8>,
    /// The host's command line, whose `+` commands `stuffcmds` runs (PHYS-13.13).
    pub command_line: CommandLine,
    /// The edicts (EDICT-1.10), precache lists (LIMIT-6.3) and light styles (LIMIT-6.4) the
    /// world has room for, to count a map past an engine's limits; `None`, the default, for
    /// what the game and the protocol it is played under give (NET-6.12).
    pub room: Option<Room>,
    /// The client slots, `svs.maxclients` (NET-7.1); one by default, single player.
    pub maxplayers: MaxPlayers,
    /// The game's files the search path finds first in a pack, lowercase, for which
    /// QuakeWorld's `COM_FOpenFile` sets `file_from_pak` and `download` refuses a map
    /// (QW-13.12); none by default.
    pub packed_files: BTreeSet<String>,
    /// The engine whose builtins and limits the progs runs under: id's by default, or
    /// vkQuake's, whose table reaches `spawnclient` (BUILTIN-18.1, BUILTIN-18.45).
    pub profile: EngineProfile,
    /// The host's base directory, `com_basedir`, under which QuakeWorld's `gamedir` names its
    /// game directory (QW-15.3); empty by default.
    pub basedir: String,
    /// The files QuakeWorld's server writes: a client's screenshot for `snap` (QW-18.2), and
    /// the console and frag logs (QW-20); kept in memory by default.
    pub files: Files,
    /// Whether QuakeWorld's server allows `god`, `give` and `noclip`, `-cheats` (QW-23.4);
    /// a level carrying the last one's host state keeps that one's.
    pub cheats: Cheats,
    /// The text of the `.ent` file QuakeSpasm's `Mod_LoadEntities` would find for the map,
    /// `<map>@<crc>.ent` or `<map>.ent` from a game directory of no lower priority than the
    /// map's (BSP-19.1, BSP-19.2), which Quake's server spawns in place of the entity lump while
    /// `external_ents` is set; `None` for no such file.
    pub external_entities: Option<Vec<u8>>,
    /// Hexen II's `sv.startspot`, the spot `changelevel <map> <spot>` names for the next
    /// level (H2-16.1); `None` for none, an empty string to the progs.
    pub startspot: Option<String>,
}

/// What QuakeWorld's `Host_Init` adds after its startup text (QW-15.11).
const WARNCMD_ON: &[u8] = b"\ncl_warncmd 1\n";

impl LoadOptions {
    /// The startup text a new QuakeWorld host runs around `startup`: `gamedir` with the game
    /// directory its command line names first, so a `wait` in the startup text cannot hold it
    /// past the first level's spawn and a configuration's own `gamedir` still follows it
    /// (QW-15.8, QW-15.3); then `startup`; then `Host_Init`'s
    /// "`Cbuf_AddText ("cl_warncmd 1\n");`", so the console warns of what it cannot run from
    /// then on (QW-15.11).
    #[must_use]
    pub fn quake_world_startup(gamedir: Option<&str>, startup: &[u8]) -> Vec<u8> {
        let mut text = gamedir.map_or_default(|dir| format!("gamedir \"{dir}\"\n").into_bytes());
        text.extend_from_slice(startup);
        text.extend_from_slice(WARNCMD_ON);
        text
    }
}

/// What a world has room for (EDICT-1.10, LIMIT-6.3, LIMIT-6.4). The default is id's: 600
/// edicts, the profile's precache lists and 64 light styles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Room {
    /// The edict array's size.
    pub edicts: qc_edict::EdictCapacity,
    /// The precache lists' entries; `None` for the profile's.
    pub precaches: Option<qc_builtins::PrecacheRoom>,
    /// The light style array's entries (LIMIT-6.4); `None` for id's 64.
    pub light_styles: Option<usize>,
}

/// What lives in id's engine for the whole process, not one level: the C library's random
/// state and the settings (MOVE-6.3, PHYS-12.3). [`World::host_state`] takes it from one level
/// for the next.
#[derive(Clone, Debug, PartialEq)]
pub struct HostState {
    rng: Rng,
    cvars: Cvars,
    /// The console's text not yet run and its aliases (PHYS-13.6).
    buffer: Vec<u8>,
    aliases: Vec<(String, String)>,
    /// The other local players' consoles (NET-7.12).
    local_consoles: BTreeMap<ClientId, LocalConsole>,
    /// `sv_protocol` (NET-6.11).
    protocol: ProtocolVersion,
    /// QuakeWorld's server clocks and `svs.spawncount` (QW-7.1).
    quakeworld: QuakeWorldServer,
    /// Hexen II's levels and clients kept between the levels of a unit (H2-16.7).
    hub: hub::Hub,
    /// Hexen II's `info_mask` and `info_mask2`, host globals a level change keeps; `None`
    /// for a new game, whose `Host_Map_f` sets them (H2-13.14, H2-16.8).
    objectives: Option<[u32; 2]>,
}

impl HostState {
    /// The game directory QuakeWorld's `gamedir` last added, which the next level's search path
    /// has after `id1` and `qw`; `None` for QuakeWorld's own (QW-15.2).
    #[must_use]
    pub fn quake_world_gamedir(&self) -> Option<&str> {
        self.quakeworld.gamedir.added()
    }
}

/// The stages of a client's entry, `CL_SignonReply`'s answers and the server's commands for
/// them (PHYS-10.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signon {
    /// `SV_ConnectClient`: the client's slot taken and its spawn parms chosen.
    Connect,
    /// `prespawn`, `Host_PreSpawn_f`: the map's signon data sent.
    Prespawn,
    /// `spawn`, `Host_Spawn_f`: the player's edict made.
    Spawn,
    /// `begin`, `Host_Begin_f`: the player moves from the next frame.
    Begin,
}

/// A command the progs leave for the host with `localcmd` or `changelevel`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostCommand {
    /// `changelevel <map>`: the next level (PHYS-10.4); in Hexen II `changelevel <map>
    /// [<spot>]`, a new unit, with the start spot it names (H2-16.6).
    Changelevel {
        /// The next level's map.
        map: String,
        /// Hexen II's start spot; `None` for none.
        spot: Option<String>,
    },
    /// Hexen II's `changelevel2 <map> [<spot>]`: a level of the same unit, whose state is
    /// kept (H2-16.6).
    Changelevel2 {
        /// The next level's map.
        map: String,
        /// The start spot; `None` for none.
        spot: Option<String>,
    },
    /// `restart`: this level again, as single player's `respawn` asks (PHYS-10.6); Hexen II's
    /// `restart restore` from the level's kept state (H2-16.6).
    Restart(RestartFrom),
    /// `map <map>`: a new game on the map, carrying nothing (PHYS-13.6).
    Map(String),
    /// `save <name>`: the game saved as `<name>.sav` (PHYS-10.5, PHYS-13.6).
    Save(String),
    /// `load <name>`: the game in `<name>.sav` loaded (PHYS-10.5, PHYS-13.6).
    Load(String),
    /// `quit`: the host stops.
    Quit,
}

impl core::fmt::Display for HostCommand {
    /// The command as the console reads it.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Changelevel { map, spot } => write_level(f, "changelevel", map, spot.as_deref()),
            Self::Changelevel2 { map, spot } => {
                write_level(f, "changelevel2", map, spot.as_deref())
            }
            Self::Restart(RestartFrom::Map) => f.write_str("restart"),
            Self::Restart(RestartFrom::Saved) => f.write_str("restart restore"),
            Self::Map(map) => write!(f, "map {map}"),
            Self::Save(name) => write!(f, "save {name}"),
            Self::Load(name) => write!(f, "load {name}"),
            Self::Quit => f.write_str("quit"),
        }
    }
}

/// What `restart` starts the level from (PHYS-10.6, H2-16.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestartFrom {
    /// The map, spawned again.
    Map,
    /// Hexen II's `restart restore`: the level's kept state, `LoadGamestate (mapname,
    /// startspot, 3)`, or the map when there is none.
    Saved,
}

/// A level command as the console reads it: its name, the map and a start spot if any.
fn write_level(
    f: &mut core::fmt::Formatter<'_>,
    command: &str,
    map: &str,
    spot: Option<&str>,
) -> core::fmt::Result {
    write!(f, "{command} {map}")?;
    match spot {
        Some(spot) => write!(f, " {spot}"),
        None => Ok(()),
    }
}

/// A command the client runs, not the server: id's `console.c` and `menu.c` register them
/// with the client's console (CON-6.1). The console hands them to the host in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientCommand {
    /// `toggleconsole`, `Con_ToggleConsole_f`.
    ToggleConsole,
    /// `clear`, `Con_Clear_f`.
    Clear,
    /// `togglemenu`, `M_ToggleMenu_f`.
    ToggleMenu,
    /// `menu_main`, `M_Menu_Main_f`.
    MenuMain,
    /// `menu_singleplayer`, `M_Menu_SinglePlayer_f`.
    MenuSinglePlayer,
    /// `menu_load`, `M_Menu_Load_f`.
    MenuLoad,
    /// `menu_save`, `M_Menu_Save_f`.
    MenuSave,
    /// `menu_options`, `M_Menu_Options_f`.
    MenuOptions,
    /// `help`, `M_Menu_Help_f`.
    Help,
    /// `menu_quit`, `M_Menu_Quit_f`.
    MenuQuit,
    /// `menu_keys`, `M_Menu_Keys_f`.
    MenuKeys,
    /// Hexen II's `menu_class`, `M_Menu_Class2_f` (H2-27.5).
    MenuClass,
    /// `disconnect`, `CL_Disconnect_f`: the client disconnected and the server shut down
    /// (H2-27.15).
    Disconnect,
    /// `bind`, `Key_Bind_f`, with the command's words (INPUT-1.2).
    Bind(Vec<Vec<u8>>),
    /// `unbind`, `Key_Unbind_f`, with the command's words.
    Unbind(Vec<Vec<u8>>),
    /// `unbindall`, `Key_Unbindall_f`.
    UnbindAll,
    /// `impulse <n>`, `IN_Impulse`: `Q_atoi` of the word, as the byte the move sends.
    Impulse(u8),
    /// `+<button>`, `KeyDown`, with the key's number when a key sent it (INPUT-2.1).
    Press(Button, Option<i32>),
    /// `-<button>`, `KeyUp`, with the key's number when a key sent it.
    Release(Button, Option<i32>),
    /// `record <demoname> [<map> [cd track]]`, `CL_Record_f`, with the command's words
    /// (CLIENT-10.3).
    Record(Vec<Vec<u8>>),
    /// `stop`, `CL_Stop_f` (CLIENT-10.5).
    StopDemo,
    /// `playdemo <demoname>`, `CL_PlayDemo_f`, with the command's words (CLIENT-10.8).
    PlayDemo(Vec<Vec<u8>>),
    /// `timedemo <demoname>`, `CL_TimeDemo_f`, with the command's words (CLIENT-10.9).
    TimeDemo(Vec<Vec<u8>>),
    /// `startdemos <demoname>...`, `Host_Startdemos_f`, with the command's words
    /// (CLIENT-10.11).
    StartDemos(Vec<Vec<u8>>),
    /// `demos`, `Host_Demos_f` (CLIENT-10.12).
    DemoLoop,
    /// `stopdemo`, `Host_Stopdemo_f` (CLIENT-10.13).
    StopPlayback,
    /// `centerview`, `V_StartPitchDrift` (VIEW-2.1).
    CenterView,
    /// `bf`, `V_BonusFlash_f` (VIEW-4.2).
    BonusFlash,
    /// `v_cshift <r> <g> <b> <percent>`, `V_cshift_f`, with the command's words (VIEW-4.9).
    ColorShift(Vec<Vec<u8>>),
    /// `fog`, QuakeSpasm's `Fog_FogCommand_f`, with the command's words (REND-10.6).
    Fog(Vec<Vec<u8>>),
    /// `+showscores`, `Sbar_ShowScores` (HUD-1.1).
    ShowScores,
    /// `-showscores`, `Sbar_DontShowScores`.
    HideScores,
    /// QuakeWorld's `+showteamscores`, `Sbar_ShowTeamScores` (QW-16.8).
    ShowTeamScores,
    /// QuakeWorld's `-showteamscores`, `Sbar_DontShowTeamScores`.
    HideTeamScores,
    /// QuakeWorld's `snap`, `SCR_RSShot_f`: a picture of the screen uploaded to the server
    /// (QW-18.4).
    RemoteScreenshot,
    /// QuakeWorld's `nextul`, `CL_NextUpload` (QW-18.6).
    NextUpload,
    /// QuakeWorld's `stopul`, `CL_StopUpload` (QW-18.6).
    StopUpload,
    /// QuakeWorld's `skins`, `Skin_Skins_f` (QW-25.4).
    Skins,
    /// QuakeWorld's `allskins <name>`, `Skin_AllSkins_f`, with the command's words (QW-25.4).
    AllSkins(Vec<Vec<u8>>),
    /// QuakeWorld's `download <datafile>`, `CL_Download_f`, with the command's words
    /// (QW-24.5).
    Download(Vec<Vec<u8>>),
    /// QuakeWorld's `rerecord <demoname>`, `CL_ReRecord_f`, with the command's words (QW-26.4).
    ReRecord(Vec<Vec<u8>>),
    /// One of Hexen II's status bar commands, `Sbar_Init`'s (H2-23.8).
    Bar(BarCommand),
}

/// Hexen II's status bar commands, which `Sbar_Init` registers (H2-23.8), and the objectives
/// plaque's, which `CL_InitInput` does (H2-24.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarCommand {
    /// `+showinfo`, `ShowInfoDown_f`: the bar raised to its lower half.
    ShowInfo,
    /// `-showinfo`, `ShowInfoUp_f`.
    HideInfo,
    /// `+showdm`, `ShowDMDown_f`: the deathmatch or puzzle overlay.
    ShowDm,
    /// `-showdm`, `ShowDMUp_f`.
    HideDm,
    /// `invleft`, `InvLeft_f`.
    InvLeft,
    /// `invright`, `InvRight_f`.
    InvRight,
    /// `invuse`, `InvUse_f`.
    InvUse,
    /// `invdrop`, `InvDrop_f`.
    InvDrop,
    /// `invoff`, `InvOff_f`.
    InvOff,
    /// `toggle_dm`, `ToggleDM_f`.
    ToggleDm,
    /// `+infoplaque`, `IN_infoPlaqueDown`: the mission pack's objectives shown.
    ShowObjectives,
    /// `-infoplaque`, `IN_infoPlaqueUp`.
    HideObjectives,
}

impl ClientCommand {
    /// Every client command with its name, as the client registers it.
    pub const ALL: [(&'static str, Self); 16] = [
        ("toggleconsole", Self::ToggleConsole),
        ("clear", Self::Clear),
        ("togglemenu", Self::ToggleMenu),
        ("menu_main", Self::MenuMain),
        ("menu_singleplayer", Self::MenuSinglePlayer),
        ("menu_load", Self::MenuLoad),
        ("menu_save", Self::MenuSave),
        ("menu_options", Self::MenuOptions),
        ("help", Self::Help),
        ("menu_quit", Self::MenuQuit),
        ("menu_keys", Self::MenuKeys),
        ("disconnect", Self::Disconnect),
        ("centerview", Self::CenterView),
        ("bf", Self::BonusFlash),
        ("+showscores", Self::ShowScores),
        ("-showscores", Self::HideScores),
    ];

    /// The client commands Hexen II's `Sbar_Init` adds to Quake's, in its order (H2-23.8), and
    /// `M_Init`'s `menu_class` (H2-27.5).
    pub const HEXEN2: [(&'static str, Self); 13] = [
        ("+showinfo", Self::Bar(BarCommand::ShowInfo)),
        ("-showinfo", Self::Bar(BarCommand::HideInfo)),
        ("+showdm", Self::Bar(BarCommand::ShowDm)),
        ("-showdm", Self::Bar(BarCommand::HideDm)),
        ("invleft", Self::Bar(BarCommand::InvLeft)),
        ("invright", Self::Bar(BarCommand::InvRight)),
        ("invuse", Self::Bar(BarCommand::InvUse)),
        ("invdrop", Self::Bar(BarCommand::InvDrop)),
        ("invoff", Self::Bar(BarCommand::InvOff)),
        ("toggle_dm", Self::Bar(BarCommand::ToggleDm)),
        ("+infoplaque", Self::Bar(BarCommand::ShowObjectives)),
        ("-infoplaque", Self::Bar(BarCommand::HideObjectives)),
        ("menu_class", Self::MenuClass),
    ];

    /// The client commands QuakeWorld's `Sbar_Init`, `SCR_Init` and `CL_Init` add to Quake's
    /// (QW-16.8, QW-18.1, QW-25.4).
    pub const QUAKEWORLD: [(&'static str, Self); 6] = [
        ("+showteamscores", Self::ShowTeamScores),
        ("-showteamscores", Self::HideTeamScores),
        ("snap", Self::RemoteScreenshot),
        ("nextul", Self::NextUpload),
        ("stopul", Self::StopUpload),
        ("skins", Self::Skins),
    ];
}

/// What `SV_SaveSpawnparms` keeps across a level change: `serverflags`, "for cross level
/// information (sigils)", and each active client's `parm1` to `parm16` after
/// `SetChangeParms` (PHYS-10.4, NET-7.8).
#[derive(Clone, Debug, PartialEq)]
pub struct SpawnParms {
    serverflags: Slot,
    /// Each slot's parms, `None` for a slot that was not active.
    clients: Vec<Option<[Slot; NUM_SPAWN_PARMS]>>,
    /// What the game's server keeps beside the parms (QW-22.4).
    kept: KeptLevel,
}

/// What a server keeps over a level change besides the parms, by its game.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum KeptLevel {
    /// Quake's keeps nothing more (PHYS-10.4).
    Quake,
    /// QuakeWorld's keeps its clients (QW-22.4), until the next level takes them.
    QuakeWorld(Option<Box<KeptClients>>),
    /// Hexen II's keeps its levels apart from the parms (H2-16.7).
    Hexen2,
}

impl KeptLevel {
    /// QuakeWorld's kept clients, taken for the next level; nothing for another game's.
    pub(crate) fn take_quake_world(&mut self) -> Option<Box<KeptClients>> {
        match self {
            Self::QuakeWorld(kept) => kept.take(),
            Self::Quake | Self::Hexen2 => None,
        }
    }
}

impl From<Game> for KeptLevel {
    /// The game's kept state, before any level has kept clients.
    fn from(game: Game) -> Self {
        match game {
            Game::Quake => Self::Quake,
            Game::QuakeWorld => Self::QuakeWorld(None),
            Game::Hexen2 => Self::Hexen2,
        }
    }
}

impl SpawnParms {
    /// The first client's `parm1` to `parm16` as floats, as the progs reads them; zeros when
    /// it was not active.
    #[must_use]
    pub fn parms(&self) -> [f32; NUM_SPAWN_PARMS] {
        self.client_parms(ClientId::FIRST)
            .unwrap_or([0.0; NUM_SPAWN_PARMS])
    }

    /// Client `id`'s `parm1` to `parm16` as floats, `None` when it was not active.
    #[must_use]
    pub fn client_parms(&self, id: ClientId) -> Option<[f32; NUM_SPAWN_PARMS]> {
        self.slots(id).map(|parms| parms.map(Slot::as_f32))
    }

    /// Client `id`'s parms as the progs keeps them.
    fn slots(&self, id: ClientId) -> Option<[Slot; NUM_SPAWN_PARMS]> {
        self.clients.get(id.slot()).copied().flatten()
    }

    /// `serverflags` as a float.
    #[must_use]
    pub fn serverflags(&self) -> f32 {
        self.serverflags.as_f32()
    }
}

/// QW-9.4: the serverinfo settings of `server`, QuakeWorld's, created first, in
/// `SV_InitLocal`'s order, each into `svs.info`; then the version, `*version`.
fn register_serverinfo(cvars: &mut Cvars, server: &[(&str, &str)]) {
    for name in QUAKEWORLD_SERVERINFO {
        let value = server
            .iter()
            .find(|(setting, _)| *setting == name)
            .map_or("", |&(_, value)| value);
        cvars.create_server_info(name, value);
    }
    let high = cvars.high_chars();
    let _refused = cvars.info_mut().set_value_for_star_key(
        InfoTable::Server,
        b"*version",
        QUAKEWORLD_VERSION.as_bytes(),
        high,
    );
}

impl World {
    /// The world of the map `map`, read from `bsp`, with the entities of its entity lump
    /// spawned through `progs`, as `SV_SpawnServer` makes it for single player: the world's
    /// fields, then the globals, then the entities (EDICT-4.1, EDICT-11.4, EDICT-8). The
    /// builtins link each entity in the world's collision (WORLD-8); `files` reads the other
    /// models the progs precaches, and `options` holds what the host loaded before the map.
    /// It is [`World::prepare`] then [`World::spawn_map`].
    ///
    /// # Errors
    ///
    /// [`WorldError::Progs`] when the progs cannot back an edict store, and
    /// [`WorldError::Spawn`] when spawning fails.
    pub fn load(
        progs: &Progs<'_>,
        map: &str,
        bsp: &Bsp<'_>,
        files: ModelFiles,
        options: LoadOptions,
    ) -> Result<Self, WorldError> {
        let mut world = Self::prepare(progs, map, bsp, files, options)?;
        world.spawn_map(progs)?;
        Ok(world)
    }

    /// The world of the map `map` before its entities spawn: the world's fields and the
    /// globals (EDICT-4.1, EDICT-11.4), the entities kept for [`World::spawn_map`]. A host
    /// keeps a clone of it to go on from a stop in the spawning (WORLD-9.7).
    ///
    /// # Errors
    ///
    /// [`WorldError::Progs`] when the progs cannot back an edict store.
    #[expect(
        clippy::too_many_lines,
        reason = "one load, in the order the engine's server spawn takes it, reads best whole"
    )]
    pub fn prepare(
        progs: &Progs<'_>,
        map: &str,
        bsp: &Bsp<'_>,
        files: ModelFiles,
        options: LoadOptions,
    ) -> Result<Self, WorldError> {
        let maxplayers = options.maxplayers;
        let machine =
            Machine::new(progs, maxplayers.get()).map_err(|e| WorldError::Progs(e.to_string()))?;
        let game = machine.edicts().layout().game();
        let submodels = bsp.models.len().saturating_sub(1);
        // MOVE-6.1: the random source starts at state 1, or at a scenario's seed (SCN-1.3).
        let seed = options.seed.unwrap_or(RANDOM_SEED);
        let mut engine = MockEngine::new(map, submodels, seed);
        let aliases = options.host.as_ref().map_or_default(|h| h.aliases.clone());
        let local_consoles = options
            .host
            .as_ref()
            .map_or_default(|h| h.local_consoles.clone());
        // H2-16.7: the hub's levels and clients stay in the user directory between levels.
        let hub = options.host.as_ref().map_or_default(|h| h.hub.clone());
        let objectives = options.host.as_ref().and_then(|h| h.objectives);
        let quakeworld = match &options.host {
            Some(host) => QuakeWorldServer {
                files: options.files,
                ..host.quakeworld.clone()
            },
            // QW-23.4: `if (COM_CheckParm ("-cheats")) sv_allow_cheats = true;`.
            None => QuakeWorldServer {
                files: options.files,
                cheats: options.cheats,
                ..QuakeWorldServer::default()
            },
        };
        // NET-6.11: `-protocol` when the host starts; a later level keeps the console's.
        let protocol = options
            .host
            .as_ref()
            .map_or(options.protocol, |h| h.protocol);
        match options.host {
            // MOVE-6.3, PHYS-12.3: the last level's random state and settings go on.
            Some(host) => {
                engine.rng = host.rng;
                engine.cvars = host.cvars;
                engine.command_buffer = host.buffer;
            }
            // PHYS-12.1: the server's and the host's settings, with id's defaults; QW-7.6:
            // QuakeWorld's server's instead of Quake's.
            None => {
                engine.cvars = Cvars::of(game);
                match game {
                    Game::QuakeWorld => {
                        register_serverinfo(&mut engine.cvars, server_settings(game));
                        // QW-23.4: `Info_SetValueForStarKey (svs.info, "*cheats", "ON",
                        // MAX_SERVERINFO_STRING);`.
                        if options.cheats == Cheats::Allowed {
                            let high = engine.cvars.high_chars();
                            let _refused = engine.cvars.info_mut().set_value_for_star_key(
                                InfoTable::Server,
                                b"*cheats",
                                b"ON",
                                high,
                            );
                        }
                        // QW-9.4: each set looks the key up in one of the info buffers.
                        engine.sync_info_buffers();
                    }
                    Game::Quake | Game::Hexen2 => {}
                }
                for (name, value) in registered_settings(game) {
                    engine.cvars.create(name, value);
                }
            }
        }
        engine.clock = MAP_START_TIME;
        engine.server_active = false;
        engine.clients_active = vec![false; maxplayers.get()];
        engine.profile = options.profile;
        // RRE-1.6: QuakeSpasm loads the file when the host starts, before any map spawns.
        engine.localization = options.localization;
        // H2-6.1: `Host_LoadStrings ();` after the progs, for each new map.
        engine.host_strings = options.host_strings;
        // FS-4.5: `registered`, 0 until `COM_CheckRegistered` finds the full game. H2-8.7:
        // Hexen II's `registered` and `oem`, registered at 0 (H2-2.5), which `FS_Init` sets.
        for (name, value) in options.edition.settings() {
            if !engine.cvars.set(name, value) {
                engine.cvars.create(name, value);
            }
        }
        let model_checks = match game {
            Game::Quake | Game::Hexen2 => ModelChecks::default(),
            Game::QuakeWorld => ModelChecks::read(&files)?,
        };
        let crc = ProgsCrc {
            header: progs.header().crc,
            file: crc_block(progs.bytes()),
        };
        let messages = ServerMessages::new(bsp, crc, maxplayers, game);
        // QW-22.4: QuakeWorld's clients go on in their slots; the parms stay for `restart`.
        let mut carried = options.carried;
        let kept = carried
            .as_mut()
            .and_then(|parms| parms.kept.take_quake_world());
        let mut world = Self {
            machine,
            builtins: SimBuiltins::new(engine, map, bsp, files, options.builtins, messages),
            focus: KeyFocus::Game,
            pending_host: None,
            bot_changes: Vec::new(),
            console_client: ClientId::FIRST,
            console_kind: ConsoleKind::Host,
            local_userinfo: BTreeMap::new(),
            local_consoles,
            client_commands: Vec::new(),
            aliases,
            command_line: options.command_line,
            search_path: options.search_path,
            packed_files: options.packed_files,
            carried,
            map: map.to_owned(),
            startspot: options.startspot.unwrap_or_default(),
            hub,
            arriving: None,
            map_entities: map_entities::MapEntities::default(),
            pending_spawn: None,
            // Set below, from the settings, before the world is returned.
            map_text: Vec::new(),
            protocol,
            reconnect: Reconnect::NotDue,
        };
        // QW-15.2: the last level's game directory, under the host's base directory, which the
        // startup text's `gamedir` may change.
        world.builtins.quakeworld.gamedir = quakeworld.gamedir.clone().under(options.basedir);
        // INPUT-3.7: the startup text goes before the buffer's rest and runs before the map's
        // settings are read, as `Host_Init`'s `Cbuf_InsertText ("exec quake.rc\n")` does.
        if !options.startup.is_empty() {
            let engine = world.builtins.mock.engine_mut();
            let rest = core::mem::replace(&mut engine.command_buffer, options.startup);
            engine.command_buffer.push(b'\n');
            engine.command_buffer.extend_from_slice(&rest);
            world.execute_console(progs);
            // INPUT-3.7: the map being loaded is `stuffcmds`' `+map`, which comes after the
            // text, so a level command in it is passed over; `quit` still waits for the host.
            while world
                .pending_host
                .take_if(|command| *command != HostCommand::Quit)
                .is_some()
            {
                world.execute_console(progs);
            }
        }
        let engine = world.builtins.mock.engine_mut();
        for (name, value) in &options.settings {
            engine.cvars.create(name, value);
            engine.cvars.set(name, value);
        }
        let setting = |name: &str| engine.cvars.value(name).unwrap_or(0.0);
        let (inhibit, deathmatch, coop) = match game {
            // H2-13.8: Hexen II reads `coop.integer` and `skill.integer`, sets the skill with
            // `Cvar_SetValue`, and inhibits by the game played and the local client's class.
            Game::Hexen2 => {
                let coop = setting("coop");
                let deathmatch = setting("deathmatch");
                let skill = spawn::hexen2_skill(setting("skill"));
                let class = PlayerClass::new(ftoi(setting("_cl_playerclass")));
                let deathmatch = if ftoi(coop) == 0 {
                    deathmatch
                } else {
                    engine.cvars.set("deathmatch", "0");
                    0.0
                };
                engine.cvars.set("skill", &skill.to_string());
                // H2-13.14: `Host_Map_f`'s objectives, the deathmatch's own in the second.
                let second = if ftoi(coop) == 0 && ftoi(deathmatch) != 0 {
                    H2_DEATHMATCH_OBJECTIVES
                } else {
                    0
                };
                // H2-16.8: a level after the first keeps the host's `info_mask`s.
                engine
                    .objectives
                    .set_masks(objectives.unwrap_or([0, second]));
                let play = if ftoi(deathmatch) != 0 {
                    Hexen2Play::Deathmatch
                } else if ftoi(coop) != 0 {
                    Hexen2Play::Coop
                } else {
                    Hexen2Play::Single(class)
                };
                // `if (coop.integer) *sv_globals.coop = coop.value; else
                // *sv_globals.deathmatch = deathmatch.value;`: the other stays 0.
                let (deathmatch, coop) = if ftoi(coop) == 0 {
                    (deathmatch, 0.0)
                } else {
                    (0.0, coop)
                };
                (Inhibit::Hexen2 { play, skill }, deathmatch, coop)
            }
            // DIFF-3.2: deathmatch is 0 under coop; the skill is `(int)(skill + 0.5)` clamped.
            Game::Quake => {
                let coop = setting("coop");
                let deathmatch = if coop == 0.0 {
                    setting("deathmatch")
                } else {
                    0.0
                };
                let skill = spawn::clamp_skill(setting("skill"));
                engine.cvars.set("skill", &skill.to_string());
                if coop != 0.0 {
                    engine.cvars.set("deathmatch", "0");
                }
                let deathmatch_on = Deathmatch::from_setting(deathmatch);
                let inhibit = Inhibit::Quake {
                    deathmatch: deathmatch_on,
                    skill,
                };
                (inhibit, deathmatch, coop)
            }
            // QW-7.1: QuakeWorld's server has no skill or coop and sets no such globals.
            Game::QuakeWorld => (Inhibit::QuakeWorld, 0.0, 0.0),
        };
        // NET-6.11: `SV_SpawnServer`'s `sv.protocol = sv_protocol;`; H2-13.1: a Hexen II
        // server speaks only its own.
        let protocol = match world.game() {
            Game::Hexen2 => Protocol::HEXEN2,
            Game::Quake | Game::QuakeWorld => Protocol::new(world.protocol, Protocol::RMQ.flags()),
        };
        world.builtins.messages.set_protocol(protocol);
        // EDICT-1.10, LIMIT-6.3: nothing has been spawned or precached yet.
        let room = options.room.unwrap_or_else(|| world.engine_room());
        world.machine.edicts_mut().grow(room.edicts);
        let engine = world.builtins.mock.engine_mut();
        engine.precache_room = room.precaches;
        if let Some(styles) = room.light_styles {
            engine.set_lightstyle_room(styles);
        }
        // H2-13.6: whether the Demoness may be chosen.
        world.builtins.messages.hexen2.mission_pack = options.edition.mission_pack();
        // BSP-19.1: QuakeSpasm's `Mod_LoadEntities` takes the `.ent` file's text, read as the
        // C string `ED_LoadFromFile` parses, while `external_ents` is set; QuakeWorld's server
        // reads the lump alone.
        let external = world
            .builtins
            .mock
            .engine_mut()
            .cvars
            .value("external_ents")
            .unwrap_or(0.0);
        let entities = match (game, options.external_entities.as_deref()) {
            (Game::Quake, Some(text)) if external != 0.0 => {
                text.split(|&byte| byte == 0).next().unwrap_or_default()
            }
            (Game::Quake | Game::QuakeWorld | Game::Hexen2, _) => bsp.entities(),
        };
        world.map_text = entities.to_vec();
        // EDICT-4.1: the world's fields.
        let model = world.make_string(format!("maps/{map}.bsp").into_bytes());
        // QW-4.2: `ent->v.model = PR_SetString(sv.worldmodel->name);`, then `mapname`'s.
        let strings = &mut world.builtins.mock.engine_mut().strings;
        strings.pr_set_string(SetString::WorldModel);
        strings.pr_set_string(SetString::MapName);
        world.set_system_field(0, "model", Slot::from_i32(model));
        world.set_system_field(0, "modelindex", Slot::from_f32(1.0));
        world.set_system_field(0, "solid", Slot::from_f32(SOLID_BSP));
        world.set_system_field(0, "movetype", Slot::from_f32(MoveType::Push.to_float()));
        // EDICT-11.4: the globals.
        let mapname = world.make_string(map.as_bytes().to_vec());
        world.set_global("mapname", Slot::from_i32(mapname));
        // PHYS-10.4: `pr_global_struct->serverflags = svs.serverflags`, 0 for a new game.
        let serverflags = world
            .carried
            .as_ref()
            .map_or(Slot::from_f32(0.0), |c| c.serverflags);
        world.set_global("serverflags", serverflags);
        world.set_global("time", Slot::from_f32(1.0));
        // EDICT-11.4: `deathmatch` and `coop` from the settings (DIFF-3.4).
        world.set_global("deathmatch", Slot::from_f32(deathmatch));
        world.set_global("coop", Slot::from_f32(coop));
        // H2-13.8: `*sv_globals.randomclass = randomclass.value;`.
        match game {
            Game::Hexen2 => {
                let cvars = &world.builtins.mock.engine().cvars;
                let randomclass = cvars.value("randomclass").unwrap_or(0.0);
                let playerclass = cvars.value("_cl_playerclass").unwrap_or(0.0);
                world.set_global("randomclass", Slot::from_f32(randomclass));
                // H2-13.19: `PR_LoadProgs`'s "`*sv_globals.cl_playerclass =
                // cl_playerclass.value;`", for a progs that has the global.
                world.set_global("cl_playerclass", Slot::from_f32(playerclass));
                // H2-16.1: `*sv_globals.startspot = PR_SetEngineString(sv.startspot);`.
                let startspot = world.make_string(world.startspot.clone().into_bytes());
                world.set_global("startspot", Slot::from_i32(startspot));
            }
            Game::Quake | Game::QuakeWorld => {}
        }
        // QW-7.1: `svs.spawncount++`, from 0 on a new server, its clocks going on.
        match game {
            Game::QuakeWorld => {
                // QW-15.2: the game directory as the startup text left it.
                let gamedir = core::mem::take(&mut world.builtins.quakeworld.gamedir);
                world.builtins.quakeworld = QuakeWorldServer {
                    model_checks,
                    map_checksums: bsp.map_checksums(),
                    gamedir,
                    ..quakeworld.next_level()
                };
                if let Some(kept) = kept {
                    world.keep_clients(*kept);
                }
                // QW-9.4: `PR_LoadProgs`'s `sprintf (num, "%i", CRC_Block ((byte *)progs,
                // com_filesize));`, the progs file's CRC in the serverinfo's `*progs`.
                let crc = crc_block(progs.bytes()).to_string();
                let cvars = &mut world.builtins.mock.engine_mut().cvars;
                let high = cvars.high_chars();
                let _refused = cvars.info_mut().set_value_for_star_key(
                    InfoTable::Server,
                    b"*progs",
                    crc.as_bytes(),
                    high,
                );
                world.builtins.mock.engine_mut().sync_info_buffers();
            }
            Game::Quake | Game::Hexen2 => {}
        }
        world.pending_spawn = Some(PendingSpawn {
            entities: entities.to_vec(),
            inhibit,
        });
        Ok(world)
    }

    /// Spawns the map's entities [`World::prepare`] kept, at the settings' skill and deathmatch
    /// (EDICT-8, DIFF-3.5), each spawn function watched by the debugger when there is one
    /// (WORLD-9.6); then the server is active. Nothing is spawned a second time.
    ///
    /// # Errors
    ///
    /// [`WorldError::Spawn`] when spawning fails, or a debugger stopped it (VM-20.1's
    /// `interrupted`).
    pub fn spawn_map(&mut self, progs: &Progs<'_>) -> Result<(), WorldError> {
        let Some(pending) = self.pending_spawn.take() else {
            return Ok(());
        };
        if let Some(debugger) = &mut self.builtins.debugger {
            debugger.begin_frame();
        }
        // QW-9.4: `sv.state = ss_loading;`, from which a serverinfo setting's change is sent.
        self.builtins.mock.engine_mut().level = LevelState::Begun;
        // QW-7.1: QuakeWorld's server runs `StartFrame` before the entities spawn.
        match self.game() {
            Game::QuakeWorld => {
                SimCall::frame(&mut self.machine, progs, &mut self.builtins)
                    .prog_start_frame()
                    .map_err(|error| WorldError::Spawn(LoadError::Run(error)))?;
            }
            Game::Quake | Game::Hexen2 => {}
        }
        let mut spawner = Spawner {
            world: self,
            progs,
            state: ServerState::Loading,
            watch: SpawnWatch::Debugger,
        };
        let spawned = spawn::load_from_file(&mut spawner, &pending.entities, pending.inhibit)
            .map_err(WorldError::Spawn)?;
        self.map_entities = map_entities::MapEntities::loaded(self, &spawned);
        self.builtins.mock.engine_mut().server_active = true;
        Ok(())
    }

    /// `Host_ShutdownServer`'s "`sv.active = false;`" (PHYS-13.14, H2-27.15): the commands
    /// and builtins that read `sv.active` act as with no server from now on.
    pub fn shut_down_server(&mut self) {
        self.builtins.mock.engine_mut().server_active = false;
    }

    /// The rest of `SV_SpawnServer`: the two settle frames, run without the `frametime`
    /// global (EDICT-8.9), then the entity baselines (NET-2.1). A host calls it once after
    /// [`World::load`], before the player enters; the baselines are made at
    /// [`World::connect`] if it did not.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a settle frame fails, or a model is not precached.
    pub fn settle(&mut self, progs: &Progs<'_>) -> Result<(), WorldError> {
        let clients = self.builtins.messages.clients.active();
        let game = self.game();
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        for _ in 0..2 {
            match game {
                Game::Quake | Game::Hexen2 => call.physics(SETTLE_FRAMETIME, &clients),
                // QW-7.3: QuakeWorld's physics take their time from its clock.
                Game::QuakeWorld => call.physics_quakeworld(),
            }
            .map_err(WorldError::Frame)?;
        }
        // QW-7.3: then the level's movement settings.
        match game {
            Game::QuakeWorld => {
                call.set_move_vars();
            }
            Game::Quake | Game::Hexen2 => {}
        }
        call.create_baselines().map_err(WorldError::Frame)?;
        // QW-9.4: the level's name in the serverinfo once it has spawned, `Info_SetValueForKey
        // (svs.info, "map", sv.name, MAX_SERVERINFO_STRING);`.
        match game {
            Game::QuakeWorld => {
                let cvars = &mut self.builtins.mock.engine_mut().cvars;
                let high = cvars.high_chars();
                let _refused = cvars.info_mut().set_value_for_key(
                    InfoTable::Server,
                    b"map",
                    self.map.as_bytes(),
                    high,
                );
                self.builtins.mock.engine_mut().sync_info_buffers();
            }
            Game::Quake | Game::Hexen2 => {}
        }
        // QW-22.5: `SV_Map_f`'s `SV_BroadcastCommand ("reconnect\n");` once the level spawned.
        if core::mem::take(&mut self.reconnect) == Reconnect::Due {
            SimCall::frame(&mut self.machine, progs, &mut self.builtins)
                .broadcast_command(b"reconnect\n")
                .map_err(WorldError::Frame)?;
        }
        Ok(())
    }

    /// The view angles the server told client `id` to take since the last call,
    /// `svc_setangle` as the client reads it (PHYS-10.2, NET-4.3).
    pub fn take_set_angle(&mut self, id: ClientId) -> Option<[f32; 3]> {
        self.builtins
            .messages
            .clients
            .get_mut(id)
            .and_then(|slot| slot.set_angle.take())
    }

    /// Which game the server runs, standard Quake or `-rogue` or `-hipnotic`, which changes how
    /// the weapon is sent (NET-4.4); standard by default.
    pub fn set_game(&mut self, game: GameKind) {
        self.builtins.messages.game = game;
    }

    /// A copy of the game to try moves in (NAV-3.6): its clients are sent no datagrams, one of
    /// QuakeWorld's outside the world moves by [`World::set_command`] too, and no breakpoint stops it.
    #[must_use]
    pub fn copy_to_try(&self) -> Self {
        let mut copy = self.clone();
        copy.builtins.messages.listeners = Listeners::Gone;
        copy.set_debugger(None);
        let clock = self.builtins.mock.engine().clock;
        for slot in copy.builtins.messages.clients.iter_mut() {
            let last = match slot.lifecycle() {
                Lifecycle::QuakeWorld(client) => client.lastcmd,
                Lifecycle::Quake(_) | Lifecycle::Hexen2(_) => continue,
            };
            if let Some(link) = slot.link_mut() {
                link.driver = Driver::Tried(link.pace(last, clock));
            }
        }
        copy
    }

    /// The messages sent to client `id` since the last call (NET-1.6): each packet a
    /// reliable message or a datagram, in sending order; none for a bot or a slot past the
    /// last (NET-7.3).
    pub fn take_messages(&mut self, id: ClientId) -> ClientMessages {
        let packets = self
            .builtins
            .messages
            .clients
            .get_mut(id)
            .map_or_default(|slot| core::mem::take(&mut slot.outbox));
        ClientMessages { packets }
    }

    /// The world's client slots, `svs.maxclients` (NET-7.1).
    #[must_use]
    pub fn maxplayers(&self) -> MaxPlayers {
        self.builtins.messages.clients.max()
    }

    /// Whether client `id` is in the game, `host_client->spawned`.
    #[must_use]
    pub fn is_spawned(&self, id: ClientId) -> bool {
        self.builtins
            .messages
            .clients
            .get(id)
            .is_some_and(|slot| slot.is_active() && slot.is_spawned())
    }

    /// Sets where the client's keys go (PHYS-11.9): a frame while they go elsewhere than the
    /// game, to the console or a menu, reads the client's move but runs neither its think nor
    /// the physics, as id's single player game pauses.
    pub const fn set_focus(&mut self, focus: KeyFocus) {
        self.focus = focus;
    }

    /// Runs one server frame of `frametime` seconds through `progs`, the progs the world was
    /// loaded with (PHYS-1).
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a function the frame runs fails, or the engine stops.
    pub fn frame(&mut self, progs: &Progs<'_>, frametime: f64) -> Result<(), WorldError> {
        match self.game() {
            Game::QuakeWorld => {
                return self.frame_quakeworld(progs, frametime);
            }
            Game::Quake | Game::Hexen2 => {}
        }
        // MOVE-6.2: `_Host_Frame`'s `rand ();`, "keep the random time dependent".
        self.builtins.messages.counts = ServerCounts::default();
        let before = self.builtins.mock.engine().rng;
        let _discarded = self.builtins.mock.engine_mut().rng.next_rand();
        if let Some(debugger) = &mut self.builtins.debugger {
            debugger.begin_frame();
        }
        // PHYS-13.1: `_Host_Frame`'s `Cbuf_Execute`, before the server frame; a host command
        // it meets waits for the host, and this frame does not run (PHYS-13.6). id runs the
        // command and then the server frame in one host frame with one `rand ()`, so the draw
        // is given back for the frame the host runs after it has acted.
        self.execute_consoles(progs);
        if self.pending_host.is_some() {
            self.builtins.mock.engine_mut().rng = before;
            return Ok(());
        }
        {
            let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
            // Host_ServerFrame (NET-1.2): frametime, the datagram cleared, then the clients'
            // moves, then the physics, then the messages.
            call.set_global("frametime", Slot::from_f32(double_to_float(frametime)));
            call.sim.messages.datagram.clear();
            // The mock engine counts the datagram's bytes beside the sim's (NET-5.1): it
            // empties with it.
            call.sim.mock.engine_mut().buffers.unreliable = 0;
        }
        // PHYS-10.7: `SV_CheckForNewClients`, each client asking to connect in slot order.
        for id in self.maxplayers().ids() {
            let connecting = self
                .builtins
                .messages
                .clients
                .get_mut(id)
                .is_some_and(|slot| core::mem::take(&mut slot.connecting));
            if connecting {
                self.signon(progs, id, Signon::Connect)?;
            }
        }
        // PHYS-11.8: paused, a move is read but not thought, and no physics runs; PHYS-11.9:
        // so too while the keys go to the console or a menu, but only in single player,
        // `svs.maxclients > 1 || key_dest == key_game` (NET-7.7).
        // `sv.paused` is read as each client thinks and again before the physics, so a client's
        // `pause` takes hold in the frame it is read.
        let held = if self.focus == KeyFocus::Elsewhere && !self.maxplayers().is_multiplayer() {
            ConsoleHold::Held
        } else {
            ConsoleHold::Free
        };
        // NET-7.7: `SV_RunClients`, each active client in slot order.
        for id in self.maxplayers().ids() {
            if self.builtins.messages.clients.is_active(id) {
                self.run_client(progs, id, frametime, held)?;
            }
        }
        let clients = self.builtins.messages.clients.active();
        let paused = self.builtins.paused || held == ConsoleHold::Held;
        if !paused {
            SimCall::frame(&mut self.machine, progs, &mut self.builtins)
                .physics(frametime, &clients)
                .map_err(WorldError::Frame)?;
        }
        // VIEW-7.11: QuakeSpasm's devstats count the edicts in use before the messages.
        let edicts = self.machine.edicts();
        let active = (0..edicts.num_edicts())
            .filter(|&n| edicts.is_free(EdictNumber::new(n)) == Some(false))
            .count();
        self.builtins.messages.counts.edicts = Some(i32::try_from(active).unwrap_or(i32::MAX));
        self.builtins.messages.counts.max_edicts =
            i32::try_from(edicts.capacity().get()).unwrap_or(i32::MAX);
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        call.send_client_messages().map_err(WorldError::Frame)?;
        // The reliable datagram went out with the messages (NET-1.4).
        call.sim.mock.engine_mut().buffers.reliable = 0;
        Ok(())
    }

    /// One client of `SV_RunClients` (NET-7.7): the string commands it sent, read before its
    /// move whether or not it has spawned yet (PHYS-11.1); then, once spawned, its move and
    /// `SV_ClientThink` unless the game is paused or `held` for the console. A bot reads no
    /// move: its view angles are its `v_angle` (NET-7.3).
    fn run_client(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        frametime: f64,
        held: ConsoleHold,
    ) -> Result<(), WorldError> {
        let commands = self
            .builtins
            .messages
            .clients
            .get_mut(id)
            .map_or_default(|slot| core::mem::take(&mut slot.commands));
        for text in commands {
            // `SV_ReadClientMessage`'s "`if (!host_client->active) return false;`": a client a
            // command dropped reads nothing more (NET-7.7).
            if !self.builtins.messages.clients.is_active(id) {
                return Ok(());
            }
            let stage = if self.is_spawned(id) {
                ClientStage::Spawned
            } else {
                ClientStage::Connecting
            };
            let stage = SimCall::frame(&mut self.machine, progs, &mut self.builtins)
                .client_command(id.edict(), &text, stage)
                .map_err(WorldError::Frame)?;
            match stage {
                Some(SignonCommand::Prespawn) => self.signon(progs, id, Signon::Prespawn)?,
                Some(SignonCommand::Spawn) => self.signon(progs, id, Signon::Spawn)?,
                Some(SignonCommand::Begin) => self.signon(progs, id, Signon::Begin)?,
                None => {}
            }
        }
        let Some(slot) = self
            .builtins
            .messages
            .clients
            .get_mut(id)
            .filter(|slot| slot.is_active())
        else {
            return Ok(());
        };
        if !slot.is_spawned() {
            // "clear client movement until a new packet is received".
            slot.cmd = UserCmd::default();
            return Ok(());
        }
        let cmd = slot.cmd;
        let kind = slot.kind;
        // PHYS-9.8: the move is read once; a frame no move arrives before sets no impulse.
        slot.cmd.impulse = 0;
        // H2-17.6: `clc_inv_select` comes once, when the client selects.
        slot.cmd.inventory = None;
        let ent = id.edict();
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        let cmd = match kind {
            SlotKind::Local => {
                let now = call.clock();
                if let Some(slot) = call.sim.messages.clients.get_mut(id) {
                    slot.record_ping(now);
                    // H2-13.13: `clc_frame`, which comes with each move.
                    if let Some(hexen2) = match slot.lifecycle_mut() {
                        Lifecycle::Hexen2(client) => Some(&mut **client),
                        Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => None,
                    } {
                        hexen2.entities.read_acknowledgement();
                    }
                }
                call.read_move(ent, &cmd)
            }
            // BOT-1.1: the host's move, read as it would come over the connection.
            SlotKind::HostBot => call.read_move(ent, &cmd),
            SlotKind::Bot => UserCmd {
                angles: call.angles(ent, "v_angle"),
                ..UserCmd::default()
            },
        };
        if !call.sim.paused && held == ConsoleHold::Free {
            call.client_think(ent, &cmd, frametime)
                .map_err(WorldError::Frame)?;
        }
        Ok(())
    }

    /// The random state and the settings, for the next level's [`LoadOptions::host`]
    /// (MOVE-6.3, PHYS-12.3).
    #[must_use]
    pub fn host_state(&self) -> HostState {
        let engine = self.builtins.mock.engine();
        HostState {
            rng: engine.rng,
            cvars: engine.cvars.clone(),
            buffer: engine.command_buffer.clone(),
            aliases: self.aliases.clone(),
            local_consoles: self.local_consoles.clone(),
            protocol: self.protocol,
            quakeworld: self.builtins.quakeworld.clone(),
            hub: self.hub.clone(),
            objectives: Some(engine.objectives.masks()),
        }
    }

    /// The debugger the frames run with, `None` to run without one (WORLD-9.6).
    pub fn set_debugger(&mut self, debugger: Option<Debugger>) {
        self.builtins.debugger = debugger;
    }

    /// The debugger, to set breakpoints and rules and to read where a run stopped.
    pub fn debugger_mut(&mut self) -> Option<&mut Debugger> {
        self.builtins.debugger.as_mut()
    }

    /// The debugger, made over `lines` (WORLD-9.4) when the world has none yet.
    pub fn debugger_or_new(&mut self, lines: &[i32]) -> &mut Debugger {
        self.builtins
            .debugger
            .get_or_insert_with(|| Debugger::new(lines.to_vec()))
    }

    /// The debugger, to read where a run stopped.
    #[must_use]
    pub const fn debugger(&self) -> Option<&Debugger> {
        self.builtins.debugger.as_ref()
    }

    /// The machine, for reading the call stack and the locals while stopped (WORLD-9.5).
    #[must_use]
    pub const fn machine(&self) -> &Machine {
        &self.machine
    }

    /// Client `id` connects in the next frame, at its `SV_CheckForNewClients` (PHYS-10.7);
    /// it then sends `prespawn`, `spawn` and `begin` as string commands.
    pub fn connect_next_frame(&mut self, id: ClientId) {
        if let Some(slot) = self.builtins.messages.clients.get_mut(id) {
            slot.connecting = true;
        }
    }

    /// A local client enters the game in the first free slot, as `SV_CheckForNewClients` gives
    /// a new connection the first slot not active and `SV_ConnectClient` and `Host_Spawn_f`
    /// bring it in (NET-7.4, PHYS-10): every stage of [`Signon`] at once, as a host that does
    /// not count the frames between them does. Returns its slot, `None` when every slot is
    /// active, where id's server stops with "Host_CheckForNewClients: no free clients" and the
    /// world refuses the client instead (NET-7.4).
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a function fails.
    pub fn connect(&mut self, progs: &Progs<'_>) -> Result<Option<ClientId>, WorldError> {
        let Some(id) = self.builtins.messages.clients.free() else {
            return Ok(None);
        };
        // NET-7.12: what a client that had the slot set is not the new one's.
        drop(self.local_consoles.remove(&id));
        match self.game() {
            Game::QuakeWorld => {
                return Ok(self.connect_local_quakeworld(progs, id)?.then_some(id));
            }
            Game::Quake | Game::Hexen2 => {}
        }
        self.connect_stages(progs, id)?;
        Ok(Some(id))
    }

    /// A local client enters the game in slot `id`, as [`World::connect`] brings one into the
    /// first free slot: the preview host's other local players come back to their own slots
    /// on the next level, so each takes the parms its slot carried (NET-7.13). Returns false,
    /// and does nothing, when the slot is active or past the last.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a function fails.
    pub fn connect_in(&mut self, progs: &Progs<'_>, id: ClientId) -> Result<bool, WorldError> {
        let free = self
            .builtins
            .messages
            .clients
            .get(id)
            .is_some_and(|slot| !slot.is_active());
        if !free {
            return Ok(false);
        }
        match self.game() {
            Game::QuakeWorld => {
                return self.connect_local_quakeworld(progs, id);
            }
            Game::Quake | Game::Hexen2 => {}
        }
        self.connect_stages(progs, id)?;
        Ok(true)
    }

    /// Every stage of [`Signon`] for a local client in slot `id`, at once.
    fn connect_stages(&mut self, progs: &Progs<'_>, id: ClientId) -> Result<(), WorldError> {
        for stage in [
            Signon::Connect,
            Signon::Prespawn,
            Signon::Spawn,
            Signon::Begin,
        ] {
            if stage == Signon::Spawn {
                self.signon_reply_identity(progs, id)?;
                // H2-16.7: a client coming into a level of its unit is restored before it
                // spawns, as `RestoreClients` runs before the clients reconnect.
                self.restore_client(progs, id).map_err(WorldError::Hub)?;
            }
            self.signon(progs, id, stage)?;
            // PHYS-10.8: the spawn stage's frame ends with `SV_UpdateToReliableMessages`, so
            // the name and colours the client sent follow the spawn message.
            if stage == Signon::Spawn {
                SimCall::frame(&mut self.machine, progs, &mut self.builtins)
                    .update_to_reliable_messages();
            }
        }
        Ok(())
    }

    /// `CL_SignonReply`'s answer before `spawn` (PHYS-10.8): the first client's `name` and
    /// `color` string commands from `_cl_name` and `_cl_color`, and Hexen II's `playerclass`
    /// from `_cl_playerclass` (H2-13.6), which the server runs as
    /// PHYS-11.7 says, so a name or colour the console set before the client connected is the
    /// spawned player's. Another local client keeps the slot's (NET-7.4), and in Hexen II sends
    /// its class in turn (H2-29.2).
    fn signon_reply_identity(&mut self, progs: &Progs<'_>, id: ClientId) -> Result<(), WorldError> {
        if id != ClientId::FIRST {
            match self.game() {
                Game::Hexen2 => {
                    let class = format!("playerclass {}\n", self.class_in_turn(id).number());
                    SimCall::frame(&mut self.machine, progs, &mut self.builtins)
                        .client_command(id.edict(), class.as_bytes(), ClientStage::Connecting)
                        .map_err(WorldError::Frame)?;
                }
                Game::Quake | Game::QuakeWorld => {}
            }
            return Ok(());
        }
        let cvars = &self.builtins.mock.engine().cvars;
        let name = cvars.text("_cl_name").unwrap_or_default().to_owned();
        let color = float_to_int(cvars.value("_cl_color").unwrap_or(0.0));
        let top = color.wrapping_shr(COLOR_SHIFT);
        let bottom = color & COLOR_MASK;
        let mut replies = vec![format!("name \"{name}\"\n")];
        // H2-13.6: Hexen II's client sends `playerclass %i` of `cl_playerclass.integer` between
        // the two.
        match self.game() {
            Game::Hexen2 => {
                let class = ftoi(cvars.value("_cl_playerclass").unwrap_or(0.0));
                replies.push(format!("playerclass {class}\n"));
            }
            Game::Quake | Game::QuakeWorld => {}
        }
        replies.push(format!("color {top} {bottom}\n"));
        for text in replies {
            SimCall::frame(&mut self.machine, progs, &mut self.builtins)
                .client_command(id.edict(), text.as_bytes(), ClientStage::Connecting)
                .map_err(WorldError::Frame)?;
        }
        Ok(())
    }

    /// The Hexen II class a client other than the first sends in slot `id` (H2-29.2, BOT-10.1):
    /// the class as many places after the first player's `_cl_playerclass` as the slot's number.
    pub(crate) fn class_in_turn(&self, id: ClientId) -> PlayerClass {
        let first = self.builtins.mock.engine().cvars.value("_cl_playerclass");
        PlayerClass::new(ftoi(first.unwrap_or(0.0))).in_turn(id.slot())
    }

    /// One stage of client `id`'s entry (PHYS-10.7): a local client's take a frame each, the
    /// server running each before that frame's moves and physics.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a function fails.
    pub fn signon(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        stage: Signon,
    ) -> Result<(), WorldError> {
        match stage {
            Signon::Connect => self.signon_connect(progs, id, SlotKind::Local),
            Signon::Prespawn => {
                let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
                call.prespawn(id);
                call.flush_signon(id);
                Ok(())
            }
            Signon::Spawn => self.signon_spawn(progs, id),
            Signon::Begin => {
                SimCall::frame(&mut self.machine, progs, &mut self.builtins).begin(id);
                Ok(())
            }
        }
    }

    /// `SV_ConnectClient` for a client of `kind` (PHYS-10.7, NET-7.4, BOT-1.2), its parms what
    /// it carries from the last level, the saved ones in a loaded game, else `SetNewParms`'.
    fn signon_connect(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        kind: SlotKind,
    ) -> Result<(), WorldError> {
        // PHYS-10.5: a saved game's world keeps the parms it saved.
        let parms = if self.builtins.loaded {
            ConnectParms::Saved
        } else {
            match self.carried.as_ref().and_then(|c| c.slots(id)) {
                Some(carried) => ConnectParms::Carried(carried),
                None => ConnectParms::New,
            }
        };
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        // NET-2.1: a host that did not settle the world has its baselines made now.
        if call.sim.messages.baselines.is_empty() {
            call.create_baselines().map_err(WorldError::Frame)?;
        }
        call.connect_client(id, kind, parms)
            .map_err(WorldError::Frame)
    }

    /// `Host_Spawn_f` (PHYS-10.1): client `id`'s edict cleared and named, its parms set, then
    /// `ClientConnect` and `PutClientInServer`, and the spawn message (NET-2.4).
    fn signon_spawn(&mut self, progs: &Progs<'_>, id: ClientId) -> Result<(), WorldError> {
        let Some(slot) = self.builtins.messages.clients.get(id) else {
            return Ok(());
        };
        let (name, colors, parms) = (slot.name.clone(), slot.colors, slot.spawn_parms);
        let name = self.make_string(name);
        let loaded = self.builtins.loaded;
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        // H2-29.4: Hexen II clears the message before the entrance script, so what it writes
        // to the client is sent; Quake's spawn message clears it after (NET-2.4).
        match call.game() {
            Game::Hexen2 => {
                call.clear_client_message(id);
            }
            Game::Quake | Game::QuakeWorld => {}
        }
        // PHYS-10.5: a saved game's world is "fully inited allready": no spawn functions.
        if loaded {
            return call.spawn_message(id).map_err(WorldError::Frame);
        }
        let ent = id.edict();
        // H2-13.3: a Hexen II player whose stats a level change restored keeps its edict and
        // runs no entry point, but under `deathmatch.integer`.
        let restored = match call.game() {
            Game::Hexen2 => {
                call.float(ent, "stats_restored") != 0.0
                    && float_to_int(
                        call.sim
                            .mock
                            .engine()
                            .cvars
                            .value("deathmatch")
                            .unwrap_or(0.0),
                    ) == 0
            }
            Game::Quake | Game::QuakeWorld => false,
        };
        if restored {
            return call.spawn_message(id).map_err(WorldError::Frame);
        }
        call.clear_client_edict(id, name, colors);
        for (n, parm) in (1..=16).zip(parms) {
            call.set_global(&format!("parm{n}"), parm);
        }
        call.set_time(call.clock());
        let value = call.value_of(ent);
        call.set_global("self", Slot::from_i32(value));
        for entry in ["ClientConnect", "PutClientInServer"] {
            let function = call.global(entry).as_i32();
            call.run(function).map_err(WorldError::Frame)?;
        }
        call.spawn_message(id).map_err(WorldError::Frame)
    }

    /// `Host_Status_f`'s lines (PHYS-13.10, NET-7.6), for the console.
    pub(crate) fn status_lines(&mut self, progs: &Progs<'_>) -> Vec<Vec<u8>> {
        SimCall::frame(&mut self.machine, progs, &mut self.builtins).status_lines()
    }

    /// `kick` from the host's console (NET-7.6).
    ///
    /// # Errors
    ///
    /// The run error of the kicked client's `ClientDisconnect`.
    pub(crate) fn console_kick(
        &mut self,
        progs: &Progs<'_>,
        words: &Words,
    ) -> Result<(), RunError> {
        SimCall::frame(&mut self.machine, progs, &mut self.builtins).kick(KickBy::Console, words)
    }

    /// `SV_DropClient (false)` (NET-7.9): client `id`'s `ClientDisconnect` when it has spawned,
    /// then the slot freed, its body left in the world, and every other active client told
    /// its name, frags and colours are gone. Nothing happens to a slot that is not active.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when `ClientDisconnect` fails.
    pub fn disconnect(&mut self, progs: &Progs<'_>, id: ClientId) -> Result<(), WorldError> {
        // NET-7.12: a local player leaving takes its console with it.
        drop(self.local_consoles.remove(&id));
        SimCall::frame(&mut self.machine, progs, &mut self.builtins)
            .drop_client(id)
            .map_err(WorldError::Frame)
    }

    /// The command for the host the console met in the last frame's `Cbuf_Execute`, from the
    /// player or the progs' `localcmd` (PHYS-13.6): `changelevel <map>`, which
    /// `Host_Changelevel_f` takes only with exactly one argument (PHYS-10.4) but Hexen II's
    /// with a start spot, Hexen II's `changelevel2` (H2-16.6), `restart` (PHYS-10.6), `map`,
    /// `save`, `load` or `quit`. It is taken once.
    pub fn take_host_command(&mut self) -> Option<HostCommand> {
        self.pending_host.take()
    }

    /// Where player `id` was when a `kill` last had it die or begin again elsewhere, `None` when none
    /// has since this was last asked (PHYS-11.4). It is [`PLAYER_FEET`](crate::PLAYER_FEET) over its
    /// feet, whatever its game. id's `ClientKill` calls `respawn` at once, so no frame need show the
    /// player dead.
    pub fn take_killed(&mut self, id: ClientId) -> Option<Vec3> {
        self.builtins.killed.remove(&id.edict())
    }

    /// The client's commands the console met since the last call, in order (CON-6.1).
    pub fn take_client_commands(&mut self) -> Vec<ClientCommand> {
        core::mem::take(&mut self.client_commands)
    }

    /// A setting's value, `Cvar_VariableValue`: `None` for a name no one registered.
    #[must_use]
    pub fn setting(&self, name: &str) -> Option<f32> {
        self.builtins.mock.engine().cvars.value(name)
    }

    /// A setting's text, `Cvar_VariableString`: `None` for a name no one registered.
    #[must_use]
    pub fn setting_text(&self, name: &str) -> Option<&str> {
        self.builtins.mock.engine().cvars.text(name)
    }

    /// A setting's value as local client `id` has it: what its own console set, else the
    /// host's (NET-7.12).
    #[must_use]
    pub fn setting_of(&self, id: ClientId, name: &str) -> Option<f32> {
        self.own_setting(id, name)
            .map_or_else(|| self.setting(name), |text| Some(q_atof(text)))
    }

    /// A setting's text as local client `id` has it: what its own console set, else the host's
    /// (NET-7.12).
    #[must_use]
    pub fn setting_text_of(&self, id: ClientId, name: &str) -> Option<&str> {
        self.own_setting(id, name)
            .or_else(|| self.setting_text(name))
    }

    /// The text local client `id`'s own console set a setting to, `None` where it set none.
    fn own_setting(&self, id: ClientId, name: &str) -> Option<&str> {
        let console = self.local_consoles.get(&id)?;
        console.settings.get(name).map(String::as_str)
    }

    /// `Cvar_SetValue` as local client `id`'s own view of a setting writes it back: to its own
    /// where its console set one, else to the host's (NET-7.12).
    ///
    /// # Errors
    ///
    /// As [`World::set_setting`].
    pub fn set_setting_of(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        name: &str,
        value: f32,
    ) -> Result<bool, WorldError> {
        let own = self
            .local_consoles
            .get_mut(&id)
            .and_then(|console| console.settings.get_mut(name));
        if let Some(own) = own {
            *own = format!("{value:.6}");
            return Ok(true);
        }
        self.set_setting(progs, name, value)
    }

    /// `Cvar_WriteVariables` (INPUT-4.1): each archived setting as "`<name> "<value>"`" and a
    /// line feed.
    #[must_use]
    pub fn archived_settings(&self) -> String {
        let cvars = &self.builtins.mock.engine().cvars;
        let own: &[&str] = match self.game() {
            Game::Quake => &[],
            Game::Hexen2 => &HEXEN2_ARCHIVED,
            Game::QuakeWorld => &QUAKEWORLD_ARCHIVED,
        };
        ARCHIVED
            .iter()
            .chain(own)
            .filter_map(|name| cvars.text(name).map(|text| format!("{name} \"{text}\"\n")))
            .collect()
    }

    /// `Cvar_SetValue`: the setting `name` to `value`, written as C's `%f` writes it, through
    /// `Cvar_Set` (QW-9.4); false for a name no one registered.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a QuakeWorld serverinfo change does not fit the reliable
    /// datagram.
    pub fn set_setting(
        &mut self,
        progs: &Progs<'_>,
        name: &str,
        value: f32,
    ) -> Result<bool, WorldError> {
        self.cvar_set(progs, name, &format!("{value:.6}"))
    }

    /// `Cvar_Set`: the setting `name` to `value` (QW-9.4); false for a name no one registered.
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when a QuakeWorld serverinfo change does not fit the reliable
    /// datagram.
    pub fn cvar_set(
        &mut self,
        progs: &Progs<'_>,
        name: &str,
        value: &str,
    ) -> Result<bool, WorldError> {
        SimCall::frame(&mut self.machine, progs, &mut self.builtins)
            .cvar_set(name, value)
            .map_err(WorldError::Frame)
    }

    /// What the game and the protocol this world is played under have room for (NET-6.12): a
    /// Quake server speaking one of QuakeSpasm's protocols has QuakeSpasm's counts, any other
    /// its own engine's (EDICT-1.4, LIMIT-6.2, QW-2.1, H2-4.8).
    fn engine_room(&self) -> Room {
        let engine = self.builtins.mock.engine();
        match self.game() {
            Game::Quake => Room {
                edicts: self
                    .protocol
                    .edict_room(engine.cvars.value(MAX_EDICTS).unwrap_or(0.0)),
                precaches: match engine.profile {
                    EngineProfile::Id => self.protocol.precache_room(),
                    EngineProfile::VkQuake => None,
                },
                light_styles: None,
            },
            Game::QuakeWorld | Game::Hexen2 => Room::default(),
        }
    }

    /// The map's name, `sv.name`, which `restart` spawns again (PHYS-10.6).
    #[must_use]
    pub fn map(&self) -> &str {
        &self.map
    }

    /// The entity text the map spawns from: its entity lump's, or the `.ent` file's that
    /// [`LoadOptions::external_entities`] gave while `external_ents` is set (BSP-19.1), which
    /// the client reads the world's keys from too, as QuakeSpasm's client shares the model.
    #[must_use]
    pub fn map_text(&self) -> &[u8] {
        &self.map_text
    }

    /// The parms the clients entered this level with, `None` in a new game, which `restart`
    /// keeps (PHYS-10.6).
    #[must_use]
    pub fn carried(&self) -> Option<SpawnParms> {
        self.carried.clone()
    }

    /// `SV_SaveSpawnparms`: `serverflags`, then for each active client, with `self` its edict,
    /// `SetChangeParms` and its `parm1` to `parm16`, for the next level's
    /// [`LoadOptions::carried`]; a slot not active carries nothing (PHYS-10.4, NET-7.8).
    /// QuakeWorld's takes each spawned client's and keeps every slot (QW-22.3, QW-22.4).
    ///
    /// # Errors
    ///
    /// [`WorldError::Frame`] when `SetChangeParms` fails.
    pub fn save_spawn_parms(&mut self, progs: &Progs<'_>) -> Result<SpawnParms, WorldError> {
        match self.game() {
            Game::QuakeWorld => {
                return self.save_spawn_parms_quake_world(progs);
            }
            Game::Quake | Game::Hexen2 => {}
        }
        let active = self.builtins.messages.clients.active();
        let mut call = SimCall::frame(&mut self.machine, progs, &mut self.builtins);
        let serverflags = call.global("serverflags");
        let mut clients = Vec::with_capacity(active.len());
        for (id, active) in call.sim.messages.clients.max().ids().zip(active) {
            // `if (!host_client->active) continue;`
            if !active {
                clients.push(None);
                continue;
            }
            // H2-13.3: Hexen II's runs no `SetChangeParms`, so each client keeps its parms.
            let parms: [Slot; NUM_SPAWN_PARMS] = match call.game() {
                Game::Hexen2 => call
                    .sim
                    .messages
                    .clients
                    .get(id)
                    .map_or([Slot::from_i32(0); NUM_SPAWN_PARMS], |slot| {
                        slot.spawn_parms
                    }),
                Game::Quake | Game::QuakeWorld => {
                    let value = call.value_of(id.edict());
                    call.set_global("self", Slot::from_i32(value));
                    let change = call.global("SetChangeParms").as_i32();
                    call.run(change).map_err(WorldError::Frame)?;
                    core::array::from_fn(|n| call.global(&format!("parm{}", n.saturating_add(1))))
                }
            };
            if let Some(slot) = call.sim.messages.clients.get_mut(id) {
                slot.spawn_parms = parms;
            }
            clients.push(Some(parms));
        }
        Ok(SpawnParms {
            serverflags,
            clients,
            kept: KeptLevel::from(self.game()),
        })
    }

    /// The string commands the first client has sent that no frame has read, taken from the
    /// server: what a host does with them when its client is not the server's, as while a
    /// demo plays (CLIENT-10.10).
    pub fn take_client_commands_sent(&mut self) -> Vec<Vec<u8>> {
        self.builtins
            .messages
            .clients
            .get_mut(ClientId::FIRST)
            .map_or_default(|slot| core::mem::take(&mut slot.commands))
    }

    /// A string command from client `id`, such as `god`, read at the start of the next frame
    /// (PHYS-11).
    pub fn client_command(&mut self, id: ClientId, text: impl AsRef<[u8]>) {
        if let Some(slot) = self.builtins.messages.clients.get_mut(id) {
            slot.commands.push(text.as_ref().to_vec());
        }
    }

    /// What client `id` asks for from the next frame on (PHYS-9.6), once it has spawned: a
    /// move arriving (PHYS-9.8), so an impulse no frame has read yet stands when `cmd` carries
    /// none.
    pub fn set_command(&mut self, id: ClientId, cmd: UserCmd) {
        let Some(slot) = self.builtins.messages.clients.get_mut(id) else {
            return;
        };
        if !slot.is_active() || !slot.is_spawned() {
            return;
        }
        let impulse = if cmd.impulse == 0 {
            slot.cmd.impulse
        } else {
            cmd.impulse
        };
        slot.cmd = UserCmd { impulse, ..cmd };
    }

    /// Client `id`'s eye: its edict's `origin + view_ofs`, and its `v_angle`; `None` before it
    /// has entered the game.
    #[must_use]
    pub fn player_view(&self, id: ClientId) -> Option<(Vec3, [f32; 3])> {
        if !self.is_spawned(id) {
            return None;
        }
        let edicts = self.machine.edicts();
        let vector = |name: &str| {
            let Some(first) = self.field_slot(name) else {
                return Vec3::ZERO.get();
            };
            [0, 1, 2].map(|i| {
                edicts
                    .field(EdictNumber::new(id.edict()), first.saturating_add(i))
                    .map_or(0.0, Slot::as_f32)
            })
        };
        let eye = Vec3::from(vector("origin")) + Vec3::from(vector("view_ofs"));
        Some((eye, vector("v_angle")))
    }

    /// The wall time the frames' runs of QuakeC have taken since the world loaded, the
    /// QuakeC time per frame of the benchmarks (P3-29, ENG-17); the simulation never reads it.
    #[must_use]
    pub fn qc_time(&self) -> std::time::Duration {
        self.builtins.qc_time
    }

    /// The server's time in seconds, `sv.time`.
    #[must_use]
    pub fn time(&self) -> f64 {
        self.builtins.mock.engine().clock
    }

    /// Moves the server's time on to `time` with no frame run, as for a level that begins again while
    /// its player goes on (BOT-12.6). What was to think before then thinks in the next frame.
    pub fn set_time(&mut self, time: f64) {
        self.builtins.mock.engine_mut().clock = time;
    }

    /// The string the progs last set for light style `style` with `lightstyle`, if any
    /// (BUILTIN-12.6), which the renderer animates (REND-5).
    #[must_use]
    pub fn light_style(&self, style: usize) -> Option<&str> {
        self.builtins
            .mock
            .engine()
            .lightstyles
            .get(style)
            .and_then(Option::as_deref)
    }

    /// The names precached in list `kind`, entry 0 not counted: for models, the world and its
    /// submodels among them (LIMIT-6.2).
    #[must_use]
    pub fn precached(&self, kind: qc_builtins::Precache) -> usize {
        let engine = self.builtins.mock.engine();
        let list = match kind {
            qc_builtins::Precache::Model => &engine.model_precache,
            qc_builtins::Precache::Sound => &engine.sound_precache,
        };
        list.len().saturating_sub(1)
    }

    /// One more than the highest light style the program has set with `lightstyle`, 0 for
    /// none (BUILTIN-12.6).
    #[must_use]
    pub fn light_styles_highest(&self) -> usize {
        self.builtins
            .mock
            .engine()
            .lightstyles
            .iter()
            .rposition(Option::is_some)
            .map_or(0, |style| style.saturating_add(1))
    }

    /// The light styles the program has set with `lightstyle` (BUILTIN-12.6).
    #[must_use]
    pub fn light_styles_set(&self) -> usize {
        self.builtins
            .mock
            .engine()
            .lightstyles
            .iter()
            .filter(|style| style.is_some())
            .count()
    }

    /// The sounds the server has started since the last call, oldest first.
    pub fn take_sounds(&mut self) -> Vec<Sound> {
        core::mem::take(&mut self.builtins.sounds)
    }

    /// Every entity in use that has a model, the world first.
    #[must_use]
    pub fn entities(&self) -> Vec<Entity> {
        let edicts = self.machine.edicts();
        let float = |n: usize, field: &str| {
            self.field_slot(field)
                .and_then(|slot| edicts.field(EdictNumber::new(n), slot))
                .map_or(0.0, Slot::as_f32)
        };
        let vector = |n: usize, field: &str| {
            let Some(first) = self.field_slot(field) else {
                return Vec3::ZERO.get();
            };
            [0, 1, 2].map(|i| {
                edicts
                    .field(EdictNumber::new(n), first.saturating_add(i))
                    .map_or(0.0, Slot::as_f32)
            })
        };
        let precache = &self.builtins.mock.engine().model_precache;
        (0..edicts.num_edicts())
            .filter(|&n| edicts.is_free(EdictNumber::new(n)) == Some(false))
            .filter_map(|n| {
                let index = whole(float(n, "modelindex"))?;
                let model = precache.get(index).filter(|m| !m.is_empty())?.clone();
                Some(Entity {
                    number: EdictNumber::new(n),
                    model,
                    origin: Vec3::from(vector(n, "origin")),
                    angles: vector(n, "angles"),
                    frame: float(n, "frame"),
                    skin: float(n, "skin"),
                })
            })
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn messages(&self) -> &ServerMessages {
        &self.builtins.messages
    }

    #[cfg(test)]
    pub(crate) fn engine(&self) -> &MockEngine {
        self.builtins.mock.engine()
    }

    fn make_string(&mut self, text: Vec<u8>) -> i32 {
        self.builtins.mock.engine_mut().strings.make(text)
    }

    fn set_field(&mut self, edict: usize, field: usize, value: Slot) {
        // A slot past the edict's fields is not written.
        let _written = self
            .machine
            .edicts_mut()
            .set_field(EdictNumber::new(edict), field, value);
    }

    /// Sets system field `name` of edict `edict`; a field the progs' game has not is not
    /// written (QW-1.5).
    fn set_system_field(&mut self, edict: usize, name: &str, value: Slot) {
        if let Some(slot) = self.field_slot(name) {
            self.set_field(edict, slot, value);
        }
    }

    /// The view angles `angles` of a player's move as the server reads them into `v_angle`
    /// (`SV_ReadClientMove`, PHYS-9.6, H2-17.9).
    #[must_use]
    pub fn move_angles(&self, angles: [f32; 3]) -> [f32; 3] {
        let game = self.game();
        angles.map(|f| move_angle(game, f))
    }

    /// The system definitions of the progs' game (QW-1.5).
    pub(crate) fn defs(&self) -> SystemDefs {
        self.machine.edicts().layout().system_defs()
    }

    /// The game whose progs the world runs (QW-1).
    #[must_use]
    pub fn game(&self) -> Game {
        self.machine.edicts().layout().game()
    }

    /// The format of the map it runs, which every other BSP of its level is read in (H2-10.1).
    #[must_use]
    pub fn bsp_format(&self) -> qs_bsp::BspFormat {
        self.builtins.collision.format()
    }

    /// The slot of system field `name`, `None` when the progs' game has no such field (QW-1.5).
    pub(crate) fn field_slot(&self, name: &str) -> Option<usize> {
        builtins::field_slot(self.defs(), name)
    }

    pub(crate) fn set_global(&mut self, name: &str, value: Slot) {
        if let Some(slot) = self
            .defs()
            .global_by_name(name)
            .and_then(|v| i32::try_from(v.slot).ok())
            && self.machine.set_global(slot, value).is_err()
        {
            // A system global of a progs that loaded is always in range.
        }
    }

    /// The entity value of edict `edict`, id's `EDICT_TO_PROG` (EDICT-1.5).
    fn entity_value(&self, edict: usize) -> i32 {
        let size = self.machine.edicts().layout().edict_size();
        i32::try_from(edict)
            .ok()
            .and_then(|n| n.checked_mul(size))
            .unwrap_or(0)
    }
}

/// `value` as an index when it is a whole number at least 0.
fn whole(value: f32) -> Option<usize> {
    let small = (0..=u16::MAX).find(|&n| f32::from(n).to_bits() == value.to_bits())?;
    Some(usize::from(small))
}

/// Drives the EDICT-8 port against a [`World`] and its progs.
struct Spawner<'a, 'p> {
    world: &'a mut World,
    progs: &'a Progs<'p>,
    /// `sv.state` while the spawn functions run: loading for the map's entities, where the
    /// precache builtins work, active for an entity spawned in play, where they stop the run
    /// (`PF_precache_model`: "Precache can only be done in spawn functions").
    state: ServerState,
    /// Whether the debugger watches the spawn functions: the level's load's, not an entity
    /// spawned in play or read from a save (WORLD-9.6).
    watch: SpawnWatch,
}

/// Whether a [`Spawner`]'s spawn functions run watched by the debugger (WORLD-9.6).
#[derive(Clone, Copy, PartialEq, Eq)]
enum SpawnWatch {
    /// The level's load: the debugger, when there is one, watches each spawn function.
    Debugger,
    /// Run with no debugger.
    Unwatched,
}

impl SpawnHost for Spawner<'_, '_> {
    fn allocate(&mut self, place: EdictPlace) -> Result<EdictNumber, SpawnError> {
        if place == EdictPlace::World {
            // EDICT-4.2: the map's first entity goes into edict 0 without clearing it.
            return Ok(EdictNumber::WORLD);
        }
        let clock = self.world.builtins.mock.engine().clock;
        let allocation = self
            .world
            .machine
            .edicts_mut()
            .alloc(clock)
            .map_err(|_| SpawnError::NoFreeEdicts)?;
        // QW-2.2: SV_UnlinkEdict(e) on the edict stepped on.
        if let Allocation::SteppedOn(number) = allocation {
            self.world.builtins.collision.unlink(number.index());
        }
        Ok(allocation.number())
    }

    fn edict_value(&self, number: i32) -> Result<i32, SpawnError> {
        self.world
            .machine
            .edicts()
            .edict_num(number)
            .map(|entity| entity.bits())
            .map_err(|_| SpawnError::BadEdictNumber { number })
    }

    fn find_field(&self, name: &[u8]) -> Option<FieldDef> {
        let def = self.progs.ed_find_field(name)?;
        let slot = usize::try_from(def.ofs).ok()?;
        let etype = match def.def_type() {
            DefType::Known(etype) => etype,
            DefType::Unknown(_) => Etype::Float,
        };
        Some(FieldDef { slot, etype })
    }

    fn find_function(&self, name: &[u8]) -> Option<i32> {
        let target = self.progs.ed_find_function(name)?;
        self.progs
            .functions()
            .iter()
            .position(|f| f == target)
            .and_then(|i| i32::try_from(i).ok())
    }

    fn global(&self, slot: GlobalOffset) -> Option<Slot> {
        self.world
            .machine
            .global(i32::try_from(slot.index()).ok()?)
            .ok()
    }

    fn set_field(&mut self, edict: EdictNumber, field: FieldOffset, value: Slot) {
        self.world.set_field(edict.index(), field.index(), value);
    }

    fn make_string(&mut self, text: Vec<u8>) -> i32 {
        self.world.make_string(text)
    }

    fn spawnflags(&self, edict: EdictNumber) -> f32 {
        self.world
            .field_slot("spawnflags")
            .and_then(|slot| self.world.machine.edicts().field(edict, slot))
            .map_or(0.0, Slot::as_f32)
    }

    fn definitions(&self) -> Definitions {
        self.world.machine.edicts().layout().definitions()
    }

    fn spawn(&mut self, edict: EdictNumber, function: i32) -> Result<(), RunError> {
        // EDICT-8.6: set self to the entity and call the function.
        let value = self.world.entity_value(edict.index());
        self.world.set_global("self", Slot::from_i32(value));
        // WORLD-9.6: the level's spawn functions run watched by the debugger, lent so the
        // builtins and it are not borrowed twice; an entity spawned in play runs without it.
        let mut debugger = match self.watch {
            SpawnWatch::Debugger => self.world.builtins.debugger.take(),
            SpawnWatch::Unwatched => None,
        };
        let observer: &mut dyn Observer = match debugger.as_mut() {
            Some(debugger) => debugger,
            None => &mut NoObserver,
        };
        let outcome = self.world.machine.execute_program(
            self.progs,
            self.state,
            &mut self.world.builtins,
            observer,
            function,
        );
        if debugger.is_some() {
            self.world.builtins.debugger = debugger;
        }
        outcome
    }

    fn flush_signon(&mut self) -> Result<(), SpawnError> {
        match self.world.game() {
            Game::Quake | Game::Hexen2 => Ok(()),
            Game::QuakeWorld => self
                .world
                .builtins
                .flush_quake_world_signon()
                .map_err(|_full| SpawnError::SignonBuffers),
        }
    }

    fn free(&mut self, edict: EdictNumber) {
        let clock = self.world.builtins.mock.engine().clock;
        // WORLD-8.3: ED_Free unlinks; NET-6.8: "reset alpha for next entity".
        self.world.builtins.collision.unlink(edict.index());
        self.world
            .builtins
            .messages
            .set_alpha(edict.index(), EntAlpha::DEFAULT);
        self.world.machine.edicts_mut().free(edict, clock);
    }

    fn set_alpha(&mut self, edict: EdictNumber, alpha: EntAlpha) {
        self.world.builtins.messages.set_alpha(edict.index(), alpha);
    }

    fn set_music(&mut self, key: MusicKey, value: &[u8]) {
        self.world.builtins.messages.hexen2.music.set(key, value);
    }
}

/// `Cbuf_Execute`'s commands in `text`: split at a line end, or at a `;` outside quotes
/// ("don't break if inside a quoted string") (PHYS-10.4).
fn commands(text: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut line = Vec::new();
    let mut quoted = false;
    for &c in text {
        if c == b'"' {
            quoted = !quoted;
        }
        if c == b'\n' || (c == b';' && !quoted) {
            out.push(core::mem::take(&mut line));
            quoted = false;
        } else {
            line.push(c);
        }
    }
    out.push(line);
    out
}

/// The commands of console text with their words: `Cbuf_Execute`'s commands, each split
/// as `Cmd_TokenizeString` splits it with `COM_Parse`; a command with no words, which
/// `Cmd_ExecuteString` skips, is left out.
#[must_use]
pub fn command_words(text: &[u8]) -> Vec<Vec<Vec<u8>>> {
    commands(text)
        .into_iter()
        .map(|command| {
            let mut parser = Parser::new(&command, ParseRules::Quake);
            let mut words = Vec::new();
            while let Token::Word(word) = parser.next_token() {
                words.push(word);
            }
            words
        })
        .filter(|words| !words.is_empty())
        .collect()
}

mod bots;
pub use bots::{BOT_NAMES, Body, BotChange, GameBody, Hexen2Body, Skill, Team};
mod changes;
mod edit;
mod evaluate;
mod fire;
mod inspect;
mod map_entities;
pub(crate) mod quakeworld;

pub use self::quakeworld::{Cheats, FileRefused, Files, MemoryFiles, ServerFiles};
mod hub;
mod reload;
mod save;
mod state;
mod swap;
#[cfg(test)]
pub(crate) mod tests;

pub use changes::EdictChange;
pub use edit::{EditError, LineHit};
pub use evaluate::EvalError;
pub(crate) use fire::Tracer;
pub use fire::{
    Callback, FIRE_MAX_SECONDS, FIRE_SECONDS, FireBy, FireError, FireOptions, FireTrace, TraceEnd,
    TraceEvent,
};
pub use hub::{
    Arrival, GamestateScope, Hexen2Save, Hub, ObjectiveMasks, RestoreMode, SaveStamp, SavedLevel,
};
pub use inspect::{NamedValue, QcValue};
pub use map_entities::MapPlace;
pub use qc_edict::Tracking;
pub use reload::{Change, ChangeKind, Migration, Reason};
pub use save::{SAVEGAME_VERSION, SaveError, SaveGame};
pub use state::{RawState, State, read_state};
pub use swap::SwapError;
