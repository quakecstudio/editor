// SPDX-License-Identifier: GPL-3.0-or-later

//! An agent's checkpoints (`docs/spec/agent-play.md`, AGPLAY-3.5 to AGPLAY-3.8): a named copy
//! of the whole running game, its world and the host's half beside it, kept until the game
//! stops and put back in its place.
//!
//! Implements AGPLAY-3.5 to AGPLAY-3.8.

use std::collections::{BTreeMap, BTreeSet};

use qs_bots::{BotMinds, Mind, Walk};
use qs_bridge::{ErrorCode, Id, PlayerButton, RpcError};
use qs_client::Client;
use qs_sim::World;
use qs_sim::input::Input;
use serde_json::{Value, json};

use super::super::{Game, Reason, Server, State};
use super::until::Heard;
use super::view::Visited;
use super::{Told, Waiting, digest, refused};
use crate::load::Rand;
use crate::seats::{LocalPlayer, Seat};

/// The most copies kept (AGPLAY-3.8, `AGPLAY_MOST_CHECKPOINTS`).
const MOST_CHECKPOINTS: usize = 32;

/// The longest name, in bytes (AGPLAY-3.5, `AGPLAY_NAME_BYTES`).
const NAME_BYTES: usize = 64;

/// The host's half of a copy (AGPLAY-3.5): the player's client, the buttons and the impulse
/// its keys hold, the client's random source and each other local player's seat with its keys.
#[derive(Clone)]
pub(crate) struct PlayerCopy {
    pub(crate) client: Client,
    pub(crate) input: Input,
    pub(crate) rand: Rand,
    pub(crate) seats: Vec<(Seat, Input)>,
}

/// What a host holds beside the game an agent plays (AGPLAY-3.5): its player's client, read
/// for the digest, and the rest a copy takes and puts back.
pub(crate) trait PlayerSide {
    /// The player's client, as it read the last frame.
    fn client(&self) -> &Client;
    /// Whether a demo plays, in the server's place (CLIENT-10.6).
    fn plays_demo(&self) -> bool;
    /// A copy of the host's half.
    fn copy(&self) -> PlayerCopy;
    /// The host's half put back from a copy.
    fn put_back(&mut self, copy: PlayerCopy);
}

/// A client alone is the host's half of a game with no other local player, as the tests and
/// a client with no window keep it.
impl PlayerSide for Client {
    fn client(&self) -> &Client {
        self
    }

    fn plays_demo(&self) -> bool {
        false
    }

    fn copy(&self) -> PlayerCopy {
        PlayerCopy {
            client: self.clone(),
            input: Input::default(),
            rand: Rand::new(),
            seats: Vec::new(),
        }
    }

    fn put_back(&mut self, copy: PlayerCopy) {
        *self = copy.client;
    }
}

/// A copy of the running game (AGPLAY-3.5).
pub(super) struct Checkpoint {
    world: World,
    held: BTreeSet<PlayerButton>,
    /// The cubes visited on the level (AGPLAY-5.3).
    visited: Visited,
    /// The edicts listed on the level (AGPLAY-4.13).
    listed: BTreeSet<usize>,
    /// The edicts whose sounds were told on the level (AGPLAY-4.20).
    heard: BTreeMap<usize, Heard>,
    /// How much of what was heard the digests had given (AGPLAY-2.17).
    told: Told,
    /// The mind that looks for the exit (AGPLAY-6.4).
    finder: Option<Mind>,
    bots: BotMinds,
    local_players: Vec<LocalPlayer>,
    player: PlayerCopy,
}

/// How a `restore` went (AGPLAY-3.6).
pub(super) enum Restored {
    /// Answered: the digest, or why it was refused.
    Done(Result<Value, RpcError>),
    /// The copy's level was asked for, and loads in the next host frame.
    Loading,
}

