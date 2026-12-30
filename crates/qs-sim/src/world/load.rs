// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1996-2001 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2007-2008 Kristian Duske
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_SpawnServer
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/host.c, Host_Init
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/sv_main.c, SV_Init, SV_SpawnServer
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_SpawnServer

//! Making a world, id's `SV_SpawnServer`, in three calls: [`World::prepare`] sets up the server
//! with the map's collision and settings, [`World::spawn_map`] spawns the map's entities, and
//! [`World::settle`] runs the two frames in which they drop to the floor.

use std::collections::{BTreeMap, BTreeSet};

use qc_builtins::EngineState;
use qc_builtins::engine_state::{EngineProfile, EngineStrings, LevelState, SetString, Starting};
use qc_builtins::fte::ProgramKind;
use qc_builtins::fte::extensions::Logic;
use qc_builtins::fte::system::Host;
use qc_builtins::hexen2_strings::HostStrings;
use qc_builtins::info::InfoTable;
use qc_builtins::localization::Localization;
use qc_edict::EdictCapacity;
use qc_progs::{Game, OpcodeSet, Progs};
use qc_types::Slot;
use qc_vm::{Machine, ServerState};
use qs_bsp::Bsp;
use qs_bytes::crc::crc_block;
use qs_vfs::GameEdition;

use super::quakeworld::{Cheats, Files, Reconnect};
use super::spawner::{SpawnWatch, Spawner};
use super::{HostCommand, HostState, KeyFocus, SpawnParms, World, WorldError, map_entities};
use crate::clients::{ClientId, Clients, MaxPlayers};
use crate::console::{CommandLine, ConsoleKind};
use crate::messages::{ProgsCrc, ServerMessages};
use crate::physics::MoveType;
use crate::physics::quakeworld::{ModelChecks, QuakeWorldServer};
use crate::protocol::{Protocol, ProtocolVersion};
use crate::rerelease::BuiltinTable;
use crate::server::{ModelFiles, Server};
use crate::settings::MAX_EDICTS;
use crate::spawn::{self, Deathmatch, Hexen2Play, Inhibit, LoadError, PlayerClass, ftoi};

/// `info_mask2 = 0x80000000` for a new deathmatch, `Host_Map_f` (H2-13.14).
const H2_DEATHMATCH_OBJECTIVES: u32 = 0x8000_0000;
/// `MAP_START_TIME` (EDICT-8.1): the server's clock while the map's entities spawn.
const MAP_START_TIME: f64 = 1.0;
/// `SOLID_BSP` (EDICT-10.3): the world is solid.
pub(crate) const SOLID_BSP: f32 = 4.0;
/// `EDICT_SETTLE_FRAMETIME`: the two frames the server runs before play (EDICT-8.9).
const SETTLE_FRAMETIME: f64 = 0.1;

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
    /// Whose virtual machine runs the progs, which a reload keeps: the game's own by default, or
    /// FTEQW's for a program built for it (FTEVM-1.1).
    pub opcodes: OpcodeSet,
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
    /// The files that a program under FTEQW reads and writes (FTEBI-11); none by default.
    pub system: Host,
    /// What FTEQW's host knows of the game before the level starts.
    pub fteqw: FteqwStart,
}

