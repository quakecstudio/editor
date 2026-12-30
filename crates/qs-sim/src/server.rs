// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! What the server holds while a level runs ([`Server`]), and what the engine's own code can do
//! with it while it runs ([`ServerCall`], in `call.rs`).

use std::rc::Rc;

use qc_builtins::engine_state::{ModelBounds, Overflow, Precache};
use qc_builtins::fte::MapOrigin;
use qc_builtins::{BaseBuiltins, EngineProfile, EngineState};
use qc_progs::Game;
use qc_vm::ServerState;
use qs_bsp::{Bsp, BspVersion, Submodel};

use crate::clients::Clients;
use crate::collision::Collision;
use crate::debug::{Debugger, Profile};
use crate::fteqw::{FteServer, Models};
use crate::messages::{ServerMessages, Vis};
use crate::physics::Sound;
use crate::physics::quakeworld::QuakeWorldServer;
use crate::protocol::Protocol;
use crate::rerelease::BuiltinTable;
use crate::world::Tracer;

mod call;

pub(crate) use call::{FL_ONGROUND, ServerCall, Vm, field_slot};

/// Reads a model file the progs precaches, such as `maps/b_bh25.bsp`.
pub type ModelFiles = Rc<dyn Fn(&str) -> Option<Vec<u8>>>;

/// A running level's server, id's `server_t sv` and the `server_static_t svs` beside it:
/// everything the engine keeps outside the QuakeC program's own memory, which is the
/// [`Machine`](qc_vm::Machine)'s. The program reaches it through the builtins it calls.
#[derive(Clone)]
pub struct Server {
    /// The builtins that need no map, and the engine state they keep: the clock, the settings,
    /// the precache lists, the random source. [`Server`] itself answers the
    /// builtins that need the map.
    pub(crate) builtins: BaseBuiltins,
    /// The client slots, id's `svs.clients` (NET-7.1).
    pub(crate) clients: Clients,
    /// The world's collision.
    pub(crate) collision: Collision,
    /// The sounds the server started, oldest first (PHYS-4.4, PHYS-5.1).
    pub(crate) sounds: Vec<Sound>,
    /// What the server has to say, before it goes to each client (NET-1 to NET-5).
    pub(crate) messages: ServerMessages,
    /// id's table, or the rerelease's with its builtins 79 to 92 (RRE-4.2).
    pub(crate) table: BuiltinTable,
    /// The debugger, the frames' runs' observer when a host debugs (WORLD-9).
    pub(crate) debugger: Option<Debugger>,
    /// The recorder of a firing, lent to the frames' runs' observer as the debugger is
    /// (FIRE-2).
    pub(crate) tracer: Option<Tracer>,
    /// The statements each function has run since `profile` last printed, id's
    /// `dfunction_t.profile` (PHYS-13.7).
    pub(crate) profile: Profile,
    /// The wall time the frames' runs of QuakeC have taken, for the QuakeC time benchmark
    /// (P3-29, ENG-17): measured, never read by the simulation.
    pub(crate) qc_time: std::time::Duration,
    /// `sv.state` for the frame's runs of QuakeC: only FTEQW runs any that way while a level
    /// loads (FTEBI-49.1).
    pub(crate) run_state: ServerState,
    /// Whether the server is paused, `sv.paused` (PHYS-11.8).
    pub(crate) paused: bool,
    /// The PVS of the client `checkclient` chose last, id's `checkpvs`.
    pub(crate) checkpvs: Vec<u8>,
    /// Reads a model file of the game.
    pub(crate) files: ModelFiles,
    /// What the host's console printed since it was taken, `Con_Printf` (PHYS-13).
    pub(crate) console_out: Vec<u8>,
    /// Whether a saved game was read into the world, `sv.loadgame` (PHYS-10.5).
    pub(crate) loaded: bool,
    /// The console's aliases, newest first (PHYS-13.12).
    pub(crate) aliases: Vec<(String, String)>,
    /// The faces of the brush models, which FTEQW's builtins read (FTEBI-20).
    pub(crate) surfaces: Models,
    /// What FTEQW's server keeps for its physics (FTEBI-21).
    pub(crate) fteqw: FteServer,
    /// QuakeWorld's server clocks and movement settings (QW-5, QW-6), unread under Quake's.
    pub(crate) quakeworld: QuakeWorldServer,
}

