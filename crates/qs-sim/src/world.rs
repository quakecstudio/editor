// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2002-2009 John Fitzgibbons and others
// Copyright (C) 2010-2014 QuakeSpasm developers
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/host.c, _Host_Frame, Host_ServerFrame
// Ported from id-Software/Quake@bf4ac424ce754894ac8f1dae6a3981954bc9852d: WinQuake/sv_user.c, SV_RunClients
// Ported from sezero/quakespasm@c9c8ee9895961669c4674e8f8ca8c64cc43e38b5: Quake/host.c, Host_ServerFrame

//! A [`World`] is one level being played: the QuakeC program's memory and the engine's server. A
//! host loads one, calls [`World::frame`] for each frame, and drops it for the next level's.
//!
//! This file holds the world itself and its frame. What else can be done with a world is in the
//! file named for it, each with an `impl World` of its own: `load.rs`, `signon.rs`,
//! `level_change.rs`, `save.rs` and the rest.

use std::collections::{BTreeMap, BTreeSet};

use qc_builtins::info::InfoString;
use qc_edict::EdictNumber;
use qc_edict::system::SystemDefs;
use qc_progs::{Game, GameProfile, Progs};
use qc_types::{EntityRef, Slot};
use qc_vm::convert::double_to_float;
use qc_vm::{Machine, RunError};
use qs_bsp::Bsp;

use self::load::PendingSpawn;
use self::quakeworld::Reconnect;
use self::spawner::{SpawnWatch, Spawner};
use crate::clients::{ClientId, Driver, Lifecycle, MaxPlayers, SlotKind};
use crate::console::{CommandLine, ConsoleKind, LocalConsole};
use crate::debug::Debugger;
#[cfg(test)]
use crate::messages::ServerMessages;
use crate::messages::{ClientMessages, GameKind, Listeners, MoveUse, ServerCounts};
use crate::player::{UserCmd, move_angle};
use crate::pmove::MoveRules;
use crate::protocol::ProtocolVersion;
use crate::run_cmd::fteqw::Play;
use crate::server::{ModelFiles, Sender, Server, ServerCall, field_slot};
use crate::spawn::LoadError;
use crate::user_commands::{ClientStage, KickBy, SignonCommand, Words};
use crate::world::quakeworld::admin::Columns;

mod bodies;
mod bots;
mod changes;
mod commands;
mod edit;
mod evaluate;
mod fire;
mod fte_builtins;
mod fte_level;
mod hub;
mod inspect;
mod level_change;
mod load;
mod map_entities;
pub(crate) mod quakeworld;
mod reload;
mod save;
mod signon;
mod skill;
mod spawner;
mod state;
mod swap;
#[cfg(test)]
pub(crate) mod tests;
mod view;

pub use bodies::{Body, GameBody, Hexen2Body, Team};
pub use bots::{BOT_NAMES, BotChange};
pub use changes::EdictChange;
pub use commands::{BarCommand, ClientCommand, HostCommand, RestartFrom};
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
pub(crate) use level_change::KeptLevel;
pub use level_change::{HostState, OpenProgram, SpawnParms};
pub(crate) use load::SOLID_BSP;
pub use load::{LoadOptions, Room};
pub use map_entities::MapPlace;
pub use qc_edict::Tracking;
pub use quakeworld::{Cheats, FileRefused, Files, MemoryFiles, ServerFiles};
pub use reload::{Change, ChangeKind, Migration, Reason};
pub use save::{SAVEGAME_VERSION, SaveError, SaveGame};
pub use signon::Signon;
pub use skill::Skill;
pub use state::{RawState, State, read_state};
pub use swap::SwapError;
pub use view::Entity;

/// The first client's edict, the host's own player (EDICT-5.1).
pub const CLIENT_EDICT: usize = ClientId::FIRST.edict();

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
    /// The program has added these others, so it cannot be reloaded (WORLD-10.8).
    Added(Vec<String>),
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
            Self::Added(names) => write!(
                f,
                "the program runs with others that it added ({}), so it cannot be reloaded: start \
                 the level again",
                names.join(", ")
            ),
        }
    }
}

impl core::error::Error for WorldError {}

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

/// One level being played. A clone is a snapshot, from which the debugger replays a frame
/// (WORLD-9).
#[derive(Clone)]
pub struct World {
    /// The QuakeC program's memory: its globals and the edicts.
    machine: Machine,
    /// Everything of the running level but the program's memory.
    pub(crate) server: Server,
    /// Where the client's keys go, which in single player pauses the game when not to it
    /// (PHYS-11.9).
    focus: KeyFocus,
    /// A host command the console asked for, waiting for the host (PHYS-13.6).
    pub(crate) pending_host: Option<HostCommand>,
    /// The client's commands the console met, in order, waiting for the host (CON-6.1).
    pub(crate) client_commands: Vec<ClientCommand>,
    /// [`LoadOptions::program_file`].
    pub(crate) program_file: String,
    /// [`LoadOptions::after_defaults`].
    pub(crate) after_defaults: Vec<u8>,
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