/// Whether a `restore` asked for its copy's level (AGPLAY-3.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LevelAsked {
    /// Not yet: the copy is of the running level, or its level is asked for now.
    No,
    /// It was, in the host frame before.
    Yes,
}

/// The `name` of a `checkpoint` or `restore` (AGPLAY-3.5): a string of 1 to [`NAME_BYTES`]
/// bytes.
fn name_param(params: &Value) -> Result<String, RpcError> {
    params
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| (1..=NAME_BYTES).contains(&name.len()))
        .map(str::to_owned)
        .ok_or_else(|| {
            RpcError::new(
                ErrorCode::InvalidParams,
                format!("name is a string of 1 to {NAME_BYTES} bytes"),
            )
        })
}

/// `-32602` (invalid params): every copy there is room for is kept (AGPLAY-3.8).
fn full() -> RpcError {
    refused(&format!(
        "{MOST_CHECKPOINTS} checkpoints are kept; reuse a name"
    ))
}

impl Game {
    /// Why the game cannot be copied or put back now (AGPLAY-3.8): a frame stopped at a
    /// statement, or no level running or one loading. Checked when a copy is asked for and
    /// again when it is made or put back, as a frame runs between the two.
    fn require_level(&self) -> Result<(), RpcError> {
        self.require_between_frames()?;
        if self.server == Server::Inactive || self.loading.holds() {
            return Err(refused("no level runs"));
        }
        Ok(())
    }

    /// Why a copy cannot be asked for now (AGPLAY-3.8): as [`Self::require_level`], or an
    /// advance running.
    fn require_copyable(&self) -> Result<(), RpcError> {
        self.require_level()?;
        if self.agent.advance.is_some() || self.agent.routing.is_some() {
            return Err(refused("an advance or a walk is running"));
        }
        Ok(())
    }

    /// Whether a copy named `name` would be one more than [`MOST_CHECKPOINTS`] (AGPLAY-3.8):
    /// a name kept or asked for already is kept again in its place.
    fn checkpoints_full(&self, name: &str) -> bool {
        let mut names: BTreeSet<&str> = self.agent.checkpoints.keys().map(String::as_str).collect();
        for waiting in &self.agent.waiting {
            if let Waiting::Checkpoint { name: asked, .. } = waiting {
                names.insert(asked);
            }
        }
        !names.contains(name) && names.len() >= MOST_CHECKPOINTS
    }

    /// `checkpoint` (AGPLAY-3.5): the copy is made once the client has read the frame.
    pub(in super::super) fn ask_checkpoint(
        &mut self,
        id: &Id,
        params: &Value,
    ) -> Result<(), RpcError> {
        self.require_copyable()?;
        let name = name_param(params)?;
        if self.checkpoints_full(&name) {
            return Err(full());
        }
        self.agent.waiting.push(Waiting::Checkpoint {
            id: id.clone(),
            name,
        });
        Ok(())
    }

    /// `restore` (AGPLAY-3.6): the copy is put back once the client has read the frame.
    pub(in super::super) fn ask_restore(
        &mut self,
        id: &Id,
        params: &Value,
    ) -> Result<(), RpcError> {
        self.require_copyable()?;
        let name = name_param(params)?;
        let pending = self.agent.waiting.iter().any(
            |waiting| matches!(waiting, Waiting::Checkpoint { name: asked, .. } if *asked == name),
        );
        if !pending && !self.agent.checkpoints.contains_key(&name) {
            return Err(refused(&format!("no checkpoint is named {name}")));
        }
        self.agent.waiting.push(Waiting::Restore {
            id: id.clone(),
            name,
            asked: LevelAsked::No,
        });
        Ok(())
    }

