// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_main.c, SV_SaveSpawnparms
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_ccmds.c, SV_Map_f
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/hexen2/sv_main.c, SV_SaveSpawnparms

//! What goes from one level to the next. The players' [`SpawnParms`] are what the QuakeC program
//! keeps of each player, such as its weapons. The [`HostState`] is what the engine keeps whatever
//! the level, such as the settings. The host takes both from the old world and gives them to the
//! new one in its [`LoadOptions`].

use std::collections::BTreeMap;

use qc_builtins::engine_state::{Cvars, Rng};
use qc_builtins::files::Files;
use qc_builtins::fte::FteState;
use qc_builtins::info::InfoTable;
use qc_builtins::system::{Host, System};
use qc_progs::{Game, GameProfile, Progs};
use qc_types::Slot;

use super::hub::Hub;
use super::quakeworld::{Cheats, KeptClients};
use super::{LoadOptions, World, WorldError};
use crate::clients::{ClientId, ClientParms, ClientSlot, NUM_SPAWN_PARMS};
use crate::console::LocalConsole;
use crate::physics::quakeworld::QuakeWorldServer;
use crate::protocol::ProtocolVersion;
use crate::server::Life;
use crate::settings::{
    FTE_SERVERINFO, QUAKEWORLD_SERVERINFO, QUAKEWORLD_VERSION, registered_settings, saved_settings,
};

/// The random source's first state (MOVE-6.1).
const RANDOM_SEED: u32 = 1;

/// What lives in id's engine for the whole process, not one level: the C library's random
/// state and the settings (MOVE-6.3, PHYS-12.3). [`World::host_state`] takes it from one level
/// for the next.
#[derive(Clone, Debug, PartialEq)]
pub struct HostState {
    /// The random source, `rand()`'s state.
    pub(super) rng: Rng,
    /// The settings.
    pub(super) cvars: Cvars,
    /// The console's text not yet run and its aliases (PHYS-13.6).
    pub(super) buffer: Vec<u8>,
    pub(super) aliases: Vec<(String, String)>,
    /// The other local players' consoles (NET-7.12).
    pub(super) local_consoles: BTreeMap<ClientId, LocalConsole>,
    /// `sv_protocol` (NET-6.11).
    pub(super) protocol: ProtocolVersion,
    /// QuakeWorld's server clocks and `svs.spawncount` (QW-7.1).
    pub(super) quakeworld: QuakeWorldServer,
    /// Hexen II's levels and clients kept between the levels of a unit (H2-16.7).
    pub(super) hub: Hub,
    /// Hexen II's `info_mask` and `info_mask2`, host globals a level change keeps; `None`
    /// for a new game, whose `Host_Map_f` sets them (H2-13.14, H2-16.8).
    pub(super) objectives: Option<[u32; 2]>,
    /// The game's files (BUILTIN-18.52, FTEBI-11).
    pub(super) system: Host,
    /// What outlives a program that FTEQW runs (FTEBI-7.6).
    pub(super) fte: FteState,
}

impl HostState {
    /// The host as it starts, for a new game: every setting at its default, and the random
    /// source at its first state, or at a scenario's seed (MOVE-6.1, SCN-1.3).
    pub(super) fn at_start(game: Game, options: &LoadOptions) -> Self {
        // PHYS-12.1: the server's and the host's settings, with id's defaults; QW-7.6:
        // QuakeWorld's server's instead of Quake's.
        let mut cvars = Cvars::of(options.profile);
        match game {
            Game::QuakeWorld => {
                register_serverinfo(&mut cvars, options.profile);
                // QW-23.4: `Info_SetValueForStarKey (svs.info, "*cheats", "ON",
                // MAX_SERVERINFO_STRING);`.
                if options.cheats == Cheats::Allowed {
                    let high = cvars.high_chars();
                    let _refused = cvars.info_mut().set_value_for_star_key(
                        InfoTable::Server,
                        b"*cheats",
                        b"ON",
                        high,
                    );
                }
            }
            Game::Quake | Game::Hexen2 => {}
        }
        for (name, value) in registered_settings(options.profile) {
            cvars.create(name, value);
        }
        for name in saved_settings(options.profile) {
            cvars.save(name);
        }
        if options.profile.starts_as_fte() {
            for name in FTE_SERVERINFO {
                if cvars.server_info_name(name).is_none() {
                    cvars.tell_clients(name);
                }
            }
        }
        Self {
            rng: Rng::new(options.seed.unwrap_or(RANDOM_SEED)),
            cvars,
            buffer: Vec::new(),
            aliases: Vec::new(),
            local_consoles: BTreeMap::new(),
            // NET-6.11: `-protocol` when the host starts; a later level keeps the console's.
            protocol: options.protocol,
            // QW-23.4: `if (COM_CheckParm ("-cheats")) sv_allow_cheats = true;`.
            quakeworld: QuakeWorldServer {
                cheats: options.cheats,
                ..QuakeWorldServer::default()
            },
            hub: Hub::default(),
            objectives: None,
            system: Host::default(),
            fte: FteState::default(),
        }
    }

