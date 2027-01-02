// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! What the server holds while a level runs ([`Server`]), and what the engine's own code can do
//! with it while it runs ([`ServerCall`], in `call.rs`).

use std::cell::RefCell;
use std::rc::Rc;

use qc_builtins::engine_state::{MapOrigin, ModelBounds, Overflow, Precache};
use qc_builtins::{BaseBuiltins, EngineState};
use qc_progs::Game;
use qs_bsp::{Bsp, BspVersion, Submodel};

use crate::clients::{Clients, Watched};
use crate::collision::Collision;
use crate::debug::{Debugger, Profile};
use crate::fte_models::{ReadModels, Skeletons};
use crate::messages::{FteLevel, ServerMessages, Vis};
use crate::physics::fteqw::FteFrames;
use crate::physics::quakeworld::QuakeWorldServer;
use crate::physics::rules::PhysicsRules;
use crate::pmove::MoveVars;
use crate::protocol::Protocol;
use crate::rerelease::BuiltinTable;
use crate::world::Tracer;

mod call;
mod commands;
mod hooks;
mod programs;
mod serving;

pub(crate) use call::{FL_ONGROUND, ServerCall, Vm, field_slot};
pub(crate) use commands::{Waiting, size_of_pairs};
pub(crate) use hooks::{Handler, Life, Sender};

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
    /// The console's aliases, newest first (PHYS-13.12).
    pub(crate) aliases: Vec<(String, String)>,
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
    /// Whether the server is paused, `sv.paused` (PHYS-11.8).
    pub(crate) paused: bool,
    /// What the client that `checkclient` chose last sees.
    pub(crate) watched: Watched,
    /// Reads a model file of the game.
    pub(crate) files: ModelFiles,
    /// What the host's console printed since it was taken, `Con_Printf` (PHYS-13).
    pub(crate) console_out: Vec<u8>,
    /// Whether a saved game was read into the world, `sv.loadgame` (PHYS-10.5).
    pub(crate) loaded: bool,
    /// QuakeWorld's server clocks and movement settings (QW-5, QW-6), unread under Quake's.
    pub(crate) quakeworld: QuakeWorldServer,
    /// The rules by which the server's engine moves things.
    pub(crate) rules: PhysicsRules,
    /// What FTEQW's frames keep from one to the next (FTEBI-21).
    pub(crate) frames: FteFrames,
    /// `movevars`, set when the level spawns (QW-7.3, FTEBI-21.59). Only QuakeWorld and FTEQW move
    /// players by it.
    pub(crate) movevars: MoveVars,
    /// What FTEQW's server keeps of the level for its clients (FTEBI-25, FTEBI-30 to FTEBI-32).
    pub(crate) fte: FteLevel,
    /// The models that FTEQW has read for a move or for the program (FTEBI-43.5).
    pub(crate) read_models: RefCell<ReadModels>,
    /// The skeletons of FTEQW's program (FTEBI-44).
    pub(crate) skeletons: Skeletons,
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
        let profile = engine.profile;
        let mut builtins = BaseBuiltins::with_engine(engine);
        let engine = builtins.engine_mut();
        engine.model_bounds.extend(brush_model_bounds(name, map));
        engine.map_origin = origin_of(map);
        Self {
            builtins,
            clients,
            collision: Collision::for_profile(map, profile),
            aliases: Vec::new(),
            messages,
            table,
            debugger: None,
            tracer: None,
            profile: Profile::default(),
            qc_time: std::time::Duration::ZERO,
            paused: false,
            watched: Watched::default(),
            files,
            console_out: Vec::new(),
            loaded: false,
            quakeworld: QuakeWorldServer::default(),
            rules: PhysicsRules::from(profile),
            frames: FteFrames::default(),
            movevars: MoveVars::default(),
            fte: FteLevel::default(),
            read_models: RefCell::default(),
            skeletons: Skeletons::default(),
        }
    }

    /// Writes every message in `protocol` from now on, each client's too (NET-6.1); called before
    /// anything is written.
    pub(crate) fn set_protocol(&mut self, protocol: Protocol) {
        let profile = self.builtins.engine().profile;
        self.messages.set_protocol(protocol, profile);
        for slot in self.clients.iter_mut() {
            slot.message = self.messages.new_client_message();
            slot.datagram = self.messages.new_client_datagram();
        }
    }

    /// Empties each client's own datagram, once it is sent: a client that is not in the game yet
    /// keeps its own (BUILTIN-18.48).
    pub(crate) fn clear_own_datagrams(&mut self) {
        for client in self.clients.iter_mut().filter(|slot| slot.is_spawned()) {
            client.datagram.clear();
            client.datagram.reset_overflow();
        }
    }

    /// `SV_ClearDatagram`: empties the datagram that every client is sent.
    pub(crate) fn clear_datagram(&mut self) {
        self.messages.datagram.clear();
        self.messages.datagram.reset_overflow();
        // `qc-builtins` counts the datagram's bytes beside the sim's (NET-5.1).
        self.builtins.engine_mut().buffers.unreliable = 0;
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
        let world = format!("maps/{name}.bsp");
        self.messages.vis = Vis::new(bsp, game);
        self.builtins.engine_mut().map_origin = origin_of(bsp);
        // QW-7.5: the new build's checksums are the ones `prespawn` checks.
        match game {
            Game::QuakeWorld => {
                self.quakeworld.map_checksums = bsp.map_checksums();
            }
            Game::Quake | Game::Hexen2 => {}
        }
        self.watched = Watched::default();
        let bounds = &mut self.builtins.engine_mut().model_bounds;
        bounds.retain(|(key, _)| *key != world && Submodel::parse(key).is_none());
        bounds.extend(brush_model_bounds(name, bsp));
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

/// Which game's tools made `map`.
const fn origin_of(map: &Bsp<'_>) -> MapOrigin {
    match map.version {
        BspVersion::Valve => MapOrigin::HalfLife,
        BspVersion::Bsp29 | BspVersion::Bsp2Psb | BspVersion::Bsp2 | BspVersion::Quake64 => {
            MapOrigin::Quake
        }
    }
}