    /// The copy named `name` made of the game and `side` (AGPLAY-3.5), with its name, map and
    /// time.
    pub(super) fn keep_checkpoint(
        &mut self,
        name: String,
        side: &impl PlayerSide,
    ) -> Result<Value, RpcError> {
        if side.plays_demo() {
            return Err(refused("a demo plays"));
        }
        self.require_level()?;
        if !self.agent.checkpoints.contains_key(&name)
            && self.agent.checkpoints.len() >= MOST_CHECKPOINTS
        {
            return Err(full());
        }
        let answer = json!({
            "name": name,
            "map": self.world.map(),
            "time": self.world.time(),
        });
        let checkpoint = Checkpoint {
            world: self.world.clone(),
            held: self.agent.held.clone(),
            visited: self.agent.visited.clone(),
            listed: self.agent.listed.clone(),
            heard: self.agent.heard.clone(),
            told: self.agent.told,
            finder: self.agent.finder.clone(),
            bots: self.bots.minds(),
            local_players: self.local_players.clone(),
            player: side.copy(),
        };
        self.agent.checkpoints.insert(name, checkpoint);
        Ok(answer)
    }

    /// The copy named `name` put back in place of the game and `side` (AGPLAY-3.6), the game
    /// paused, answered with the digest; a copy of another level has that level loaded first,
    /// `asked` saying whether it was.
    pub(super) fn restore_checkpoint(
        &mut self,
        name: &str,
        asked: LevelAsked,
        side: &mut impl PlayerSide,
    ) -> Restored {
        if side.plays_demo() {
            return Restored::Done(Err(refused("a demo plays")));
        }
        let Some(checkpoint) = self.agent.checkpoints.get(name) else {
            return Restored::Done(Err(refused(&format!("no checkpoint is named {name}"))));
        };
        if asked == LevelAsked::No
            && let Err(error) = self.require_level()
        {
            return Restored::Done(Err(error));
        }
        let map = checkpoint.world.map().to_owned();
        if map != self.world.map() {
            return match asked {
                // The `map` asked for runs in the host frame after it was asked: a level that
                // did not load then, or loaded and is not the copy's, did not load.
                LevelAsked::Yes => Restored::Done(Err(RpcError::new(
                    ErrorCode::InternalError,
                    format!("level {map} did not load"),
                ))),
                LevelAsked::No => {
                    // AGPLAY-3.6: the copy's level is loaded as `map` loads it, paused.
                    if self.state == State::Running {
                        self.state = State::Paused;
                        self.state_changed(Some(Reason::Pause), None);
                    }
                    self.world.console(&format!("map {map}\n"));
                    if let Err(error) =
                        self.with_progs(|game, progs| game.world.execute_console(progs))
                    {
                        return Restored::Done(Err(error));
                    }
                    self.report_console();
                    Restored::Loading
                }
            };
        }
        // AGPLAY-3.6: the breakpoints stay as the IDE last set them, with the debugger the
        // world that ran had.
        let debugger = self.world.debugger().cloned();
        self.world = checkpoint.world.clone();
        self.world.set_debugger(debugger);
        self.agent.held = checkpoint.held.clone();
        self.agent.visited = checkpoint.visited.clone();
        self.agent.listed = checkpoint.listed.clone();
        self.agent.heard = checkpoint.heard.clone();
        self.agent.told = checkpoint.told;
        self.agent.finder.clone_from(&checkpoint.finder);
        self.agent.steers = None;
        self.agent.avoided.clear();
        self.agent.walked = Walk::default();
        self.agent.turn = None;
        self.bots.set_minds(checkpoint.bots.clone());
        self.local_players = checkpoint.local_players.clone();
        side.put_back(checkpoint.player.clone());
        // AGPLAY-3.6: the edits held for the world that ran and the debugger's copy of its
        // frame go with it.
        self.held.clear();
        self.snapshot = None;
        if self.state == State::Running {
            self.state = State::Paused;
            self.state_changed(Some(Reason::Pause), None);
        }
        Restored::Done(self.with_progs(|game, progs| {
            game.digest(progs, side.client(), digest::Listing::default())
        }))
    }
}