    /// The text of the setting `name`, `None` when there is none.
    #[must_use]
    pub fn setting(&self, name: &str) -> Option<&str> {
        self.cvars.text(name)
    }

    /// The game directory QuakeWorld's `gamedir` last added, which the next level's search path
    /// has after `id1` and `qw`; `None` for QuakeWorld's own (QW-15.2).
    #[must_use]
    pub fn quake_world_gamedir(&self) -> Option<&str> {
        self.quakeworld.gamedir.added()
    }
}

/// What a program had open when [`World::end_program`] ended it: its files, and FTE's stores.
#[derive(Clone, Debug)]
pub struct OpenProgram {
    files: Files,
    fte: FteState,
}

/// What `SV_SaveSpawnparms` keeps across a level change: `serverflags`, "for cross level
/// information (sigils)", and each active client's `parm1` to `parm16` after
/// `SetChangeParms` (PHYS-10.4, NET-7.8).
#[derive(Clone, Debug, PartialEq)]
pub struct SpawnParms {
    pub(super) serverflags: Slot,
    /// Each slot's parms, `None` for a slot that was not active.
    pub(super) clients: Vec<Option<ClientParms>>,
    /// What the game's server keeps beside the parms (QW-22.4).
    pub(super) kept: KeptLevel,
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
        self.of_client(id).map(ClientParms::floats)
    }

    /// What client `id` carries.
    pub(super) fn of_client(&self, id: ClientId) -> Option<&ClientParms> {
        self.clients.get(id.slot())?.as_ref()
    }

    /// The place of what client `id` carries.
    pub(super) fn slot_mut(&mut self, id: ClientId) -> Option<&mut Option<ClientParms>> {
        self.clients.get_mut(id.slot())
    }

    /// `serverflags` as a float.
    #[must_use]
    pub fn serverflags(&self) -> f32 {
        self.serverflags.as_f32()
    }
}