/// What FTEQW's host gives a level of the game that it found in the base directory (FS-7).
#[derive(Clone, Debug, Default)]
pub struct FteqwStart {
    /// The file that the level's program is in; `progs.dat` or `qwprogs.dat` by default.
    pub program: Option<String>,
    /// Who gives the settings that differ from one game to the next.
    pub starting: Starting,
    /// The commands of the game's manifest that follow its `default.cfg`.
    pub after_defaults: Vec<u8>,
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

/// The map's entities a prepared world spawns, with the deathmatch and skill they are chosen
/// at (EDICT-8.4, DIFF-3.5).
#[derive(Clone)]
pub(super) struct PendingSpawn {
    /// The entity lump's text.
    pub(super) entities: Vec<u8>,
    /// What the spawn frees by the settings (EDICT-8.4, QW-7.2). `None` under FTEQW, which
    /// reads the settings as it spawns (FTEBI-49.6).
    inhibit: Option<Inhibit>,
}

/// The kind of game a level is played as, from the settings (EDICT-11.4).
struct GameRules {
    /// Which of the map's entities are left out; `None` under FTEQW.
    inhibit: Option<Inhibit>,
    /// The program's `deathmatch` global.
    deathmatch: f32,
    /// The program's `coop` global.
    coop: f32,
}

impl World {
    /// The world of the map `map` before its entities spawn: the world's fields and the
    /// globals (EDICT-4.1, EDICT-11.4), the entities kept for [`World::spawn_map`]. A host
    /// keeps a clone of it to go on from a stop in the spawning (WORLD-9.7).
    ///
    /// # Errors
    ///
    /// [`WorldError::Progs`] when the progs cannot back an edict store.
    pub fn prepare(
        progs: &Progs<'_>,
        map: &str,
        bsp: &Bsp<'_>,
        files: ModelFiles,
        mut options: LoadOptions,
    ) -> Result<Self, WorldError> {
        let machine = Machine::with_opcodes(
            progs,
            options.maxplayers.get(),
            EdictCapacity::ID,
            options.opcodes,
        )
        .map_err(|e| WorldError::Progs(e.to_string()))?;
        let game = machine.edicts().layout().game();
        let model_checks = match game {
            Game::Quake | Game::Hexen2 => ModelChecks::default(),
            Game::QuakeWorld => ModelChecks::read(&files)?,
        };
        let host = options
            .host
            .take()
            .unwrap_or_else(|| HostState::at_start(game, &options));
        let objectives = host.objectives;
        let quakeworld = QuakeWorldServer {
            files: core::mem::take(&mut options.files),
            ..host.quakeworld.clone()
        };
        let mut world = Self::with_machine(machine, progs, (map, bsp), files, host, &mut options);
        // QW-15.2: the last level's game directory, under the host's base directory, which the
        // startup text's `gamedir` may change.
        world.server.quakeworld.gamedir = quakeworld.gamedir.clone().under(options.basedir);
        world.run_startup(progs, options.startup);
        let cvars = &mut world.server.builtins.engine_mut().cvars;
        for (name, value) in &options.settings {
            cvars.create(name, value);
            cvars.set(name, value);
        }
        match world.server.builtins.engine().profile {
            EngineProfile::Id | EngineProfile::VkQuake => {}
            EngineProfile::Fteqw => {
                let mut call = world.call(progs);
                call.start_programs().map_err(WorldError::Frame)?;
                match game {
                    Game::Hexen2 => call.add_hexen2_stats().map_err(WorldError::Frame)?,
                    Game::Quake | Game::QuakeWorld => {}
                }
            }
        }
        let rules = world.game_rules(objectives);
        world.make_room(options.room);
        // H2-13.6: whether the Demoness may be chosen.
        world.server.messages.hexen2.mission_pack = options.edition.mission_pack();
        world.map_text = match world.server.builtins.engine().profile {
            EngineProfile::Id | EngineProfile::VkQuake => {
                world.entity_text(bsp, options.external_entities.as_deref())
            }
            EngineProfile::Fteqw => {
                let file = world.call(progs).entity_file(map);
                file.unwrap_or_else(|| bsp.entities().to_vec())
            }
        };
        world.set_world_fields();
        world.set_level_globals(&rules);
        match game {
            Game::QuakeWorld => world.start_quakeworld_level(progs, bsp, quakeworld, model_checks),
            Game::Quake | Game::Hexen2 => {}
        }
        world.pending_spawn = Some(PendingSpawn {
            entities: world.map_text.clone(),
            inhibit: rules.inhibit,
        });
        Ok(world)
    }

