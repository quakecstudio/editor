// SPDX-License-Identifier: GPL-3.0-or-later

//! An agent's play of the running game (`docs/spec/agent-play.md`, AGPLAY-1): `input` holds and
//! releases the player's buttons as their keys' `+` and `-` commands do and turns the view, and
//! `advance` runs whole host frames on a stopped clock.
//!
//! Implements AGPLAY-1.

use std::collections::BTreeSet;

use qc_progs::Game as GameKind;
use qs_bridge::{ErrorCode, Id, RpcError};
use serde_json::{Value, json};

use super::{Game, Reason, Server, State};

/// The most host frames one `advance` runs (AGPLAY-1.5): ten seconds of 1/72.
pub(crate) const MOST_FRAMES: u32 = 720;

/// A button an agent holds (AGPLAY-1.2): INPUT-2's buttons a player moves, fights and uses
/// with, and Hexen II's crouch (H2-17.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum AgentButton {
    Forward,
    Back,
    MoveLeft,
    MoveRight,
    MoveUp,
    MoveDown,
    Jump,
    Attack,
    Use,
    Speed,
    Crouch,
}

impl AgentButton {
    /// Every button with its name, the word after its `+` and `-` commands.
    const ALL: [(&'static str, Self); 11] = [
        ("forward", Self::Forward),
        ("back", Self::Back),
        ("moveleft", Self::MoveLeft),
        ("moveright", Self::MoveRight),
        ("moveup", Self::MoveUp),
        ("movedown", Self::MoveDown),
        ("jump", Self::Jump),
        ("attack", Self::Attack),
        ("use", Self::Use),
        ("speed", Self::Speed),
        ("crouch", Self::Crouch),
    ];

    fn named(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(word, _)| *word == name)
            .map(|(_, button)| *button)
    }

    fn word(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(_, button)| *button == self)
            .map_or("", |(word, _)| word)
    }

    /// Whether `game` has it: crouch is Hexen II's alone (H2-17.7).
    const fn in_game(self, game: GameKind) -> bool {
        match (self, game) {
            (Self::Crouch, GameKind::Quake | GameKind::QuakeWorld) => false,
            (Self::Crouch, GameKind::Hexen2)
            | (
                Self::Forward
                | Self::Back
                | Self::MoveLeft
                | Self::MoveRight
                | Self::MoveUp
                | Self::MoveDown
                | Self::Jump
                | Self::Attack
                | Self::Use
                | Self::Speed,
                _,
            ) => true,
        }
    }
}

/// Hexen II's inventory keys (H2-23.8): `invleft`, `invright` and `invuse`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Inventory {
    Left,
    Right,
    Use,
}

impl Inventory {
    fn named(name: &str) -> Option<Self> {
        match name {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "use" => Some(Self::Use),
            _ => None,
        }
    }

    const fn command(self) -> &'static str {
        match self {
            Self::Left => "invleft",
            Self::Right => "invright",
            Self::Use => "invuse",
        }
    }
}

/// How `input` turns the player's view (AGPLAY-1.3), pitch then yaw in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Turn {
    /// By so much from where it looks.
    By([f32; 2]),
    /// To these angles.
    To([f32; 2]),
}

impl Turn {
    /// The view's pitch and yaw after the turn from `angles`.
    pub(crate) fn applied(self, [pitch, yaw]: [f32; 2]) -> [f32; 2] {
        match self {
            Self::By([by_pitch, by_yaw]) => [pitch + by_pitch, yaw + by_yaw],
            Self::To(angles) => angles,
        }
    }

    fn of(params: &Value) -> Option<Self> {
        let angles = |value: &Value| -> Option<[f32; 2]> {
            let pair = value.as_array()?;
            let number = |n: usize| pair.get(n).and_then(Value::as_f64).map(super::f64_to_f32);
            Some([number(0)?, number(1)?])
        };
        let turn = params.get("turn")?;
        turn.get("by")
            .and_then(angles)
            .map(Self::By)
            .or_else(|| turn.get("to").and_then(angles).map(Self::To))
    }
}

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
    held: BTreeSet<AgentButton>,
    turn: Option<Turn>,
    advance: Option<Advance>,
}

impl Game {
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
        let game = self.world.game();
        let invalid = |message: String| RpcError::new(ErrorCode::InvalidParams, message);
        let held = match params.get("buttons").and_then(Value::as_array) {
            Some(names) => {
                let mut held = BTreeSet::new();
                for name in names {
                    let name = name.as_str().unwrap_or_default();
                    let button = AgentButton::named(name)
                        .filter(|button| button.in_game(game))
                        .ok_or_else(|| invalid(format!("this game has no button {name}")))?;
                    held.insert(button);
                }
                Some(held)
            }
            None => None,
        };
        let inventory = match params.get("inventory").and_then(Value::as_str) {
            Some(name) => match (Inventory::named(name), game) {
                (Some(inventory), GameKind::Hexen2) => Some(inventory),
                (Some(_), GameKind::Quake | GameKind::QuakeWorld) => {
                    return Err(invalid("only Hexen II has an inventory".to_owned()));
                }
                (None, _) => return Err(invalid(format!("no inventory key {name}"))),
            },
            None => None,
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
        if let Some(impulse) = params.get("impulse").and_then(Value::as_u64) {
            lines.push(format!("impulse {impulse}"));
        }
        if let Some(inventory) = inventory {
            lines.push(inventory.command().to_owned());
        }
        if let Some(turn) = Turn::of(params) {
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
    pub(crate) const fn take_turn(&mut self) -> Option<Turn> {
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
            .filter(|n| (1..=MOST_FRAMES).contains(n))
            .ok_or_else(|| {
                RpcError::new(
                    ErrorCode::InvalidParams,
                    format!("frames is a whole number from 1 to {MOST_FRAMES}"),
                )
            })?;
        if self.state == State::Running {
            self.state = State::Paused;
            self.state_changed(Some(Reason::Pause), None);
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
    pub(super) fn advanced(&mut self, end: AdvanceEnd) {
        let Some(advance) = self.agent.advance.as_mut() else {
            return;
        };
        advance.ran = advance.ran.saturating_add(1);
        if end == AdvanceEnd::Done && advance.ran < advance.asked {
            return;
        }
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
