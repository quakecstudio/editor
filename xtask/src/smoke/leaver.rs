// SPDX-License-Identifier: GPL-3.0-or-later

//! The player that finishes a level in the smoke test: `game.find_exit`, which has a bot's mind look
//! for the exit from what the player has seen (AGPLAY-6, ADR-0036). What is here is only what a person
//! at the keyboard does about it: starts with the cheats of the gating run, types `kill` where there is
//! no way out, and starts again after a death.
//!
//! The level is played as a coop game with one player. There a death puts the player back at the
//! start with the level, and what it knows of it, as they were; alone, id's game loads the level anew.

use std::time::Duration;

use serde_json::{Value, json};

use super::player::{Mode, Outcome, Tally};
use super::surface::{CallError, Surface};

/// The most frames one `game.find_exit` runs (AGPLAY-6.1).
const FRAMES: u64 = 720;
/// The frames between two looks at whether a player that died has begun again.
const BEGINS_AGAIN: u64 = 36;
/// How long one call may take.
const WAIT: Duration = Duration::from_secs(300);
/// The deaths, `kill`s among them, that the run without cheats takes before it stops.
const MAX_DEATHS: u32 = 20;
/// The same of the run with `god`, whose player dies only by its own `kill` or in what crushes it.
const MAX_FALLS: u32 = 10;

/// The options `preview.play` starts a level with in `mode`.
pub(crate) fn options(mode: Mode) -> Value {
    let skill = match mode {
        Mode::Gating => "easy",
        Mode::Reported => "normal",
    };
    json!({ "mode": "coop", "skill": skill })
}

/// The player of one level.
pub(crate) struct Leaver<'s> {
    surface: &'s mut dyn Surface,
    mode: Mode,
    budget: u64,
    tally: Tally,
    /// The last digest.
    last: Value,
}

impl<'s> Leaver<'s> {
    /// A player on the running game through `surface`, playing at most `budget` frames.
    pub(crate) fn new(surface: &'s mut dyn Surface, mode: Mode, budget: u64) -> Self {
        Self {
            surface,
            mode,
            budget,
            tally: Tally::default(),
            last: Value::Null,
        }
    }

    /// Plays the level until it ends, and says how, with what it counted and the last digest.
    pub(crate) fn play(mut self) -> Result<(Outcome, Tally, Value), CallError> {
        let outcome = self.run()?;
        Ok((outcome, self.tally, self.last))
    }

    fn run(&mut self) -> Result<Outcome, CallError> {
        let deaths = match self.mode {
            Mode::Gating => MAX_FALLS,
            Mode::Reported => MAX_DEATHS,
        };
        self.cheats()?;
        while self.tally.frames < self.budget {
            let end = self.find_exit(FRAMES)?;
            match end.as_str() {
                "level_end" | "level_change" => return Ok(Outcome::LevelEnd),
                "done" => continue,
                "death" => {}
                "no_route" => self.types("kill")?,
                other => {
                    return Err(CallError::Refused(format!("find_exit ended by {other}")));
                }
            }
            self.tally.deaths = self.tally.deaths.saturating_add(1);
            if self.tally.deaths > deaths {
                return Ok(Outcome::Died);
            }
            if let Some(outcome) = self.begins_again()? {
                return Ok(outcome);
            }
        }
        Ok(Outcome::Budget)
    }

    /// Plays on until the player that died is alive, and gives it its cheats again: id's
    /// `PutClientInServer` takes them ("`self.flags = FL_CLIENT;`", `client.qc`). How the level ended,
    /// when it did first.
    fn begins_again(&mut self) -> Result<Option<Outcome>, CallError> {
        while self.tally.frames < self.budget {
            let end = self.find_exit(BEGINS_AGAIN)?;
            if matches!(end.as_str(), "level_end" | "level_change") {
                return Ok(Some(Outcome::LevelEnd));
            }
            if self.last.get("player").and_then(Value::as_str) == Some("alive") {
                self.cheats()?;
                return Ok(None);
            }
        }
        Ok(None)
    }

    /// The cheats of the run: with them, what stops the player is the level or the engine, not a foe.
    fn cheats(&mut self) -> Result<(), CallError> {
        if self.mode == Mode::Gating {
            self.types("god")?;
            self.types("notarget")?;
        }
        Ok(())
    }