    /// The server of the map `map`, with what `host` kept from the last level, and nothing run.
    fn with_machine(
        mut machine: Machine,
        progs: &Progs<'_>,
        (map, bsp): (&str, &Bsp<'_>),
        files: ModelFiles,
        host: HostState,
        options: &mut LoadOptions,
    ) -> Self {
        let game = machine.edicts().layout().game();
        let submodels = bsp.models.len().saturating_sub(1);
        let mut engine = EngineState::new(map, submodels, 0);
        engine.strings = EngineStrings::for_opcodes(options.opcodes);
        // MOVE-6.3, PHYS-12.3: the last level's random state and settings go on.
        engine.rng = host.rng;
        engine.cvars = host.cvars;
        engine.command_buffer = host.buffer;
        engine.clock = MAP_START_TIME;
        engine.server_active = false;
        engine.clients_active = vec![false; options.maxplayers.get()];
        engine.profile = options.profile;
        match options.profile {
            EngineProfile::Id | EngineProfile::VkQuake => {}
            EngineProfile::Fteqw => {
                let logic = Logic::of(progs, game);
                engine.cvars.start_as(options.fteqw.starting);
                engine.start_fteqw(ProgramKind::Server(game), game, logic);
                engine.fte.host = options.system.clone();
                if let Some(program) = options.fteqw.program.take() {
                    engine.fte.program = program;
                }
                machine.name_builtins(progs, |name| {
                    u32::try_from(engine.fte.numbers.map_named(name)?).ok()
                });
            }
        }
        // RRE-1.6: QuakeSpasm loads the file when the host starts, before any map spawns.
        engine.localization = core::mem::take(&mut options.localization);
        // H2-6.1: `Host_LoadStrings ();` after the progs, for each new map.
        engine.host_strings = core::mem::take(&mut options.host_strings);
        // FS-4.5: `registered`, 0 until `COM_CheckRegistered` finds the full game. H2-8.7:
        // Hexen II's `registered` and `oem`, registered at 0 (H2-2.5), which `FS_Init` sets.
        for (name, value) in options.edition.settings() {
            if !engine.cvars.set(name, value) {
                engine.cvars.create(name, value);
            }
        }
        let crc = ProgsCrc {
            header: progs.header().crc,
            file: crc_block(progs.bytes()),
        };
        let clients = Clients::new(options.maxplayers, game);
        let messages = ServerMessages::new(bsp, crc, game);
        let table = options.builtins;
        let mut server = Server::new(engine, map, bsp, files, table, clients, messages);
        server.aliases = host.aliases;
        server.fteqw.after_defaults = core::mem::take(&mut options.fteqw.after_defaults);
        Self {
            machine,
            server,
            focus: KeyFocus::Game,
            pending_host: None,
            bot_changes: Vec::new(),
            console_client: ClientId::FIRST,
            console_kind: ConsoleKind::Host,
            local_userinfo: BTreeMap::new(),
            local_consoles: host.local_consoles,
            client_commands: Vec::new(),
            command_line: core::mem::take(&mut options.command_line),
            search_path: core::mem::take(&mut options.search_path),
            packed_files: core::mem::take(&mut options.packed_files),
            carried: options.carried.take(),
            map: map.to_owned(),
            startspot: options.startspot.take().unwrap_or_default(),
            // H2-16.7: the hub's levels and clients stay in the user directory between levels.
            hub: host.hub,
            arriving: None,
            map_entities: map_entities::MapEntities::default(),
            pending_spawn: None,
            map_text: Vec::new(),
            protocol: host.protocol,
            reconnect: Reconnect::NotDue,
        }
    }

    /// Runs the host's startup text (INPUT-3.7). It goes before the buffer's rest and runs before
    /// the map's settings are read, as `Host_Init`'s `Cbuf_InsertText ("exec quake.rc\n")` does.
    fn run_startup(&mut self, progs: &Progs<'_>, startup: Vec<u8>) {
        if startup.is_empty() {
            return;
        }
        let engine = self.server.builtins.engine_mut();
        let rest = core::mem::replace(&mut engine.command_buffer, startup);
        engine.command_buffer.push(b'\n');
        engine.command_buffer.extend_from_slice(&rest);
        self.execute_console(progs);
        // INPUT-3.7: the map being loaded is `stuffcmds`' `+map`, which comes after the
        // text, so a level command in it is passed over; `quit` still waits for the host.
        while self
            .pending_host
            .take_if(|command| *command != HostCommand::Quit)
            .is_some()
        {
            self.execute_console(progs);
        }
    }

    /// The kind of game the settings ask for. The settings that contradict it are put right, as
    /// the server does. `objectives` are Hexen II's, kept from the last level.
    fn game_rules(&mut self, objectives: Option<[u32; 2]>) -> GameRules {
        let game = self.game();
        let engine = self.server.builtins.engine_mut();
        let setting = |name: &str| engine.cvars.value(name).unwrap_or(0.0);
        match engine.profile {
            EngineProfile::Id | EngineProfile::VkQuake => {}
            // FTEBI-49.2: the settings stay as they are, and `coop` goes before `deathmatch`.
            EngineProfile::Fteqw => {
                let (coop, deathmatch) = (setting("coop"), setting("deathmatch"));
                if let Some(masks) = objectives {
                    engine.objectives.set_masks(masks);
                }
                return GameRules {
                    inhibit: None,
                    deathmatch: if coop == 0.0 { deathmatch } else { 0.0 },
                    coop,
                };
            }
        }
        match game {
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
                GameRules {
                    inhibit: Some(Inhibit::Hexen2 { play, skill }),
                    deathmatch,
                    coop,
                }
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
                GameRules {
                    inhibit: Some(inhibit),
                    deathmatch,
                    coop,
                }
            }
            // QW-7.1: QuakeWorld's server has no skill or coop and sets no such globals.
            Game::QuakeWorld => GameRules {
                inhibit: Some(Inhibit::QuakeWorld),
                deathmatch: 0.0,
                coop: 0.0,
            },
        }
    }

