// SPDX-License-Identifier: GPL-3.0-or-later

//! An agent's play of the running game (`docs/spec/agent-play.md`, AGPLAY-1, AGPLAY-2):
//! `input` holds and releases the player's buttons as their keys' `+` and `-` commands do and
//! turns the view, `advance` runs whole host frames on a stopped clock, and `state` and each
//! `advance` answer with the state digest.
//!
//! Implements AGPLAY-1 and AGPLAY-2.

use std::collections::BTreeSet;

use qc_progs::Game as GameKind;
use qs_bridge::{
    ErrorCode, Id, MOST_ADVANCE_FRAMES, PlayerButton, PlayerInput, RpcError, ViewTurn,
};
use qs_client::Client;
use serde_json::{Value, json};

use super::{Game, Reason, Server, State};

/// How an `advance` ended (AGPLAY-1.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AdvanceEnd {
    /// Every frame asked for ran.
    Done,
    /// A frame stopped with a run error, which paused the game (BRIDGE-3.3).
    Error,
    /// A frame stopped at a breakpoint (WORLD-9.6).
    Breakpoint,
    /// The server stopped, so no level runs (PHYS-13.14).
    NoLevel,
}

impl AdvanceEnd {
    const fn name(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Error => "error",
            Self::Breakpoint => "breakpoint",
            Self::NoLevel => "no_level",
        }
    }
}

/// An `advance` running: its request, the frames it asked for and those run.
#[derive(Clone, Debug)]
pub(crate) struct Advance {
    id: Id,
    asked: u32,
    ran: u32,
}

/// A request answered with the state digest once the client has read the frame's messages
/// (AGPLAY-2.1, AGPLAY-2.2).
#[derive(Clone, Debug)]
enum Waiting {
    /// `state`, listing the entities within `radius`.
    State { id: Id, radius: f64 },
    /// An `advance` that ended, with its answer but the digest.
    Advance { id: Id, ended: Value },
}

impl Waiting {
    const fn id(&self) -> &Id {
        match self {
            Self::State { id, .. } | Self::Advance { id, .. } => id,
        }
    }
}

/// What the agent asked of the player: the buttons it holds, the turn the next move makes, the
/// `advance` running and the requests waiting for the digest.
#[derive(Clone, Debug, Default)]
pub(crate) struct AgentPlay {
    held: BTreeSet<PlayerButton>,
    turn: Option<ViewTurn>,
    advance: Option<Advance>,
    waiting: Vec<Waiting>,
}

impl Game {
    /// Whether the game has `button`: crouch is Hexen II's alone (H2-17.7).
    fn has_button(&self, button: PlayerButton) -> bool {
        match (button, self.world.game()) {
            (PlayerButton::Crouch, GameKind::Quake | GameKind::QuakeWorld) => false,
            (PlayerButton::Crouch, GameKind::Hexen2)
            | (
                PlayerButton::Forward
                | PlayerButton::Back
                | PlayerButton::MoveLeft
                | PlayerButton::MoveRight
                | PlayerButton::MoveUp
                | PlayerButton::MoveDown
                | PlayerButton::Jump
                | PlayerButton::Attack
                | PlayerButton::Use
                | PlayerButton::Speed,
                _,
            ) => true,
        }
    }

    /// `input` (AGPLAY-1.1 to AGPLAY-1.4): the console lines a player's keys would run, each
    /// button newly held its `+` command and each let go its `-` command, the impulse and Hexen
    /// II's inventory keys, run now through the console so the client's commands meet them
    /// before the next move; the turn waits for the next move.
    pub(super) fn input(
        &mut self,
        progs: &qc_progs::Progs<'_>,
        params: &Value,
    ) -> Result<Value, RpcError> {
        self.require_between_frames()?;
        let invalid = |message: String| RpcError::new(ErrorCode::InvalidParams, message);
        let input: PlayerInput = serde_json::from_value(params.clone())
            .map_err(|error| invalid(format!("input does not read: {error}")))?;
        let game = self.world.game();
        let held = match input.buttons {
            Some(buttons) => {
                let mut held = BTreeSet::new();
                for button in buttons {
                    if !self.has_button(button) {
                        return Err(invalid(format!(
                            "this game has no button {}",
                            button.word()
                        )));
                    }
                    held.insert(button);
                }
                Some(held)
            }
            None => None,
        };
        let inventory = match (input.inventory, game) {
            (Some(_), GameKind::Quake | GameKind::QuakeWorld) => {
                return Err(invalid("only Hexen II has an inventory".to_owned()));
            }
            (inventory, _) => inventory,
        };
        let mut lines = Vec::new();
        if let Some(held) = held {
            for button in self.agent.held.difference(&held) {
                lines.push(format!("-{}", button.word()));
            }
            for button in held.difference(&self.agent.held) {
                lines.push(format!("+{}", button.word()));
            }
            self.agent.held = held;
        }
        if let Some(impulse) = input.impulse {
            lines.push(format!("impulse {impulse}"));
        }
        if let Some(inventory) = inventory {
            lines.push(inventory.command().to_owned());
        }
        if let Some(turn) = input.turn {
            self.agent.turn = Some(turn);
        }
        if !lines.is_empty() {
            lines.push(String::new());
            self.world.console(&lines.join("\n"));
            self.world.execute_console(progs);
            self.report_console();
        }
        Ok(self.time())
    }