/// QW-9.4: the serverinfo settings of `profile`, QuakeWorld's, created first, in
/// `SV_InitLocal`'s order, each into `svs.info`; then the version, `*version`.
fn register_serverinfo(cvars: &mut Cvars, profile: GameProfile) {
    for name in QUAKEWORLD_SERVERINFO {
        let value = registered_settings(profile)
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
    /// The random state and the settings, for the next level's [`LoadOptions::host`]
    /// (MOVE-6.3, PHYS-12.3).
    #[must_use]
    pub fn host_state(&self) -> HostState {
        let engine = self.server.builtins.engine();
        HostState {
            rng: engine.rng,
            cvars: engine.cvars.clone(),
            buffer: engine.command_buffer.clone(),
            aliases: self.server.aliases.clone(),
            local_consoles: self.local_consoles.clone(),
            protocol: self.protocol,
            quakeworld: self.server.quakeworld.clone(),
            hub: self.hub.clone(),
            objectives: Some(engine.objectives.masks()),
            system: engine.host.clone(),
            fte: engine.fte.lasting(),
        }
    }

    /// The level's program ends: what it has open is closed (BUILTIN-18.53, FTEBI-11.7). `host`,
    /// taken from this level before, has the files and the table that it leaves. The result is for
    /// [`World::resume_program`], when no other level loads.
    pub fn end_program(&mut self, host: &mut HostState) -> OpenProgram {
        let engine = self.server.builtins.engine();
        let open = OpenProgram {
            files: engine.files.clone(),
            fte: engine.fte.clone(),
        };
        self.close_program();
        let engine = self.server.builtins.engine();
        // The program may have changed these as it was told that the level ends.
        host.rng = engine.rng;
        host.cvars.clone_from(&engine.cvars);
        host.buffer.clone_from(&engine.command_buffer);
        host.aliases.clone_from(&self.server.aliases);
        host.system = engine.host.clone();
        host.fte = engine.fte.lasting();
        open
    }

    /// The level goes on after all: its program has again what it had open.
    pub fn resume_program(&mut self, open: OpenProgram) {
        let engine = self.server.builtins.engine_mut();
        engine.files = open.files;
        engine.fte = open.fte;
        if engine.server_active {
            self.server.fte.life = Life::Runs;
        }
    }

    /// Tells the program that its level ends, once (FTEBI-38.9). A host calls this before
    /// [`World::end_program`] and [`World::shut_down_server`]. A level that is still loading ends
    /// too. No breakpoint stops the program here, because nothing can go on from it.
    pub fn tell_level_ends(&mut self, progs: &Progs<'_>) {
        let told = self.without_debugger(|world| world.call(progs).program_ends());
        if let Err(error) = told {
            self.print(format!("{}\n", error.message()));
        }
    }

    /// The level never ran, so its program is not told that it ends.
    pub fn forget_level(&mut self) {
        self.server.fte.life = Life::Over;
    }

    /// Runs `f` with no breakpoint to stop at.
    pub(crate) fn without_debugger<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let debugger = self.server.debugger.take();
        let given = f(self);
        self.server.debugger = debugger;
        given
    }

    /// The host's side of the builtins that read and write files.
    #[must_use]
    pub fn system(&self) -> &dyn System {
        self.server.builtins.engine().host.system()
    }

    /// Closes what the level's program has open, as its end does.
    pub fn close_program(&mut self) {
        let engine = self.server.builtins.engine_mut();
        engine.end_program(&self.machine);
        let printed = core::mem::take(&mut engine.console);
        self.print(printed);
    }

    /// The parms the clients entered this level with, `None` in a new game, which `restart`
    /// keeps (PHYS-10.6). FTE's `restart` keeps its clients as they are, in a new game too, and
    /// runs nothing of the program's (FTEBI-50.5).
    pub fn carried(&mut self) -> Option<SpawnParms> {
        if !self.profile().starts_as_fte() {
            return self.carried.clone();
        }
        let waiting = self.carried.as_ref();
        let clients = self.server.clients.iter().map(|(id, slot)| {
            if slot.is_active() {
                return Some(slot.staying_parms());
            }
            // It has not come back from the last level yet.
            waiting.and_then(|parms| parms.of_client(id)).cloned()
        });
        Some(SpawnParms {
            clients: clients.collect(),
            serverflags: waiting.map_or(Slot::from_f32(0.0), |parms| parms.serverflags),
            kept: match self.game() {
                Game::Quake | Game::Hexen2 => KeptLevel::from(self.game()),
                Game::QuakeWorld => self.reconnecting_clients(),
            },
        })
    }

    /// FTE's `changelevel . .`: a program with `ClientReEnter` has each player back on the restarted
    /// level as it is now (FTEBI-50.5).
    pub fn keep_players(&mut self, progs: &Progs<'_>) {
        let mut call = self.call(progs);
        for id in call.server.clients.max().ids() {
            let slot = call.server.clients.get(id);
            if !slot.is_some_and(ClientSlot::is_spawned) {
                continue;
            }
            let player = call.leaving_player(id);
            if let Some(slot) = call.server.clients.get_mut(id) {
                slot.spawn_parms.player = player;
            }
        }
    }

    /// `SV_SaveSpawnparms`: `serverflags`, then for each active client, with `self` its edict,
    /// `SetChangeParms` and its `parm1` to `parm16`, for the next level's
    /// [`LoadOptions::carried`]; a slot not active carries nothing (PHYS-10.4, NET-7.8).
    /// QuakeWorld's takes each spawned client's and keeps every slot (QW-22.3, QW-22.4). FTE's
    /// changes nothing for a client that is not in the game yet (FTEBI-50.3).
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
        let is_ftes = self.profile().starts_as_fte();
        let active = self.server.clients.active();
        let mut call = self.call(progs);
        let serverflags = call.global("serverflags");
        let mut clients = Vec::with_capacity(active.len());
        for (id, active) in call.server.clients.max().ids().zip(active) {
            // `if (!host_client->active) continue;`
            if !active {
                clients.push(None);
                continue;
            }
            let slot = call.server.clients.get(id);
            if let Some(slot) = slot.filter(|slot| is_ftes && !slot.is_spawned()) {
                clients.push(Some(slot.staying_parms()));
                continue;
            }
            let parms = call.changed_parms(id).map_err(WorldError::Frame)?;
            clients.push(Some(parms));
        }
        Ok(SpawnParms {
            serverflags,
            clients,
            kept: KeptLevel::from(self.game()),
        })
    }
}