    /// Makes room for the edicts and the precache lists, in the protocol the level is played
    /// under (EDICT-1.10, LIMIT-6.3): nothing has been spawned or precached yet.
    fn make_room(&mut self, room: Option<Room>) {
        // NET-6.11: `SV_SpawnServer`'s `sv.protocol = sv_protocol;`; H2-13.1: a Hexen II
        // server speaks only its own.
        let protocol = match self.game() {
            Game::Hexen2 => Protocol::HEXEN2,
            Game::Quake | Game::QuakeWorld => Protocol::new(self.protocol, Protocol::RMQ.flags()),
        };
        self.server.set_protocol(protocol);
        let room = room.unwrap_or_else(|| self.engine_room());
        self.machine.edicts_mut().grow(room.edicts);
        let engine = self.server.builtins.engine_mut();
        engine.precache_room = room.precaches;
        if let Some(styles) = room.light_styles {
            engine.set_lightstyle_room(styles);
        }
    }

    /// The text the map's entities are read from (BSP-19.1): QuakeSpasm's `Mod_LoadEntities`
    /// takes the `.ent` file's, `external`, read as the C string `ED_LoadFromFile` parses, while
    /// `external_ents` is set; QuakeWorld's server and Hexen II's read the lump alone.
    fn entity_text(&self, bsp: &Bsp<'_>, external: Option<&[u8]>) -> Vec<u8> {
        let used = self.setting("external_ents").unwrap_or(0.0) != 0.0;
        match (self.game(), external) {
            (Game::Quake, Some(text)) if used => {
                text.split(|&byte| byte == 0).next().unwrap_or_default()
            }
            (Game::Quake | Game::QuakeWorld | Game::Hexen2, _) => bsp.entities(),
        }
        .to_vec()
    }

    /// The world's own edict, number 0 (EDICT-4.1).
    fn set_world_fields(&mut self) {
        let model = self.make_string(format!("maps/{}.bsp", self.map).into_bytes());
        // QW-4.2: `ent->v.model = PR_SetString(sv.worldmodel->name);`, then `mapname`'s.
        let strings = &mut self.server.builtins.engine_mut().strings;
        strings.pr_set_string(SetString::WorldModel);
        strings.pr_set_string(SetString::MapName);
        self.set_system_field(0, "model", Slot::from_i32(model));
        self.set_system_field(0, "modelindex", Slot::from_f32(1.0));
        self.set_system_field(0, "solid", Slot::from_f32(SOLID_BSP));
        self.set_system_field(0, "movetype", Slot::from_f32(MoveType::Push.to_float()));
    }

