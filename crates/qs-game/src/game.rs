// SPDX-License-Identifier: GPL-3.0-or-later

//! The server of the level being played, with its bots: running or paused, the edits the IDE made
//! while it was paused, and what each frame tells the IDE (BRIDGE-3, BRIDGE-4). The files beside
//! this one answer what the IDE asks.

use qc_progs::{Game as GameKind, Progs, ReadOptions};
use qc_vm::StackEntry;
use qs_bridge::{ErrorCode, Id, RpcError};
use qs_bsp::{Bsp, BspLoader, ConsolePrint};
use qs_render::{Look, SurfaceEffect, SurfaceSettings, Surfaces, TEXTURE_MODE};
use qs_sim::debug::BreakpointEdit;
use qs_sim::{
    Arrival, EdictChange, Hexen2Save, HostCommand, HostState, OpenProgram, RestartFrom, SaveStamp,
    SpawnParms, World, WorldError,
};
use qs_units::Vec3;
use serde_json::{Map, Value, json};

use qs_bots::{BotError, Bots, Weapons};
use qs_sim::{ClientId, Skill};

use qs_sim::ClientCommand;

use crate::Error;
use crate::demos::Connection;
use crate::screenshot::Frame;
use crate::seats::{LocalPlayer, Loopback, SeatError};
use crate::values::named_json;

mod agent;
mod commands;
mod debug;
mod reload;
mod swap;

use agent::AgentPlay;
pub(crate) use agent::{AdvanceEnd, PlayerCopy, PlayerSide};
pub(crate) use swap::PendingSwap;

pub(crate) use debug::HeldSpawn;
use debug::{Breakpoint, Loading, Snapshot, Stopped};

/// The frame a `step` of kind `frame` runs: `Host_FilterTime`'s shortest, 1/72 of a second.
const STEP_FRAME: f64 = 1.0 / 72.0;

/// Whether the host draws frames, and so can answer `screenshot`, and whether it can place its
/// window, and so can answer `window/place`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Screen {
    /// The game's window, which the host moves and sizes when asked.
    Window,
    /// The game's window on a windowing system that lets a client neither move nor raise its
    /// window (Wayland): `window/place` is not offered (BRIDGE-4.10).
    FixedWindow,
    /// `--headless` with a GPU device: a frame is drawn offscreen when `screenshot` asks.
    Offscreen,
    /// `--headless` with no GPU device: nothing is drawn, and `screenshot` is not offered.
    Headless,
}

impl Screen {
    /// Whether it can draw a frame for `screenshot`.
    const fn draws(self) -> bool {
        match self {
            Self::Window | Self::FixedWindow | Self::Offscreen => true,
            Self::Headless => false,
        }
    }

    /// Whether it has a window it can move, size and raise.
    const fn places(self) -> bool {
        match self {
            Self::Window => true,
            Self::FixedWindow | Self::Offscreen | Self::Headless => false,
        }
    }

    /// Whether it offers `command`.
    fn offers(self, command: &str) -> bool {
        match command {
            "screenshot" => self.draws(),
            "window/place" => self.places(),
            _ => true,
        }
    }
}

/// Where `window/place` puts the window (BRIDGE-4.10): its outer frame in the desktop's
/// logical points, and whether it stays above other windows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    /// The frame's left edge.
    pub(crate) x: f32,
    /// Its top edge.
    pub(crate) y: f32,
    /// Its width, at least 1.
    pub(crate) width: f32,
    /// Its height, at least 1.
    pub(crate) height: f32,
    /// Whether it stays above other windows.
    pub(crate) above: bool,
}

impl Placement {
    /// The placement `window/place`'s parameters ask for; the schema has checked their types
    /// and that the size is at least 1 (BRIDGE-4.2).
    fn of(params: &Value) -> Option<Self> {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "desktop coordinates in points, far inside f32's range"
        )]
        let number = |name: &str| params.get(name).and_then(Value::as_f64).map(|n| n as f32);
        Some(Self {
            x: number("x")?,
            y: number("y")?,
            width: number("width")?,
            height: number("height")?,
            above: params.get("above").and_then(Value::as_bool)?,
        })
    }
}

/// Whether the host runs a server, `sv.active` (PHYS-13.14, H2-27.15): none after a level
/// whose spawn failed, a `disconnect`, or a start at the menu with no map; only the console
/// runs then, until a level command loads one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Server {
    /// A level runs.
    Active,
    /// No level runs.
    Inactive,
}

impl Server {
    /// `cls.state`'s connection: none while the host runs no server (PHYS-13.14, H2-27.15).
    pub(crate) const fn connection(self) -> qs_client::Connection {
        match self {
            Self::Active => qs_client::Connection::Connected,
            Self::Inactive => qs_client::Connection::Disconnected,
        }
    }
}

/// Whether the server clock runs (BRIDGE-4.9, "pause, resume").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Running,
    Paused,
}

/// Why the game paused, as `state/changed` says (BRIDGE-3.3).
#[derive(Clone, Copy, Debug)]
enum Reason {
    Pause,
    Step,
    Error,
    Breakpoint,
    Reload,
}

impl Reason {
    const fn name(self) -> &'static str {
        match self {
            Self::Pause => "pause",
            Self::Step => "step",
            Self::Error => "error",
            Self::Breakpoint => "breakpoint",
            Self::Reload => "reload",
        }
    }
}

/// An edit asked for while paused, applied in order when the game resumes (BRIDGE-4.4).
#[derive(Clone, Debug)]
enum Held {
    Field {
        edict: usize,
        field: String,
        value: qs_sim::QcValue,
    },
    Keys {
        edict: usize,
        pairs: Vec<(String, String)>,
    },
}

/// Whether anyone hears the game's events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reporting {
    /// The IDE is connected over the bridge: every event is raised (BRIDGE-3.1).
    Bridge,
    /// The game is played on its own: the edicts' changes are not recorded.
    Off,
}

/// How a server frame ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameEnd {
    Ran,
    /// It stopped with a run error, which paused the game (BRIDGE-3.3).
    Failed,
    /// The debugger stopped it, which paused the game mid-frame (WORLD-9.6).
    Stopped,
}