    /// The turn `input` asked for since the last call, for the next move (AGPLAY-1.3).
    pub(crate) const fn take_turn(&mut self) -> Option<ViewTurn> {
        self.agent.turn.take()
    }

    /// `advance` (AGPLAY-1.5): the game paused if it ran, then `frames` host frames run as if
    /// it ran, the answer coming once they have.
    pub(super) fn ask_advance(&mut self, id: &Id, params: &Value) -> Result<(), RpcError> {
        self.require_between_frames()?;
        if self.server == Server::Inactive || self.loading.holds() {
            return Err(RpcError::new(ErrorCode::InvalidParams, "no level runs"));
        }
        if self.agent.advance.is_some() {
            return Err(RpcError::new(
                ErrorCode::InvalidParams,
                "an advance is running",
            ));
        }
        let asked = params
            .get("frames")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| (1..=MOST_ADVANCE_FRAMES).contains(n))
            .ok_or_else(|| {
                RpcError::new(
                    ErrorCode::InvalidParams,
                    format!("frames is a whole number from 1 to {MOST_ADVANCE_FRAMES}"),
                )
            })?;
        if self.state == State::Running {
            self.state = State::Paused;
            self.state_changed(Some(Reason::Pause), None);
        }
        // AGPLAY-1.10: the edits held while paused apply before the first frame, as `resume`
        // applies them (BRIDGE-4.4), so the frames play with them.
        if let Err(error) = self.with_progs(Self::apply_held) {
            tracing::warn!(error = %error.message, "the held edits were not applied");
        }
        self.agent.advance = Some(Advance {
            id: id.clone(),
            asked,
            ran: 0,
        });
        Ok(())
    }

    /// Whether an `advance` runs frames on the stopped clock (AGPLAY-1.5).
    pub(crate) const fn advancing(&self) -> bool {
        self.agent.advance.is_some()
    }

    /// Counts a host frame of the running `advance` that ended as `end`, answering it once
    /// every frame asked for ran or a frame stopped (AGPLAY-1.6).
    pub(crate) fn advanced(&mut self, end: AdvanceEnd) {
        let Some(advance) = self.agent.advance.as_mut() else {
            return;
        };
        advance.ran = advance.ran.saturating_add(1);
        if end == AdvanceEnd::Done && advance.ran < advance.asked {
            return;
        }
        self.end_advance(end);
    }

    /// Ends the running `advance` as `end`, with the frames it ran; it is answered with the
    /// digest once the client has read the frame's messages (AGPLAY-2.2).
    pub(super) fn end_advance(&mut self, end: AdvanceEnd) {
        let Some(advance) = self.agent.advance.take() else {
            return;
        };
        let ended = json!({
            "frames": advance.ran,
            "end": end.name(),
            "time": self.world.time(),
        });
        self.agent.waiting.push(Waiting::Advance {
            id: advance.id,
            ended,
        });
    }

    /// `state` (AGPLAY-2.1): answered with the digest once the client has read the frame's
    /// messages, listing the entities within `radius`, [`digest::DEFAULT_RADIUS`] when absent.
    pub(super) fn ask_state(&mut self, id: &Id, params: &Value) -> Result<(), RpcError> {
        let radius = match params.get("radius") {
            None | Some(Value::Null) => digest::DEFAULT_RADIUS,
            Some(radius) => radius
                .as_f64()
                .filter(|r| r.is_finite() && *r > 0.0)
                .ok_or_else(|| {
                    RpcError::new(ErrorCode::InvalidParams, "radius is a number above 0")
                })?,
        };
        self.agent.waiting.push(Waiting::State {
            id: id.clone(),
            radius,
        });
        Ok(())
    }

    /// Answers the requests waiting for the digest (AGPLAY-2.1, AGPLAY-2.2), `client` having
    /// read the last frame's messages: the hosts call it as the bridge is served.
    pub(crate) fn answer_play(&mut self, client: &Client) {
        if self.agent.waiting.is_empty() {
            return;
        }
        let waiting = core::mem::take(&mut self.agent.waiting);
        let answered = self.with_progs(|game, progs| {
            waiting
                .iter()
                .map(|waiting| match waiting {
                    Waiting::State { radius, .. } => game.digest(progs, client, *radius),
                    Waiting::Advance { ended, .. } => {
                        let mut ended = ended.clone();
                        let state = game.digest(progs, client, digest::DEFAULT_RADIUS);
                        if let Some(ended) = ended.as_object_mut() {
                            ended.insert("state".to_owned(), state);
                        }
                        ended
                    }
                })
                .collect::<Vec<_>>()
        });
        match answered {
            Ok(answered) => {
                let ids = waiting.iter().map(|waiting| waiting.id().clone());
                self.responses.extend(ids.zip(answered.into_iter().map(Ok)));
            }
            // An advance keeps its frames and end without the digest; a `state` has nothing.
            Err(error) => {
                self.responses
                    .extend(waiting.into_iter().map(|waiting| match waiting {
                        Waiting::State { id, .. } => (id, Err(error.clone())),
                        Waiting::Advance { id, ended } => (id, Ok(ended)),
                    }));
            }
        }
    }
}

mod digest;
#[cfg(test)]
mod tests;