    /// The globals the program reads of the level (EDICT-11.4).
    fn set_level_globals(&mut self, rules: &GameRules) {
        let mapname = self.make_string(self.map.clone().into_bytes());
        self.set_global("mapname", Slot::from_i32(mapname));
        // PHYS-10.4: `pr_global_struct->serverflags = svs.serverflags`, 0 for a new game.
        let serverflags = self
            .carried
            .as_ref()
            .map_or(Slot::from_f32(0.0), |c| c.serverflags);
        self.set_global("serverflags", serverflags);
        self.set_global("time", Slot::from_f32(1.0));
        // EDICT-11.4: `deathmatch` and `coop` from the settings (DIFF-3.4).
        self.set_global("deathmatch", Slot::from_f32(rules.deathmatch));
        self.set_global("coop", Slot::from_f32(rules.coop));
        match self.game() {
            Game::Hexen2 => {
                // H2-13.8: `*sv_globals.randomclass = randomclass.value;`.
                let randomclass = self.setting("randomclass").unwrap_or(0.0);
                self.set_global("randomclass", Slot::from_f32(randomclass));
                // H2-13.19: `PR_LoadProgs`'s "`*sv_globals.cl_playerclass =
                // cl_playerclass.value;`", for a progs that has the global.
                let playerclass = self.setting("_cl_playerclass").unwrap_or(0.0);
                self.set_global("cl_playerclass", Slot::from_f32(playerclass));
                // H2-16.1: `*sv_globals.startspot = PR_SetEngineString(sv.startspot);`.
                match self.server.builtins.engine().profile {
                    EngineProfile::Id | EngineProfile::VkQuake => {
                        let startspot = self.make_string(self.startspot.clone().into_bytes());
                        self.set_global("startspot", Slot::from_i32(startspot));
                    }
                    // FTEBI-49.9: the global gets its value once the level has started.
                    EngineProfile::Fteqw => {}
                }
            }
            Game::Quake | Game::QuakeWorld => {}
        }
    }