/// An event for the bridge to send: its method and parameters (BRIDGE-3.1).
pub(crate) type Event = (&'static str, Value);

/// Where the window's view looks from, for `pick` (BRIDGE-4.9).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Eye {
    /// The eye's origin.
    pub(crate) origin: Vec3,
    /// Its pitch, yaw and roll.
    pub(crate) angles: [f32; 3],
    /// The field of view across, in degrees.
    pub(crate) fov_x: f32,
    /// The view's width per unit of height.
    pub(crate) aspect: f32,
}

/// A `screenshot` waiting for the next frame drawn, and the size it asked for.
#[derive(Clone, Debug)]
struct Shot {
    id: Id,
    size: Option<(u32, u32)>,
}

/// What the host does for a command the console met (PHYS-13.6).
#[derive(Clone, Debug)]
pub(crate) enum HostAction {
    /// Loads a level.
    Level(NextLevel),
    /// Loads again, with no stop, the level a stop in a spawn function held, now that its
    /// spawning has ended (WORLD-9.7).
    Spawned(NextLevel),
    /// Saves the game as `<name>.sav` in the game directory.
    Save(String),
    /// Loads the game in `<name>.sav`.
    Load(String),
    /// Stops.
    Quit,
}

impl HostAction {
    /// Whether the level it loads takes the keys from the console and the menu (PHYS-13.15):
    /// `Host_Map_f`'s "`key_dest = key_game; // remove console or menu`", and under
    /// `definition` Hexen II `Host_Loadgame_f`'s "`Key_SetDest (key_game); // remove console
    /// or menu`" (H2-27.15).
    pub(crate) fn removes_console(&self, definition: qc_progs::Game) -> bool {
        match self {
            Self::Level(next) => next.connection == Connection::New,
            Self::Load(_) => match definition {
                qc_progs::Game::Hexen2 => true,
                qc_progs::Game::Quake | qc_progs::Game::QuakeWorld => false,
            },
            Self::Spawned(_) | Self::Save(_) | Self::Quit => false,
        }
    }
}

/// The level to load next, what the player carries into it (PHYS-10.4) and what the host
/// keeps from this one (MOVE-6.3, PHYS-12.3).
#[derive(Clone, Debug)]
pub(crate) struct NextLevel {
    pub(crate) map: String,
    pub(crate) carried: Option<SpawnParms>,
    pub(crate) host: HostState,
    /// Whether the client disconnects first, as `map` has it, or goes on to the level
    /// (CLIENT-10.3).
    pub(crate) connection: Connection,
    /// Hexen II's start spot (H2-16.1); `None` for none.
    pub(crate) spot: Option<String>,
    /// How Hexen II's clients come to a level whose state the hub may keep (H2-16.7);
    /// `None` for a level spawned anew.
    pub(crate) arrival: Option<Arrival>,
}

/// A response the game sends after the command's request was answered later.
pub(crate) type Response = (Id, Result<Value, RpcError>);

/// The game: its world, the progs it runs, and what the bridge has asked of it.
pub(crate) struct Game {
    world: World,
    progs: Vec<u8>,
    server: Server,
    state: State,
    held: Vec<Held>,
    events: Vec<Event>,
    /// The console's lines since the window last took them, for the console on the screen.
    printed: Vec<Vec<u8>>,
    /// The server's printed text after its last line feed, waiting for the rest of its line
    /// (BRIDGE-3.8).
    unfinished: Vec<u8>,
    /// Where the window last looked from, `None` before it has drawn.
    eye: Option<Eye>,
    /// The screenshots asked for since the last frame drawn.
    shots: Vec<Shot>,
    /// Where `window/place` last asked the window to go, not yet applied.
    placement: Option<Placement>,
    /// The responses of commands answered later, to send.
    responses: Vec<Response>,
    /// Whether the host was asked to stop (BRIDGE-2.5).
    stopped: bool,
    /// Whether frames are drawn.
    screen: Screen,
    /// The source line of each statement, from the progs' `.lno`; empty without one.
    lines: Vec<i32>,
    /// The breakpoints the client set, and the next id to give.
    breakpoints: Vec<Breakpoint>,
    next_breakpoint: u64,
    /// The world before the frame the debugger may stop (WORLD-9.2).
    snapshot: Option<Snapshot>,
    /// Where the level's load is: done, or held by a stop in a spawn function (WORLD-9.7).
    loading: Loading,
    /// Where the frame stopped, while it is stopped.
    halted: Option<Stopped>,
    /// The stack of the run a frame failed in, while the game is paused at that run error, which
    /// `inspect` and `evaluate` read as a stop's (BRIDGE-4.20).
    failed: Option<Vec<StackEntry>>,
    /// Reads a file of the game's search path, for `reload`; `None` until the host gives it.
    files: Option<qs_sim::ModelFiles>,
    /// The name the progs was read by, which `reload` reads again by default.
    progs_path: String,
    /// The `map/swap` waiting for the host to draw its BSP (BRIDGE-4.17).
    swap: Option<swap::PendingSwap>,
    /// The bots' minds (BOT-9.1).
    bots: Bots,
    /// The compiled map that the level runs, which its areas are made of when a player first goes about
    /// in it.
    map_bsp: Vec<u8>,
    /// The last level's bots, waiting for this level's held load to end (WORLD-9.7).
    bots_waiting: Vec<(ClientId, Vec<u8>, Skill)>,
    /// The local players after the first, each in its slot (NET-7.13), and the last level's,
    /// waiting for this level's held load to end.
    local_players: Vec<LocalPlayer>,
    local_players_waiting: Vec<LocalPlayer>,
    /// What an agent asked of the player (AGPLAY-1).
    agent: AgentPlay,
}

impl Drop for Game {
    /// The host stops: the program is told (FTEBI-38.9), and its files are closed, however the host
    /// stops (BUILTIN-18.53, FTEBI-11.7).
    fn drop(&mut self) {
        self.world.set_debugger(None);
        self.tell_level_ends();
        self.world.close_program();
    }
}