impl Server {
    /// The server of the map `map`, named `name`, with its brush models' bounds for
    /// `setmodel` (WORLD-8.2), reading other models with `files`.
    pub(crate) fn new(
        engine: EngineState,
        name: &str,
        map: &Bsp<'_>,
        files: ModelFiles,
        table: BuiltinTable,
        clients: Clients,
        messages: ServerMessages,
    ) -> Self {
        let mut collision = Collision::new(map);
        let mut surfaces = Models::default();
        match engine.profile {
            EngineProfile::Id | EngineProfile::VkQuake => {}
            EngineProfile::Fteqw => {
                collision = collision.under_fteqw();
                surfaces.of_map(map, |model| model.get().checked_add(1));
            }
        }
        let mut builtins = BaseBuiltins::with_engine(engine);
        builtins.engine_mut().fte.map = origin(map);
        builtins
            .engine_mut()
            .model_bounds
            .extend(brush_model_bounds(name, map));
        Self {
            builtins,
            clients,
            collision,
            sounds: Vec::new(),
            messages,
            table,
            debugger: None,
            tracer: None,
            profile: Profile::default(),
            qc_time: std::time::Duration::ZERO,
            run_state: ServerState::Active,
            paused: false,
            checkpvs: Vec::new(),
            files,
            console_out: Vec::new(),
            loaded: false,
            aliases: Vec::new(),
            surfaces,
            fteqw: FteServer::default(),
            quakeworld: QuakeWorldServer::default(),
        }
    }

    /// Writes every message in `protocol` from now on, each client's too (NET-6.1); called before
    /// anything is written.
    pub(crate) fn set_protocol(&mut self, protocol: Protocol) {
        self.messages.set_protocol(protocol);
        for slot in self.clients.iter_mut() {
            slot.message = self.messages.new_client_message();
        }
    }

    /// QuakeWorld's `SV_FlushSignon` (QW-3.10): `qc-builtins` counts, and when it moves to a
    /// new signon buffer the bytes do too.
    ///
    /// # Errors
    ///
    /// When a buffer past the eighth would be needed.
    pub(crate) fn flush_quake_world_signon(&mut self) -> Result<(), Overflow> {
        let before = self.builtins.engine().buffers.extra_signon_buffers;
        self.builtins.engine_mut().flush_quake_world_signon()?;
        if self.builtins.engine().buffers.extra_signon_buffers != before {
            self.messages.quake_world.next_signon();
        }
        Ok(())
    }

    /// Nothing is left for the clients that may be lost. `qc-builtins` counts the datagram's bytes
    /// beside the server's (NET-5.1), and that count empties with it.
    pub(crate) fn empty_datagram(&mut self) {
        self.messages.datagram.clear();
        self.builtins.engine_mut().buffers.unreliable = 0;
    }

    /// The map `name`'s collision, PVS and brush model bounds made again from `bsp`, a new
    /// build of it (BRIDGE-4.15): the world model index 1 and each `*n` at its place in the
    /// model precache list, each other BSP of the list at its own index again; no edict is
    /// linked.
    pub(crate) fn swap_map(&mut self, name: &str, bsp: &Bsp<'_>, game: Game) {
        let engine = self.builtins.engine();
        // The other BSPs are not the map's: their hulls are kept, not read again.
        self.collision = Collision::rebuilt(
            bsp,
            |submodel| engine.precache_index(Precache::Model, &submodel.name()),
            &self.collision,
        );
        match engine.profile {
            EngineProfile::Id | EngineProfile::VkQuake => {}
            EngineProfile::Fteqw => self.surfaces.of_map(bsp, |submodel| {
                engine.precache_index(Precache::Model, &submodel.name())
            }),
        }
        let world = format!("maps/{name}.bsp");
        self.messages.vis = Vis::new(bsp, game);
        // QW-7.5: the new build's checksums are the ones `prespawn` checks.
        match game {
            Game::QuakeWorld => {
                self.quakeworld.map_checksums = bsp.map_checksums();
            }
            Game::Quake | Game::Hexen2 => {}
        }
        self.checkpvs.clear();
        let bounds = &mut self.builtins.engine_mut().model_bounds;
        bounds.retain(|(key, _)| *key != world && Submodel::parse(key).is_none());
        bounds.extend(brush_model_bounds(name, bsp));
    }
}

/// Whose map `bsp` is (FTEBI-48).
const fn origin(bsp: &Bsp<'_>) -> MapOrigin {
    match bsp.version {
        BspVersion::Valve => MapOrigin::HalfLife,
        BspVersion::Bsp29 | BspVersion::Bsp2Psb | BspVersion::Bsp2 | BspVersion::Quake64 => {
            MapOrigin::Ordinary
        }
    }
}

/// The bounds `setmodel` reads for the map `name`'s models in `bsp` (WORLD-8.2): the world as
/// `maps/<name>.bsp`, then each brush model as `*n`.
fn brush_model_bounds(name: &str, bsp: &Bsp<'_>) -> Vec<(String, ModelBounds)> {
    bsp.models
        .iter()
        .enumerate()
        .map(|(n, model)| {
            let key = if n == 0 {
                format!("maps/{name}.bsp")
            } else {
                format!("*{n}")
            };
            let bounds = ModelBounds {
                mins: model.mins,
                maxs: model.maxs,
            };
            (key, bounds)
        })
        .collect()
}