    fn types(&mut self, command: &str) -> Result<(), CallError> {
        self.surface
            .call("engine.console", json!({ "command": command }), WAIT)
            .map(|_| ())
    }

    /// Plays on for at most `frames` frames; how that ended.
    fn find_exit(&mut self, frames: u64) -> Result<String, CallError> {
        let answer = self
            .surface
            .call("game.find_exit", json!({ "frames": frames }), WAIT)?;
        let ran = answer.get("frames").and_then(Value::as_u64).unwrap_or(0);
        let end = answer
            .get("end")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        self.tally.frames = self.tally.frames.saturating_add(ran);
        self.tally.steps = self.tally.steps.saturating_add(1);
        let ends = self.tally.ends.entry(end.clone()).or_default();
        *ends = ends.saturating_add(1);
        if let Some(state) = answer.get("state") {
            self.last = state.clone();
        }
        let at = self.last.get("origin").unwrap_or(&Value::Null);
        self.tally
            .walks
            .push(format!("frame {} at {at}: {end}", self.tally.frames));
        Ok(end)
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use std::collections::VecDeque;

    use super::*;

    /// A game that answers each `game.find_exit` with the next of `ends`, and how the player is.
    struct Scripted {
        ends: VecDeque<(&'static str, &'static str)>,
        typed: Vec<String>,
    }

    impl Surface for Scripted {
        fn call(&mut self, command: &str, params: Value, _: Duration) -> Result<Value, CallError> {
            if command == "engine.console" {
                self.typed
                    .push(params.pointer("/command").unwrap().as_str().unwrap().into());
                return Ok(json!({}));
            }
            if command != "game.find_exit" {
                return Err(CallError::Refused(command.to_owned()));
            }
            let (end, player) = self.ends.pop_front().unwrap_or(("done", "alive"));
            let frames = params.get("frames").unwrap();
            Ok(json!({ "end": end, "frames": frames, "state": { "player": player } }))
        }
    }

    fn played(
        mode: Mode,
        ends: impl IntoIterator<Item = (&'static str, &'static str)>,
    ) -> (Result<(Outcome, Tally), CallError>, Vec<String>) {
        let mut game = Scripted {
            ends: ends.into_iter().collect(),
            typed: Vec::new(),
        };
        let played = Leaver::new(&mut game, mode, 21_600).play();
        (
            played.map(|(outcome, tally, _)| (outcome, tally)),
            game.typed,
        )
    }

    // No spec statement: L-254, a player with no way out types kill and has its cheats again
    #[test]
    fn a_trapped_player_begins_again_with_its_cheats() {
        let ends = [
            ("done", "alive"),
            ("no_route", "alive"),
            ("done", "dead"),
            ("done", "alive"),
            ("level_end", "alive"),
        ];
        let (result, typed) = played(Mode::Gating, ends);
        let (outcome, tally) = result.unwrap();
        assert_eq!((outcome, tally.deaths), (Outcome::LevelEnd, 1));
        assert_eq!(typed, ["god", "notarget", "kill", "god", "notarget"]);
        assert_eq!(tally.frames, 3 * FRAMES + 2 * BEGINS_AGAIN);
    }

    // No spec statement: L-254, the reported run has no cheat and stops after so many deaths
    #[test]
    fn a_player_without_cheats_dies_only_so_often() {
        let ends = std::iter::repeat_n([("death", "dead"), ("done", "alive")], 30).flatten();
        let (result, typed) = played(Mode::Reported, ends);
        let (outcome, tally) = result.unwrap();
        assert_eq!((outcome, tally.deaths), (Outcome::Died, MAX_DEATHS + 1));
        assert!(typed.is_empty());
    }

    // No spec statement: L-254, a level not left within its frames, and a game that stops, are failures
    #[test]
    fn a_run_out_of_frames_or_an_error_is_no_exit() {
        assert_eq!(played(Mode::Gating, []).0.unwrap().0, Outcome::Budget);
        assert!(played(Mode::Gating, [("error", "alive")]).0.is_err());
    }
}