impl Game {
    /// The game of `world`, loaded from `progs`, running.
    pub(crate) fn new(mut world: World, progs: Vec<u8>, reporting: Reporting) -> Self {
        // The edicts' events cost a record of every field write; only a client reads them.
        world.track_changes(if reporting == Reporting::Bridge {
            qs_sim::Tracking::On
        } else {
            qs_sim::Tracking::Off
        });
        // BOT-10.3: the bots hold the game's own weapons.
        let weapons = Weapons::of(world.game());
        Self {
            world,
            progs,
            server: Server::Active,
            state: State::Running,
            held: Vec::new(),
            events: Vec::new(),
            printed: Vec::new(),
            unfinished: Vec::new(),
            eye: None,
            shots: Vec::new(),
            placement: None,
            responses: Vec::new(),
            stopped: false,
            screen: Screen::Window,
            lines: Vec::new(),
            breakpoints: Vec::new(),
            next_breakpoint: 0,
            snapshot: None,
            loading: Loading::Done,
            halted: None,
            failed: None,
            files: None,
            progs_path: "progs.dat".to_owned(),
            swap: None,
            bots: Bots::default().with_weapons(weapons),
            map_bsp: Vec::new(),
            bots_waiting: Vec::new(),
            local_players: Vec::new(),
            local_players_waiting: Vec::new(),
            agent: AgentPlay::default(),
        }
    }

    /// The compiled map `bsp` the level runs: the bots of a game with room for them go about in it
    /// (BOT-9.7), and in one that an agent plays the player does (AGPLAY-4.33).
    pub(crate) fn set_map_bsp(&mut self, bsp: Vec<u8>) {
        self.map_bsp = bsp;
        let is_played = self.bots.areas().is_some();
        self.agent.map_changed();
        if (is_played || self.world.maxplayers().is_multiplayer())
            && let Err(error) = self.enter_level()
        {
            tracing::warn!(%error, "the bots stand where they are");
        }
    }

    /// The bots, and a mind that plays the player, go about in the level's compiled map from now on
    /// (BOT-9.7).
    fn enter_level(&mut self) -> Result<(), BotError> {
        self.bots.leave_level();
        let level = Bsp::read_format(
            &self.map_bsp,
            BspLoader::default(),
            self.world.bsp_format(),
            &[],
        );
        let level = level.map_err(|error| BotError::Bsp(error.to_string()))?;
        self.bots.enter_level(&level)
    }

    /// Before a server frame (BOT-9.1): each bot's move from its mind.
    fn drive_bots(&mut self, progs: &Progs<'_>, frametime: f64) -> Result<(), WorldError> {
        self.bots.drive(&mut self.world, progs, frametime)
    }

    /// The reader of the game's search path, which `reload` reads the progs and its `.lno`
    /// with (BRIDGE-4.9).
    pub(crate) fn set_files(&mut self, files: qs_sim::ModelFiles) {
        self.files = Some(files);
    }

    /// The source line of each statement, from the `.lno` beside the progs (LNO-1).
    pub(crate) fn set_lines(&mut self, lines: Vec<i32>) {
        self.lines = lines;
    }

    /// Takes over what `old`, the level this one replaces, still owes the bridge's client:
    /// its events, before this level's own, the responses it made later and the screenshots
    /// waiting for a frame, so a command whose frame changed the level is still answered.
    pub(crate) fn carry_from(&mut self, mut old: Self) {
        let playing = old.bots_playing();
        let mine = core::mem::take(&mut self.events);
        self.events = core::mem::take(&mut old.events);
        self.events.extend(mine);
        self.responses
            .splice(0..0, core::mem::take(&mut old.responses));
        // What the last level's program said as it ended is for the screen's console too.
        self.printed.splice(0..0, core::mem::take(&mut old.printed));
        self.shots.splice(0..0, core::mem::take(&mut old.shots));
        // A game paused stays paused on the level it loads (BRIDGE-3.6): the client, which
        // was told of the pause, is told of nothing else. A level whose spawn stopped is
        // paused, and the client was told so. A host with no server had no game to pause:
        // the level runs, and the client hears so (PHYS-13.14).
        match (old.server, self.server) {
            (_, Server::Inactive) => {}
            (Server::Active, Server::Active) => self.state = old.state,
            (Server::Inactive, Server::Active) => {
                if old.state == State::Paused && self.state == State::Running {
                    self.state_changed(None, None);
                }
            }
        }
        self.stopped |= old.stopped;
        // AGPLAY-1.4, AGPLAY-1.5: the agent's buttons stay held, and its advance counts on.
        self.agent = core::mem::take(&mut old.agent);
        // AGPLAY-3.3: `level_change` holds on the frame the level loaded.
        self.agent.level_loaded();
        // AGPLAY-1.5: a load a spawn function stopped ends the advance as a stop at a
        // breakpoint, since only a step or resume the agent sends lets it go on.
        if self.loading.holds() {
            self.end_advance(AdvanceEnd::Breakpoint);
        }
        // The breakpoints stay set on the next level, which runs the same progs.
        self.lines = core::mem::take(&mut old.lines);
        self.next_breakpoint = old.next_breakpoint;
        for breakpoint in core::mem::take(&mut old.breakpoints) {
            self.debugger()
                .set_breakpoint(breakpoint.statement, BreakpointEdit::Set);
            self.breakpoints.push(breakpoint);
        }
        // NET-7.13: the local players play on, each in its own slot, before the bots come back
        // to theirs; BOT-9.1: the bots play on, each in its slot, so it carries what it
        // carried. A load a spawn function stopped brings them in only once it is loaded again
        // to its end.
        let mut locals = core::mem::take(&mut old.local_players);
        locals.extend(core::mem::take(&mut old.local_players_waiting));
        if self.loading.holds() {
            self.local_players_waiting = locals;
            self.bots_waiting = playing;
        } else {
            self.rejoin_local_players(locals);
            self.rejoin_bots(playing);
        }
        // WORLD-9.7: a load a spawn function stopped says so now that it has the breakpoints.
        if let Err(error) = self.with_progs(Self::report_held_stop) {
            tracing::warn!(error = %error.message, "the stop in the load was not reported");
        }
    }

    /// Each bot playing, or waiting for a held load to end, by slot: its slot, name and skill;
    /// a bot brought in since the last frame among them.
    fn bots_playing(&mut self) -> Vec<(ClientId, Vec<u8>, Skill)> {
        self.bots.take_changes(&mut self.world);
        let mut playing: Vec<(ClientId, Vec<u8>, Skill)> = self
            .world
            .host_bots()
            .into_iter()
            .filter_map(|id| Some((id, self.world.client_name(id)?, self.bots.skill(id)?)))
            .collect();
        playing.extend(core::mem::take(&mut self.bots_waiting));
        playing
    }

