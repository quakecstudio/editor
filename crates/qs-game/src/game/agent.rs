// SPDX-License-Identifier: GPL-3.0-or-later

//! An agent's play of the running game (`docs/spec/agent-play.md`, AGPLAY-1): `input` holds and
//! releases the player's buttons as their keys' `+` and `-` commands do and turns the view, and
//! `advance` runs whole host frames on a stopped clock.
//!
//! Implements AGPLAY-1.

use std::collections::BTreeSet;

use qc_progs::Game as GameKind;
use qs_bridge::{
    ErrorCode, Id, MOST_ADVANCE_FRAMES, PlayerButton, PlayerInput, RpcError, ViewTurn,
};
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

/// What the agent asked of the player: the buttons it holds, the turn the next move makes and
/// the `advance` running.
#[derive(Clone, Debug, Default)]
pub(crate) struct AgentPlay {
    held: BTreeSet<PlayerButton>,
    turn: Option<ViewTurn>,
    advance: Option<Advance>,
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

    /// Answers the running `advance` as ended by `end`, with the frames it ran.
    pub(super) fn end_advance(&mut self, end: AdvanceEnd) {
        let Some(advance) = self.agent.advance.take() else {
            return;
        };
        let result = json!({
            "frames": advance.ran,
            "end": end.name(),
            "time": self.world.time(),
        });
        self.responses.push((advance.id, Ok(result)));
    }
}

#[cfg(test)]
mod tests;