    /// QuakeWorld's server goes on from the last level, `last`, its clocks and its clients kept
    /// (QW-7.1, QW-22.4).
    fn start_quakeworld_level(
        &mut self,
        progs: &Progs<'_>,
        bsp: &Bsp<'_>,
        last: QuakeWorldServer,
        model_checks: ModelChecks,
    ) {
        // QW-15.2: the game directory as the startup text left it.
        let gamedir = core::mem::take(&mut self.server.quakeworld.gamedir);
        // QW-7.1: `svs.spawncount++`, from 0 on a new server.
        self.server.quakeworld = QuakeWorldServer {
            model_checks,
            map_checksums: bsp.map_checksums(),
            gamedir,
            ..last.next_level()
        };
        // QW-22.4: the clients go on in their slots; the parms stay for `restart`.
        let kept = self
            .carried
            .as_mut()
            .and_then(|parms| parms.kept.take_quake_world());
        if let Some(kept) = kept {
            self.keep_clients(*kept);
        }
        // QW-9.4: `PR_LoadProgs`'s `sprintf (num, "%i", CRC_Block ((byte *)progs,
        // com_filesize));`, the progs file's CRC in the serverinfo's `*progs`.
        let crc = crc_block(progs.bytes()).to_string();
        let engine = self.server.builtins.engine_mut();
        let high = engine.cvars.high_chars();
        let _refused = engine.cvars.info_mut().set_value_for_star_key(
            InfoTable::Server,
            b"*progs",
            crc.as_bytes(),
            high,
        );
        engine.sync_info_buffers();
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
        if let Some(debugger) = &mut self.server.debugger {
            debugger.begin_frame();
        }
        // QW-9.4: `sv.state = ss_loading;`, from which a serverinfo setting's change is sent.
        self.server.builtins.engine_mut().level = LevelState::Begun;
        match self.server.builtins.engine().profile {
            EngineProfile::Id | EngineProfile::VkQuake => {}
            EngineProfile::Fteqw => {
                let startspot = self.startspot.clone();
                let mut call = self.call(progs);
                call.tell_level(startspot.as_bytes());
                call.start_level()
                    .map_err(|error| WorldError::Spawn(LoadError::Run(error)))?;
            }
        }
        // QW-7.1: QuakeWorld's server runs `StartFrame` before the entities spawn.
        match self.game() {
            Game::QuakeWorld => {
                self.call(progs)
                    .prog_start_frame()
                    .map_err(|error| WorldError::Spawn(LoadError::Run(error)))?;
            }
            Game::Quake | Game::Hexen2 => {}
        }
        let spawned = match pending.inhibit {
            Some(inhibit) => {
                let mut spawner = Spawner {
                    world: self,
                    progs,
                    state: ServerState::Loading,
                    watch: SpawnWatch::Debugger,
                };
                spawn::load_from_file(&mut spawner, &pending.entities, inhibit)
            }
            None => self.call(progs).spawn_entities(&pending.entities),
        }
        .map_err(WorldError::Spawn)?;
        self.map_entities = map_entities::MapEntities::loaded(self, &spawned);
        self.server.builtins.engine_mut().server_active = true;
        Ok(())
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
        let clients = self.server.clients.active();
        let game = self.game();
        let mut call = self.call(progs);
        // FTEBI-30.1: under FTEQW the level still loads.
        match call.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => {}
            EngineProfile::Fteqw => call.server.builtins.engine_mut().server_active = false,
        }
        for _ in 0..2 {
            // FTEBI-14.2: FTE's `realtime += 0.1;`.
            call.server.builtins.engine_mut().fte.realtime += SETTLE_FRAMETIME;
            match game {
                Game::Quake | Game::Hexen2 => call.physics(SETTLE_FRAMETIME, &clients),
                // QW-7.3: QuakeWorld's physics take their time from its clock.
                Game::QuakeWorld => match call.profile() {
                    EngineProfile::Id | EngineProfile::VkQuake => call.physics_quakeworld(),
                    EngineProfile::Fteqw => call.settle_frame(SETTLE_FRAMETIME),
                },
            }
            .map_err(WorldError::Frame)?;
        }
        match call.profile() {
            EngineProfile::Id | EngineProfile::VkQuake => {}
            EngineProfile::Fteqw => call.keep_level_moves(),
        }
        // QW-7.3: then the level's movement settings.
        match game {
            Game::QuakeWorld => {
                call.set_move_vars();
            }
            Game::Quake | Game::Hexen2 => {}
        }
        call.create_baselines().map_err(WorldError::Frame)?;
        call.server.builtins.engine_mut().server_active = true;
        // QW-9.4: the level's name in the serverinfo once it has spawned, `Info_SetValueForKey
        // (svs.info, "map", sv.name, MAX_SERVERINFO_STRING);`.
        let profile = self.server.builtins.engine().profile;
        match (game, profile) {
            (Game::QuakeWorld, _) | (Game::Quake | Game::Hexen2, EngineProfile::Fteqw) => {
                let cvars = &mut self.server.builtins.engine_mut().cvars;
                let high = cvars.high_chars();
                let _refused = cvars.info_mut().set_value_for_key(
                    InfoTable::Server,
                    b"map",
                    self.map.as_bytes(),
                    high,
                );
                self.server.builtins.engine_mut().sync_info_buffers();
            }
            (Game::Quake | Game::Hexen2, EngineProfile::Id | EngineProfile::VkQuake) => {}
        }
        match profile {
            EngineProfile::Id | EngineProfile::VkQuake => {}
            EngineProfile::Fteqw => {
                let startspot = self.startspot.clone();
                self.call(progs).level_started(&startspot);
            }
        }
        // QW-22.5: `SV_Map_f`'s `SV_BroadcastCommand ("reconnect\n");` once the level spawned.
        if core::mem::take(&mut self.reconnect) == Reconnect::Due {
            self.call(progs)
                .broadcast_command(b"reconnect\n")
                .map_err(WorldError::Frame)?;
        }
        Ok(())
    }

    /// What the game and the protocol this world is played under have room for (NET-6.12): a
    /// Quake server speaking one of QuakeSpasm's protocols has QuakeSpasm's counts, any other
    /// its own engine's (EDICT-1.4, LIMIT-6.2, QW-2.1, H2-4.8).
    fn engine_room(&self) -> Room {
        let engine = self.server.builtins.engine();
        match self.game() {
            Game::Quake => Room {
                edicts: self
                    .protocol
                    .edict_room(engine.cvars.value(MAX_EDICTS).unwrap_or(0.0)),
                precaches: match engine.profile {
                    EngineProfile::Id => self.protocol.precache_room(),
                    EngineProfile::VkQuake | EngineProfile::Fteqw => None,
                },
                light_styles: None,
            },
            Game::QuakeWorld | Game::Hexen2 => Room::default(),
        }
    }
}