    /// Brings each of `bots` into this level in its own slot (BOT-1.7).
    fn rejoin_bots(&mut self, bots: Vec<(ClientId, Vec<u8>, Skill)>) {
        let rejoined = self.with_progs(|game, progs| {
            for (id, name, skill) in bots {
                if !game.world.rejoin_bot(progs, id, skill, &name)? {
                    tracing::warn!(slot = id.slot(), "a bot's slot was taken on the next level");
                }
            }
            Ok::<(), WorldError>(())
        });
        match rejoined {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!(%error, "a bot did not join the next level"),
            Err(error) => tracing::warn!(error = %error.message, "the bots did not join"),
        }
    }

    /// Makes this a game no window draws (`--headless`).
    pub(crate) const fn set_screen(&mut self, screen: Screen) {
        self.screen = screen;
    }

    /// The events raised since the last call, oldest first.
    pub(crate) fn take_events(&mut self) -> Vec<Event> {
        core::mem::take(&mut self.events)
    }

    /// The responses of commands answered later since the last call.
    pub(crate) fn take_responses(&mut self) -> Vec<Response> {
        core::mem::take(&mut self.responses)
    }

    /// Where the window's view looks from now.
    pub(crate) const fn set_eye(&mut self, eye: Eye) {
        self.eye = Some(eye);
    }

    /// Where `window/place` asked the window to go since the last call.
    pub(crate) const fn take_placement(&mut self) -> Option<Placement> {
        self.placement.take()
    }

    /// Whether a `screenshot` waits for the next frame drawn.
    pub(crate) const fn wants_screenshot(&self) -> bool {
        !self.shots.is_empty()
    }

    /// Answers every waiting `screenshot` with `frame`, the frame just drawn.
    pub(crate) fn screenshot_taken(&mut self, frame: &Frame) {
        let time = self.world.time();
        for shot in core::mem::take(&mut self.shots) {
            let copy = Frame {
                width: frame.width,
                height: frame.height,
                rgba: frame.rgba.clone(),
            };
            let outcome = copy.encode(shot.size)
                .map(|(png, width, height)| {
                    json!({ "png": png, "width": width, "height": height, "time": time })
                })
                .map_err(|why| RpcError::new(ErrorCode::InternalError, why.to_string()));
            self.responses.push((shot.id, outcome));
        }
    }

    /// Answers every waiting `screenshot` with `why` the frame could not be drawn.
    pub(crate) fn screenshot_failed(&mut self, why: &str) {
        for shot in core::mem::take(&mut self.shots) {
            let error = RpcError::new(ErrorCode::InternalError, why.to_owned());
            self.responses.push((shot.id, Err(error)));
        }
    }