    /// `Host_ShutdownServer`'s "`sv.active = false;`" (PHYS-13.14, H2-27.15): the commands
    /// and builtins that read `sv.active` act as with no server from now on. The program ends.
    pub fn shut_down_server(&mut self) {
        self.close_program();
        self.forget_level();
        self.server.builtins.engine_mut().server_active = false;
    }

    /// Which game the server runs, standard Quake or `-rogue` or `-hipnotic`, which changes how
    /// the weapon is sent (NET-4.4); standard by default.
    pub fn set_game(&mut self, game: GameKind) {
        self.server.messages.game = game;
    }

    /// A copy of the game to try moves in (NAV-3.6): its clients are sent no datagrams, one of
    /// QuakeWorld's outside the world moves by [`World::set_command`] too, no breakpoint stops it,
    /// and what its program writes to the game's files is lost.
    #[must_use]
    pub fn copy_to_try(&self) -> Self {
        let mut copy = self.clone();
        copy.server.messages.listeners = Listeners::Gone;
        copy.set_debugger(None);
        let engine = copy.server.builtins.engine_mut();
        engine.host = engine.host.to_try();
        let clock = self.server.builtins.engine().clock;
        for slot in copy.server.clients.iter_mut() {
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
            .server
            .clients
            .get_mut(id)
            .map_or_default(|slot| core::mem::take(&mut slot.outbox));
        ClientMessages { packets }
    }

    /// The world's client slots, `svs.maxclients` (NET-7.1).
    #[must_use]
    pub fn maxplayers(&self) -> MaxPlayers {
        self.server.clients.max()
    }

    /// Whether client `id` is in the game, `host_client->spawned`.
    #[must_use]
    pub fn is_spawned(&self, id: ClientId) -> bool {
        self.server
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
        self.server.builtins.engine_mut().fte.realtime += frametime;
        match self.game() {
            Game::QuakeWorld => {
                return self.frame_quakeworld(progs, frametime);
            }
            Game::Quake | Game::Hexen2 => {}
        }
        // MOVE-6.2: `_Host_Frame`'s `rand ();`, "keep the random time dependent".
        self.server.messages.counts = ServerCounts::default();
        let before = self.server.builtins.engine().rng;
        let _discarded = self.server.builtins.engine_mut().rng.next_rand();
        if let Some(debugger) = &mut self.server.debugger {
            debugger.begin_frame();
        }
        // PHYS-13.1: `_Host_Frame`'s `Cbuf_Execute`, before the server frame; a host command
        // it meets waits for the host, and this frame does not run (PHYS-13.6). id runs the
        // command and then the server frame in one host frame with one `rand ()`, so the draw
        // is given back for the frame the host runs after it has acted.
        self.execute_consoles(progs);
        if self.pending_host.is_some() {
            self.server.builtins.engine_mut().rng = before;
            return Ok(());
        }
        {
            let mut call = self.call(progs);
            // Host_ServerFrame (NET-1.2): frametime, the datagram cleared, then the clients'
            // moves, then the physics, then the messages.
            call.set_global("frametime", Slot::from_f32(double_to_float(frametime)));
            // FTEBI-24.13: FTE has emptied the datagram after it sent it.
            if !call.server.builtins.engine().profile.starts_as_fte() {
                call.server.clear_datagram();
            }
        }
        // PHYS-10.7: `SV_CheckForNewClients`, each client asking to connect in slot order.
        for id in self.maxplayers().ids() {
            let connecting = self
                .server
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
        let clock = self.server.builtins.engine().clock;
        let ahead = match (self.server.paused, held) {
            (false, ConsoleHold::Free) => frametime,
            (true, _) | (false, ConsoleHold::Held) => 0.0,
        };
        self.server.frames.now = clock + ahead;
        // NET-7.7: `SV_RunClients`, each active client in slot order.
        for id in self.maxplayers().ids() {
            if self.server.clients.is_active(id) {
                self.run_client(progs, id, frametime, held)?;
            }
        }
        if self.profile().starts_as_fte() {
            self.check_log();
        }
        let clients = self.server.clients.active();
        if self.server.paused {
            self.call(progs)
                .stand_still(frametime)
                .map_err(WorldError::Frame)?;
        } else if held == ConsoleHold::Free {
            self.call(progs)
                .physics(frametime, &clients)
                .map_err(WorldError::Frame)?;
        }
        self.do_waiting(progs)?;
        // VIEW-7.11: QuakeSpasm's devstats count the edicts in use before the messages.
        let edicts = self.machine.edicts();
        let active = (0..edicts.num_edicts())
            .filter(|&n| edicts.is_free(EdictNumber::new(n)) == Some(false))
            .count();
        self.server.messages.counts.edicts = Some(i32::try_from(active).unwrap_or(i32::MAX));
        self.server.messages.counts.max_edicts =
            i32::try_from(edicts.capacity().get()).unwrap_or(i32::MAX);
        // FTEBI-33.4: `if (c->drop)` of FTE's `SV_SendClientMessages`.
        let drops = core::mem::take(&mut self.server.builtins.engine_mut().drops);
        for id in drops.into_iter().filter_map(ClientId::new) {
            self.disconnect(progs, id)?;
        }
        let mut call = self.call(progs);
        call.send_client_messages().map_err(WorldError::Frame)?;
        // The reliable datagram went out with the messages (NET-1.4).
        call.server.builtins.engine_mut().buffers.reliable = 0;
        call.server.clear_own_datagrams();
        if call.server.builtins.engine().profile.starts_as_fte() {
            call.server.clear_datagram();
        }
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
            .server
            .clients
            .get_mut(id)
            .map_or_default(|slot| core::mem::take(&mut slot.commands));
        for text in commands {
            // `SV_ReadClientMessage`'s "`if (!host_client->active) return false;`": a client a
            // command dropped reads nothing more (NET-7.7).
            if !self.server.clients.is_active(id) {
                return Ok(());
            }
            self.do_client_command(progs, id, &text, Sender::Client)?;
            self.do_waiting(progs)?;
        }
        let Some(slot) = self
            .server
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
        let mut call = self.call(progs);
        match kind {
            SlotKind::Local => {
                let now = call.clock();
                if let Some(slot) = call.server.clients.get_mut(id) {
                    slot.record_ping(now);
                    // H2-13.13: `clc_frame`, which comes with each move.
                    if let Some(hexen2) = match slot.lifecycle_mut() {
                        Lifecycle::Hexen2(client) => Some(&mut **client),
                        Lifecycle::Quake(_) | Lifecycle::QuakeWorld(_) => None,
                    } {
                        hexen2.entities.read_acknowledgement();
                    }
                }
            }
            SlotKind::HostBot | SlotKind::Bot => {}
        }
        match call.server.rules.commands {
            MoveRules::QuakeWorld => {}
            MoveRules::Fteqw => {
                let play = if call.server.paused || held == ConsoleHold::Held {
                    Play::Stopped
                } else {
                    Play::On
                };
                return match kind {
                    SlotKind::Local | SlotKind::HostBot => call.take_command(id, &cmd, play),
                    // A program's own bot sends nothing, and a frame moves it.
                    SlotKind::Bot => Ok(()),
                }
                .map_err(WorldError::Frame);
            }
        }
        let mut cmd = match kind {
            // BOT-1.1: the host's move, read as it would come over the connection.
            SlotKind::Local | SlotKind::HostBot => call.read_move(ent, &cmd),
            SlotKind::Bot => UserCmd {
                angles: call.angles(ent, "v_angle"),
                ..UserCmd::default()
            },
        };
        match call.answer_prompt(id, cmd.forward, cmd.side) {
            MoveUse::Moves => {}
            MoveUse::Answers => {
                cmd.forward = 0.0;
                cmd.side = 0.0;
            }
        }
        if !call.server.paused && held == ConsoleHold::Free {
            call.client_think(ent, &cmd, frametime)
                .map_err(WorldError::Frame)?;
        }
        Ok(())
    }

    /// The string command `text` of client `id` in Quake or Hexen II, which `sender` gave
    /// (PHYS-11.1).
    fn do_client_command(
        &mut self,
        progs: &Progs<'_>,
        id: ClientId,
        text: &[u8],
        sender: Sender,
    ) -> Result<(), WorldError> {
        let stage = if self.is_spawned(id) {
            ClientStage::Spawned
        } else {
            ClientStage::Connecting
        };
        let stage = self
            .call(progs)
            .command_from(sender, id.edict(), text, stage)
            .map_err(WorldError::Frame)?;
        match stage {
            Some(SignonCommand::Prespawn) => self.signon(progs, id, Signon::Prespawn),
            Some(SignonCommand::Spawn) => self.signon(progs, id, Signon::Spawn),
            Some(SignonCommand::Begin) => self.signon(progs, id, Signon::Begin),
            None => Ok(()),
        }
    }

    /// The debugger the frames run with, `None` to run without one (WORLD-9.6).
    pub fn set_debugger(&mut self, debugger: Option<Debugger>) {
        self.server.debugger = debugger;
    }

    /// The debugger, to set breakpoints and rules and to read where a run stopped.
    pub fn debugger_mut(&mut self) -> Option<&mut Debugger> {
        self.server.debugger.as_mut()
    }

    /// The debugger, made over `lines` (WORLD-9.4) when the world has none yet.
    pub fn debugger_or_new(&mut self, lines: &[i32]) -> &mut Debugger {
        self.server
            .debugger
            .get_or_insert_with(|| Debugger::new(lines.to_vec()))
    }

    /// The debugger, to read where a run stopped.
    #[must_use]
    pub const fn debugger(&self) -> Option<&Debugger> {
        self.server.debugger.as_ref()
    }

    /// The machine, for reading the call stack and the locals while stopped (WORLD-9.5).
    #[must_use]
    pub const fn machine(&self) -> &Machine {
        &self.machine
    }

    /// `Host_Status_f`'s lines (PHYS-13.10, NET-7.6), for the console.
    pub(crate) fn status_lines(&mut self, progs: &Progs<'_>) -> Vec<Vec<u8>> {
        self.call(progs).status_lines(Columns::Wide)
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
        self.call(progs).kick(KickBy::Console, words)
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
        self.call(progs).drop_client(id).map_err(WorldError::Frame)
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

    /// The string commands the first client has sent that no frame has read, taken from the
    /// server: what a host does with them when its client is not the server's, as while a
    /// demo plays (CLIENT-10.10).
    pub fn take_client_commands_sent(&mut self) -> Vec<Vec<u8>> {
        self.server
            .clients
            .get_mut(ClientId::FIRST)
            .map_or_default(|slot| core::mem::take(&mut slot.commands))
    }

    /// A string command from client `id`, such as `god`, read at the start of the next frame
    /// (PHYS-11).
    pub fn client_command(&mut self, id: ClientId, text: impl AsRef<[u8]>) {
        if let Some(slot) = self.server.clients.get_mut(id) {
            slot.commands.push(text.as_ref().to_vec());
        }
    }

    /// What client `id` asks for from the next frame on (PHYS-9.6), once it has spawned: a
    /// move arriving (PHYS-9.8), so an impulse no frame has read yet stands when `cmd` carries
    /// none.
    pub fn set_command(&mut self, id: ClientId, cmd: UserCmd) {
        let Some(slot) = self.server.clients.get_mut(id) else {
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

    /// The wall time the frames' runs of QuakeC have taken since the world loaded, the
    /// QuakeC time per frame of the benchmarks (P3-29, ENG-17); the simulation never reads it.
    #[must_use]
    pub fn qc_time(&self) -> std::time::Duration {
        self.server.qc_time
    }

    /// The server's time in seconds, `sv.time`.
    #[must_use]
    pub fn time(&self) -> f64 {
        self.server.builtins.engine().clock
    }

    /// Moves the server's time on to `time` with no frame run, as for a level that begins again while
    /// its player goes on (BOT-12.6). What was to think before then thinks in the next frame.
    pub fn set_time(&mut self, time: f64) {
        self.server.builtins.engine_mut().clock = time;
    }

    #[cfg(test)]
    pub(crate) const fn messages(&self) -> &ServerMessages {
        &self.server.messages
    }

    #[cfg(test)]
    pub(crate) fn engine(&self) -> &qc_builtins::EngineState {
        self.server.builtins.engine()
    }

    /// The server's code, between the program's runs.
    pub(crate) fn call<'a, 'p>(&'a mut self, progs: &'a Progs<'p>) -> ServerCall<'a, 'a, 'p> {
        ServerCall::in_frame(&mut self.machine, progs, &mut self.server)
    }

    /// A new string holding the text of a map's key, an edit or a reload (FTEVM-5.3).
    fn make_entity_text(&mut self, text: Vec<u8>) -> i32 {
        self.server
            .builtins
            .engine_mut()
            .strings
            .make_entity_text(text)
    }

    fn make_string(&mut self, text: Vec<u8>) -> i32 {
        self.server.builtins.engine_mut().strings.make(text)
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

    /// The game with the engine that plays it (ENGT-3.16).
    #[must_use]
    pub fn profile(&self) -> GameProfile {
        self.machine.edicts().layout().profile()
    }

    /// The format of the map it runs, which every other BSP of its level is read in (H2-10.1).
    #[must_use]
    pub fn bsp_format(&self) -> qs_bsp::BspFormat {
        self.server.collision.format()
    }

    /// The slot of system field `name`, `None` when the progs' game has no such field (QW-1.5).
    pub(crate) fn field_slot(&self, name: &str) -> Option<usize> {
        field_slot(self.defs(), name)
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
        self.machine
            .edicts()
            .layout()
            .entity_value(EdictNumber::new(edict))
            .map_or(0, EntityRef::bits)
    }
}