    /// The level the progs asked the host for since the last call, and what the player
    /// carries into it: after `changelevel`, the next level with the parms
    /// `SV_SaveSpawnparms` keeps (PHYS-10.4); after `restart`, this level with the parms it
    /// was entered with (PHYS-10.6). A level change whose `SetChangeParms` fails stops the
    /// game instead.
    pub(crate) fn host_action(&mut self) -> Option<HostAction> {
        if let Some(level) = self.take_spawned() {
            return Some(HostAction::Spawned(level));
        }
        let command = self.world.take_host_command()?;
        // PHYS-13.15: with no server `changelevel` and `changelevel2` print "`Only the server
        // may changelevel`" and `restart` does nothing: "`if (!sv.active ...) return;`".
        if self.server == Server::Inactive {
            match &command {
                HostCommand::Changelevel { .. } | HostCommand::Changelevel2 { .. } => {
                    self.console_line("Only the server may changelevel\n");
                    return None;
                }
                HostCommand::Restart(_) => return None,
                HostCommand::Map(_)
                | HostCommand::Save(_)
                | HostCommand::Load(_)
                | HostCommand::Quit => {}
            }
        }
        // H2-16.7: `SV_SpawnServer` keeps the clients the progs' changelevel left with, and
        // `changelevel2` the level; `map` disconnects first, which empties the hub.
        let kept = self.with_progs(|game, progs| {
            if command == HostCommand::Restart(RestartFrom::Players) {
                game.world.keep_players(progs);
            }
            game.keep_in_hub(progs, &command)
        });
        match kept {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                self.fail(None, &error);
                return None;
            }
            Err(error) => {
                self.fail(None, &WorldError::Progs(error.message));
                return None;
            }
        }
        // Made only when the progs asked for something: most frames ask for nothing, and the
        // state copies every setting and alias (#966).
        let mut host = self.world.host_state();
        let spot = Some(self.world.startspot().to_owned()).filter(|spot| !spot.is_empty());
        // PHYS-13.6: `map` starts a new game, but on QuakeWorld's running server (QW-22.3).
        let map_starts_new_game = match self.world.game() {
            GameKind::QuakeWorld => self.server == Server::Inactive,
            GameKind::Quake | GameKind::Hexen2 => true,
        };
        let action = match command {
            HostCommand::Restart(from) => {
                // H2-16.6: `restart` keeps `sv.startspot`.
                let (spot, arrival) = match from {
                    RestartFrom::Map | RestartFrom::Players => (spot, None),
                    RestartFrom::Saved => (spot, Some(Arrival::Restore)),
                    RestartFrom::Spot(spot) => (Some(spot), None),
                };
                HostAction::Level(NextLevel {
                    map: self.world.map().to_owned(),
                    carried: self.world.carried(),
                    host,
                    connection: Connection::Restarted,
                    spot,
                    arrival,
                })
            }
            // PHYS-13.6: a new game, carrying nothing.
            HostCommand::Map(map) if map_starts_new_game => {
                host.new_game();
                HostAction::Level(NextLevel {
                    map,
                    carried: None,
                    host,
                    connection: Connection::New,
                    spot: None,
                    arrival: None,
                })
            }
            // QW-22.3: QuakeWorld's `map` keeps the clients and their parms, as `changelevel`.
            HostCommand::Map(map) => self.change_level(map, host, None, None)?,
            HostCommand::Changelevel { map, spot } => self.change_level(map, host, spot, None)?,
            HostCommand::Changelevel2 { map, spot } => {
                self.change_level(map, host, spot, Some(Arrival::Unit))?
            }
            // `Host_Savegame_f`: "`if (!sv.active) { Con_Printf ("Not playing a local
            // game.\n"); return; }`" (H2-27.15).
            HostCommand::Save(_) if self.server == Server::Inactive => {
                self.console_line("Not playing a local game.\n");
                return None;
            }
            HostCommand::Save(name) => HostAction::Save(name),
            HostCommand::Load(name) => HostAction::Load(name),
            HostCommand::Quit => HostAction::Quit,
        };
        Some(action)
    }

    /// `changelevel` to `map` (PHYS-10.4): the next level with the parms `SV_SaveSpawnparms`
    /// keeps, at Hexen II's start spot `spot`, reached by `arrival`. A level change whose
    /// `SetChangeParms` fails stops the game instead.
    fn change_level(
        &mut self,
        map: String,
        host: HostState,
        spot: Option<String>,
        arrival: Option<Arrival>,
    ) -> Option<HostAction> {
        let kept = self
            .with_progs(|game, progs| game.world.save_spawn_parms(progs))
            .map_err(|error| WorldError::Progs(error.message))
            .and_then(|kept| kept);
        match kept {
            Ok(kept) => Some(HostAction::Level(NextLevel {
                map,
                carried: Some(kept),
                host,
                connection: Connection::Changed,
                spot,
                arrival,
            })),
            Err(error) => {
                self.fail(None, &error);
                None
            }
        }
    }

    /// What Hexen II's hub keeps as `command` leaves this level (H2-16.7): `changelevel2`
    /// writes the level, stamped with the local time, and a change the progs asked for the
    /// clients.
    fn keep_in_hub(&mut self, progs: &Progs<'_>, command: &HostCommand) -> Result<(), WorldError> {
        if let HostCommand::Changelevel2 { .. } = command {
            self.world
                .save_unit_level(progs, &local_stamp())
                .map_err(WorldError::Hub)?;
        }
        match command {
            HostCommand::Changelevel { .. }
            | HostCommand::Changelevel2 { .. }
            | HostCommand::Restart(_) => self
                .world
                .save_leaving_clients(progs)
                .map_err(WorldError::Hub),
            // `Host_Map_f`'s `CL_Disconnect ()` empties the hub before the server spawns.
            HostCommand::Map(_)
            | HostCommand::Save(_)
            | HostCommand::Load(_)
            | HostCommand::Quit => Ok(()),
        }
    }

    /// The game saved, `save_game` (PHYS-10.5): its text, or why there is none, printed to
    /// the console as id's `Host_Savegame_f` prints it.
    pub(crate) fn save(&mut self) -> Option<Vec<u8>> {
        let saved = self
            .with_progs(|game, progs| game.world.save_game(progs))
            .ok()?;
        match saved {
            Ok(text) => Some(text),
            Err(error) => {
                self.console_line(&format!("{error}\n"));
                None
            }
        }
    }

    /// Hexen II's game saved, `save_hexen2_game` (H2-16.8): the saved game, or why there is
    /// none, printed to the console as `Host_Savegame_f` prints it.
    pub(crate) fn save_hexen2(&mut self) -> Option<Hexen2Save> {
        let saved = self
            .with_progs(|game, progs| game.world.save_hexen2_game(progs, &local_stamp()))
            .ok()?;
        match saved {
            Ok(save) => Some(save),
            Err(error) => {
                self.console_line(&format!("{error}\n"));
                None
            }
        }
    }

    /// A line on the console, as `console/line` (BRIDGE-3.1).
    pub(crate) fn console_line(&mut self, text: &str) {
        let mut line = text.trim_end_matches('\n').as_bytes().to_vec();
        line.push(b'\n');
        self.printed.push(line);
        self.bridge_line(text);
    }

    /// `text` sent over the bridge as a `console/line` event, with nothing printed.
    fn bridge_line(&mut self, text: &str) {
        let time = self.world.time();
        self.events.push((
            "console/line",
            json!({ "text": text.trim_end_matches('\n'), "level": "print", "time": time }),
        ));
    }

    /// What the server sent the player's console among `events`, `svc_print` (CON-1), carried
    /// over the bridge as `console/line` under Quake and Hexen II (BRIDGE-3.7): their servers
    /// print nothing of their own of what they send, where QuakeWorld's prints its broadcasts on
    /// its own console, whose lines the bridge already carries.
    pub(crate) fn bridge_prints(&mut self, events: &[qs_client::Event]) {
        match self.world.game() {
            qc_progs::Game::Quake | qc_progs::Game::Hexen2 => {}
            qc_progs::Game::QuakeWorld => return,
        }
        for event in events {
            if let qs_client::Event::Print(text) = event {
                // BRIDGE-3.8: as `Con_Print` reads it, a first byte of 1 or 2 is no character
                // (CON-1.2), and a line ends only at a line feed.
                let text = match text.split_first() {
                    Some((1 | 2, rest)) => rest,
                    _ => text.as_slice(),
                };
                self.unfinished.extend_from_slice(text);
                while let Some(end) = self.unfinished.iter().position(|&c| c == b'\n') {
                    let line: Vec<u8> = self.unfinished.drain(..=end).collect();
                    self.bridge_line(&String::from_utf8_lossy(&line));
                }
            }
        }
    }

    /// A line QuakeSpasm prints with `Con_Printf`, `Con_DPrintf` or `Con_DPrintf2`, on the
    /// console when the `developer` setting lets it through (BSP-18.9).
    pub(crate) fn console_print(&mut self, (print, text): (ConsolePrint, String)) {
        if print.shown(self.world.setting("developer").unwrap_or(0.0)) {
            self.console_line(&text);
        }
    }

    /// Whether the client asked the host to stop.
    pub(crate) const fn stopped(&self) -> bool {
        self.stopped
    }

    /// The world, for drawing.
    pub(crate) const fn world(&self) -> &World {
        &self.world
    }

    /// The world, for the player's commands and the level changes.
    pub(crate) const fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// The progs the world runs.
    #[cfg(test)]
    pub(crate) fn progs(&self) -> &[u8] {
        &self.progs
    }

    /// `progs/loaded` for the progs at `path`, and `map/loaded` (BRIDGE-3.1).
    pub(crate) fn announce(&mut self, path: &str, map: &str) {
        let time = self.world.time();
        let entities = (0..self.world.num_edicts())
            .filter(|&n| self.world.in_use(n))
            .count();
        path.clone_into(&mut self.progs_path);
        self.progs_loaded(path);
        self.events.push((
            "map/loaded",
            json!({
                "map": map,
                "entities": entities,
                "time": time,
                "classnames": self.world.map_classnames(),
            }),
        ));
    }

    /// Pauses the game before its first frame, for `--paused`, and says so to the client
    /// that connects (BRIDGE-3.6).
    pub(crate) fn start_paused(&mut self) {
        self.state = State::Paused;
        self.state_changed(Some(Reason::Pause), None);
    }

    /// Runs one server frame of `frametime` seconds unless paused, then raises the edicts'
    /// events (BRIDGE-3.2); a frame that fails pauses the game with a `qc/error`
    /// (BRIDGE-3.3). Returns whether a frame ran.
    pub(crate) fn frame(&mut self, frametime: f64) -> bool {
        // PHYS-13.14, H2-27.15: with no server, `Host_Frame` runs only `Cbuf_Execute`.
        if self.server == Server::Inactive {
            if self
                .with_progs(|game, progs| game.world.execute_console(progs))
                .is_err()
            {
                tracing::warn!("the progs did not read for the console");
            }
            self.report_console();
            // AGPLAY-1.6: an advance with no level to run is answered.
            self.advanced(AdvanceEnd::NoLevel);
            return false;
        }
        if self.stands() {
            return false;
        }
        let ran = self.with_progs(|game, progs| game.run_frame(progs, frametime));
        let (end, ran) = match ran {
            // A frame stopped at a statement has not run yet: the client's clock stands.
            Ok(FrameEnd::Stopped) => (AdvanceEnd::Breakpoint, false),
            Ok(FrameEnd::Ran) => (AdvanceEnd::Done, true),
            Ok(FrameEnd::Failed) => (AdvanceEnd::Error, true),
            Err(error) => {
                self.fail(None, &WorldError::Progs(error.message));
                (AdvanceEnd::Error, true)
            }
        };
        self.advanced(end);
        ran
    }

    /// A menu's setting, `Cvar_SetValue` (MENU); a failure stops the game as a frame's does
    /// (BRIDGE-3.3).
    pub(crate) fn set_setting(&mut self, name: &str, value: f32) {
        self.set_by(|world, progs| world.set_setting(progs, name, value));
    }

    /// [`Game::set_setting`] for local player `loopback`'s own view (NET-7.12).
    pub(crate) fn set_setting_of(&mut self, loopback: Loopback, name: &str, value: f32) {
        self.set_by(|world, progs| world.set_setting_of(progs, loopback.id(), name, value));
    }

    /// A setting's text, `Cvar_Set`, as a texture manager's callback writes it back
    /// (REND-13.16, REND-13.17); a failure stops the game as a frame's does (BRIDGE-3.3).
    pub(crate) fn set_setting_text(&mut self, name: &str, text: &str) {
        self.set_by(|world, progs| world.cvar_set(progs, name, text));
    }

    /// A setting set by `set`, whose failure stops the game as a frame's does (BRIDGE-3.3).
    fn set_by(&mut self, set: impl FnOnce(&mut World, &Progs<'_>) -> Result<bool, WorldError>) {
        let read = self.with_progs(|game, progs| {
            if let Err(error) = set(&mut game.world, progs) {
                game.fail(Some(progs), &error);
            }
        });
        if let Err(error) = read {
            self.fail(None, &WorldError::Progs(error.message));
        }
    }

    /// The surfaces the settings give in `look`, `settings` holding the texture mode in use:
    /// what the texture managers' callbacks print is printed, and what they write back is
    /// set (REND-13.15 to REND-13.17).
    pub(crate) fn surfaces(&mut self, settings: &mut SurfaceSettings, look: Look) -> Surfaces {
        let world = &self.world;
        let (surfaces, effects) = settings.read(look, world.setting_text(TEXTURE_MODE), |name| {
            world.setting(name)
        });
        for effect in effects {
            match effect {
                SurfaceEffect::Print(line) => self.console_line(&line),
                SurfaceEffect::Set { name, text } => self.set_setting_text(name, text),
            }
        }
        surfaces
    }

    /// Runs the console's buffer alone, `Cbuf_Execute`, in a host frame whose server stands
    /// still because a demo plays (CLIENT-10.6); the commands it forwarded to the server,
    /// which is not the one the client hears.
    pub(crate) fn console_frame(&mut self) -> Vec<Vec<u8>> {
        if self.stands() {
            return Vec::new();
        }
        let ran = self.with_progs(|game, progs| {
            game.world.execute_console(progs);
            game.world.take_client_commands_sent()
        });
        ran.unwrap_or_default()
    }

    /// Moves the player to `origin`, facing `angles`, at rest, as `player/spawn_at` does
    /// (BRIDGE-4.9): for `--view-script`'s `place` (VIEWDIFF-1.4).
    ///
    /// # Errors
    ///
    /// Why the progs did not read or the player could not be moved.
    pub(crate) fn place_player(&mut self, origin: Vec3, angles: [f32; 3]) -> Result<(), Error> {
        self.with_progs(|game, progs| game.world.move_player(progs, origin, angles))
            .map_err(|error| Error::Load(error.message))?
            .map_err(|error| Error::Load(error.to_string()))
    }

    /// How the running progs read: with the header CRC of the game the world runs (QW-1.2).
    pub(crate) fn read_options(&self) -> ReadOptions {
        ReadOptions::of(self.world.game())
    }

    /// Runs `f` with the progs read from its bytes; the error says why they did not read.
    pub(crate) fn with_progs<T>(
        &mut self,
        f: impl FnOnce(&mut Self, &Progs<'_>) -> T,
    ) -> Result<T, RpcError> {
        let bytes = core::mem::take(&mut self.progs);
        let outcome = match Progs::read_with(&bytes, self.read_options()) {
            Ok(progs) => Ok(f(self, &progs)),
            Err(error) => Err(RpcError::new(ErrorCode::InternalError, error.to_string())),
        };
        self.progs = bytes;
        outcome
    }

    /// A level whose spawn, settling or connection `error` stopped, said as `message`: the
    /// console's "`Host_Error: <message>`", as `Host_Error` prints it, and the server stopped,
    /// with nothing more run until a level command loads another (PHYS-13.14, H2-26.8). The
    /// IDE hears it as a failed frame's `qc/error` (BRIDGE-3.3).
    pub(crate) fn stop_server(&mut self, progs: &Progs<'_>, error: &WorldError, message: &str) {
        self.console_line(&format!("Host_Error: {message}\n"));
        self.world.tell_level_ends(progs);
        self.fail(Some(progs), error);
        self.shut_down_server();
    }

    /// `Host_ShutdownServer`, as `CL_Disconnect` calls it for `disconnect` and a start at the
    /// menu (H2-27.15): no level runs until a level command loads one.
    pub(crate) fn shut_down_server(&mut self) {
        self.tell_level_ends();
        self.server = Server::Inactive;
        self.world.shut_down_server();
    }

    /// Ends the level's program before another level loads, so that the next program finds the files
    /// that this one wrote (BUILTIN-18.53, FTEBI-11.7). `host` goes on to that level.
    pub(crate) fn end_program(&mut self, host: &mut HostState) -> OpenProgram {
        self.tell_level_ends();
        let open = self.world.end_program(host);
        self.report_console();
        open
    }

    /// Tells the level's program that the level ends, which it is told once (FTEBI-38.9).
    fn tell_level_ends(&mut self) {
        // No progs that the level runs is one that cannot be read.
        let _told = self.with_progs(|game, progs| game.world.tell_level_ends(progs));
    }

    /// Whether a level runs, `sv.active` (PHYS-13.14, H2-27.15).
    pub(crate) const fn server(&self) -> Server {
        self.server
    }

    /// The `qc/error` of a failed frame, then the pause it causes (BRIDGE-3.3).
    fn fail(&mut self, progs: Option<&Progs<'_>>, error: &WorldError) {
        let time = self.world.time();
        let mut params = Map::new();
        params.insert("message".to_owned(), json!(error.to_string()));
        params.insert("time".to_owned(), json!(time));
        let mut location = None;
        if let WorldError::Frame(run) = error {
            self.failed = Some(run.trace.clone());
            // BRIDGE-3.4: with a .lno each frame names its file and line. The progs are the
            // caller's, or read again when it holds none.
            let bytes = self.progs.clone();
            let read = Progs::read_with(&bytes, self.read_options()).ok();
            if let Some(progs) = progs.or(read.as_ref()) {
                let stack = self.stack_json(progs, &run.trace);
                location = run
                    .trace
                    .iter()
                    .find(|entry| entry.function > 0)
                    .map(|inner| self.location_json(progs, inner.function, inner.statement));
                if let Some(location) = &location {
                    params.insert("location".to_owned(), location.clone());
                }
                params.insert("stack".to_owned(), Value::Array(stack));
            }
        }
        tracing::warn!(%error, "the game stopped");
        self.events.push(("qc/error", Value::Object(params)));
        self.state = State::Paused;
        self.state_changed(Some(Reason::Error), location);
    }

    /// `edict/spawned`, `edict/removed` and `edict/changed` for what happened since the last
    /// report (BRIDGE-3.1, BRIDGE-3.2).
    fn report_changes(&mut self, progs: &Progs<'_>) {
        let time = self.world.time();
        for change in self.world.take_changes(progs) {
            self.events.push(match change {
                EdictChange::Spawned { edict, classname } => (
                    "edict/spawned",
                    json!({ "edict": edict, "classname": classname, "time": time }),
                ),
                EdictChange::Removed(edict) => {
                    ("edict/removed", json!({ "edict": edict, "time": time }))
                }
                EdictChange::Changed { edict, fields } => (
                    "edict/changed",
                    json!({ "edict": edict, "fields": named_json(&fields), "time": time }),
                ),
            });
        }
    }

    /// `state/changed` to the state now, with why and where (BRIDGE-3.3).
    fn state_changed(&mut self, reason: Option<Reason>, location: Option<Value>) {
        let mut params = Map::new();
        let state = match self.state {
            State::Running => "running",
            State::Paused => "paused",
        };
        params.insert("state".to_owned(), json!(state));
        params.insert("time".to_owned(), json!(self.world.time()));
        if let Some(reason) = reason {
            params.insert("reason".to_owned(), json!(reason.name()));
        }
        if let Some(location) = location {
            params.insert("location".to_owned(), location);
        }
        self.events.push(("state/changed", Value::Object(params)));
    }

    fn time(&self) -> Value {
        json!({ "time": self.world.time() })
    }

    fn require_paused(&self) -> Result<(), RpcError> {
        match self.state {
            State::Paused => Ok(()),
            State::Running => Err(RpcError::new(
                ErrorCode::NotPaused,
                "the game is running; pause it first",
            )),
        }
    }

    /// BRIDGE-4.6: a command that changes the world at once is refused while a frame is
    /// stopped at a statement, since going on replays the frame from before it (WORLD-9.2).
    fn require_between_frames(&self) -> Result<(), RpcError> {
        match self.halted {
            None => Ok(()),
            Some(_) => Err(RpcError::new(
                ErrorCode::StoppedInFrame,
                "a frame is stopped at a statement; step or resume to its end first",
            )),
        }
    }

    /// The console's printed lines since the last report, as `console/line` (BRIDGE-3.1) and
    /// for the console on the screen.
    pub(crate) fn report_console(&mut self) {
        for line in self.world.take_console_output() {
            let text = String::from_utf8_lossy(&line).into_owned();
            self.console_line(&text);
        }
    }

    /// The lines the console printed since the last call, from the player's typing, the
    /// progs, the bridge or the host, each ending with its line feed.
    pub(crate) fn take_printed(&mut self) -> Vec<Vec<u8>> {
        core::mem::take(&mut self.printed)
    }

    /// A line typed into the console on the screen run through qs-sim's console path, as
    /// `Key_Console`'s `Cbuf_AddText` and the next frame's `Cbuf_Execute` run it (CON-4.2); what
    /// it printed waits in [`Game::take_printed`].
    pub(crate) fn type_console(&mut self, line: &[u8]) {
        self.world.console(&String::from_utf8_lossy(line));
        self.world.console("\n");
        if self
            .with_progs(|game, progs| game.world.execute_console(progs))
            .is_err()
        {
            tracing::warn!("the progs did not read for the console");
        }
        self.report_console()
    }

    /// `line` run on local player `loopback`'s own console (NET-7.12), what it prints kept for
    /// the console on the screen; the client's commands it meets wait for
    /// [`Game::take_client_commands_of`].
    pub(crate) fn type_console_as(&mut self, loopback: Loopback, line: &[u8]) {
        let text = String::from_utf8_lossy(line).into_owned();
        let ran = self.with_progs(|game, progs| {
            game.world.execute_console_as(progs, loopback.id(), &text);
        });
        if ran.is_err() {
            tracing::warn!("the progs did not read for the console");
        }
        self.report_console();
    }

    /// The client's commands local player `loopback`'s console met since the last call, the
    /// buttons and impulses its keys hold among them (NET-7.12).
    pub(crate) fn take_client_commands_of(&mut self, loopback: Loopback) -> Vec<ClientCommand> {
        self.world.take_client_commands_of(loopback.id())
    }

    /// Whether a stop in a spawn function holds the level's load (WORLD-9.7): no client has
    /// entered yet.
    pub(crate) const fn holds_load(&self) -> bool {
        self.loading.holds()
    }

    /// The local players after the first, in the order they joined (NET-7.13).
    pub(crate) fn local_players(&self) -> &[LocalPlayer] {
        &self.local_players
    }

    /// Local player `number` joined in the first free slot (L-86, NET-7.13), its name sent;
    /// `None` when every slot is active.
    ///
    /// # Errors
    ///
    /// Why it did not join.
    pub(crate) fn join_local_player(
        &mut self,
        number: u8,
    ) -> Result<Option<LocalPlayer>, SeatError> {
        let joined = self
            .with_progs(|game, progs| Loopback::join(&mut game.world, progs))
            .map_err(|error| SeatError::Progs(error.message))?
            .map_err(SeatError::Spawn)?;
        Ok(joined.map(|loopback| self.welcome(LocalPlayer { number, loopback })))
    }

    /// `player` in the game: it sends its name, and the game keeps it for the next level.
    fn welcome(&mut self, player: LocalPlayer) -> LocalPlayer {
        self.world
            .client_command(player.loopback.id(), player.name_line());
        self.local_players.push(player);
        player
    }

    /// Brings each of `players` back into this level in the slot it had (NET-7.13); one a
    /// QuakeWorld server kept in its slot plays on, signing on again itself (QW-22.4).
    fn rejoin_local_players(&mut self, players: Vec<LocalPlayer>) {
        for player in players {
            let kept = match self.world.game() {
                GameKind::QuakeWorld => self.world.is_client_active(player.loopback.id()),
                GameKind::Quake | GameKind::Hexen2 => false,
            };
            if kept {
                self.local_players.push(player);
                continue;
            }
            let rejoined =
                self.with_progs(|game, progs| player.loopback.rejoin(&mut game.world, progs));
            match rejoined {
                Ok(Ok(Some(_))) => {
                    self.welcome(player);
                }
                Ok(Ok(None)) => {
                    tracing::warn!(player = player.number, "a player's slot was taken");
                }
                Ok(Err(error)) => {
                    tracing::warn!(%error, player = player.number, "a player did not join");
                }
                Err(error) => tracing::warn!(error = %error.message, "the players did not join"),
            }
        }
    }

    /// Local player `loopback` leaves, as its window closes: dropped from its slot (NET-7.9),
    /// and not brought into the next level.
    pub(crate) fn leave(&mut self, loopback: Loopback) {
        self.local_players
            .retain(|player| player.loopback != loopback);
        let left = self.with_progs(|game, progs| game.world.disconnect(progs, loopback.id()));
        match left {
            Ok(Ok(())) => {}
            Ok(Err(error)) => self.fail(None, &error),
            Err(error) => tracing::warn!(error = %error.message, "a player did not leave"),
        }
    }

    /// The command or setting `partial` completes to (CON-4.3).
    pub(crate) fn complete(&self, partial: &[u8]) -> Option<Vec<u8>> {
        self.world
            .complete(&String::from_utf8_lossy(partial))
            .map(String::into_bytes)
    }

    /// Whether the game stands still: paused with no `advance` running (AGPLAY-1.5), or its
    /// load held, so the server runs no frame and a QuakeWorld client's clock stands with it
    /// (QW-21.12).
    pub(crate) fn stands(&self) -> bool {
        (self.state == State::Paused && !self.advancing()) || self.loading.holds()
    }

    /// Whether the game is paused, when a click in its window picks rather than captures
    /// the mouse (BRIDGE-3.5).
    pub(crate) fn paused(&self) -> bool {
        self.state == State::Paused
    }

    /// A primary click at `x`, `y`, fractions of the window from its top left, while paused:
    /// `edict/picked` with the edict the ray from the eye hits, if any (BRIDGE-3.5).
    pub(crate) fn clicked(&mut self, x: f32, y: f32) {
        if !self.paused() {
            return;
        }
        let params = json!({ "x": x, "y": y });
        let picked = self.with_progs(|game, progs| game.pick(progs, &params));
        match picked.and_then(|result| result) {
            Ok(result) => {
                if let Some(edict) = result.get("edict") {
                    let time = self.world.time();
                    self.events
                        .push(("edict/picked", json!({ "edict": edict, "time": time })));
                }
            }
            Err(error) => tracing::debug!(message = %error.message, "the click picked nothing"),
        }
    }
}

/// The local time `Sys_DateTimeString` gives, for the comment of a Hexen II level the hub
/// keeps (H2-16.2).
fn local_stamp() -> SaveStamp {
    let now = jiff::ZonedDateTime::now();
    let two = |value: i8| u8::try_from(value).unwrap_or_default();
    SaveStamp::new(
        two(now.month()),
        two(now.day()),
        u16::try_from(now.year()).unwrap_or_default(),
        two(now.hour()),
        two(now.minute()),
    )
}

#[cfg(test)]
pub(crate) mod tests;
