// SPDX-License-Identifier: GPL-3.0-or-later

//! The player that finishes a level in the smoke test: `game.find_exit`, which has a bot's mind look
//! for the exit from what the player has seen (AGPLAY-6, ADR-0036). What is here is only what a person
//! at the keyboard does about it: starts the gating run with `god`, types `kill` where there is
//! no way out or in lava, and starts again after a death.
//!
//! The level is played as a coop game with one player. There a death puts the player back at the
//! start with the level, and what it knows of it, as they were; alone, id's game loads the level anew.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde_json::{Value, json};

use super::surface::{CallError, Surface};

/// The frames that one `game.find_exit` runs, two seconds: the player runs past no door in between without
/// it being counted.
const FRAMES: u64 = 144;
/// The frames between two looks at whether a player that died has begun again.
const BEGINS_AGAIN: u64 = 36;
/// How long one call may take.
const WAIT: Duration = Duration::from_secs(300);
/// The deaths, `kill`s among them, that the run without cheats takes before it stops. The run with `god`
/// takes as many as its frames allow.
const MAX_DEATHS: u32 = 20;

/// How near a door a player is at it.
const AT_DOOR: f64 = 128.0;
/// What the classnames of doors start with, in Hexen II's progs and in Quake's.
const DOORS: [&str; 2] = ["door", "func_door"];

/// The edicts of the doors that the player of `digest` is at.
fn doors_near(digest: &Value) -> impl Iterator<Item = u64> {
    let at = |entity: &Value, name: &str| -> Option<[f64; 3]> {
        let point = entity.get(name)?.as_array()?;
        let axes: Vec<f64> = point.iter().filter_map(Value::as_f64).collect();
        axes.try_into().ok()
    };
    let origin = at(digest, "origin");
    let entities = digest.get("entities").and_then(Value::as_array);
    entities.into_iter().flatten().filter_map(move |entity| {
        let name = entity.get("classname")?.as_str()?;
        let across = origin?.into_iter().zip(at(entity, "middle")?);
        let far = across.map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt();
        let is_near = far < AT_DOOR && DOORS.iter().any(|door| name.starts_with(door));
        entity
            .get("edict")
            .and_then(Value::as_u64)
            .filter(|_| is_near)
    })
}

/// The options `preview.play` starts a level with in `mode`.
pub(crate) fn options(mode: Mode) -> Value {
    let skill = match mode {
        Mode::Gating => "easy",
        Mode::Reported => "normal",
    };
    json!({ "mode": "coop", "skill": skill })
}

/// How the player plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// With `god`: the level can be finished in the engine.
    Gating,
    /// With no cheat: how well the player does.
    Reported,
}

/// How a level's play ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The player reached the exit.
    LevelEnd,
    /// The player died more often than the run allows.
    Died,
    /// The frame budget ran out.
    Budget,
}

impl Outcome {
    /// The outcome's name in the report.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::LevelEnd => "level_end",
            Self::Died => "died",
            Self::Budget => "budget",
        }
    }
}

/// What a play counted.
#[derive(Clone, Debug, Default)]
pub(crate) struct Tally {
    pub(crate) frames: u64,
    /// The calls of `game.find_exit`.
    pub(crate) steps: u32,
    pub(crate) deaths: u32,
    /// How many calls ended each way.
    pub(crate) ends: BTreeMap<String, u32>,
    /// The doors the player was at, each counted once.
    pub(crate) doors: BTreeSet<u64>,
    /// Where each call ended and how, in order, for a failure to be found by.
    pub(crate) walks: Vec<String>,
}

/// The player of one level.
pub(crate) struct LevelPlayer<'s> {
    surface: &'s mut dyn Surface,
    mode: Mode,
    budget: u64,
    /// The console commands that give it what it has beyond a new player's, each time that it begins.
    brings: &'static [&'static str],
    tally: Tally,
    /// The last digest.
    last: Value,
}

impl<'s> LevelPlayer<'s> {
    /// A player on the running game through `surface`, playing at most `budget` frames.
    pub(crate) fn new(surface: &'s mut dyn Surface, mode: Mode, budget: u64) -> Self {
        Self {
            surface,
            mode,
            budget,
            brings: &[],
            tally: Tally::default(),
            last: Value::Null,
        }
    }

    /// The same player, that has what the console commands `brings` give.
    pub(crate) fn with(mut self, brings: &'static [&'static str]) -> Self {
        self.brings = brings;
        self
    }

    /// Plays the level until it ends, and says how, with what it counted and the last digest.
    pub(crate) fn play(mut self) -> Result<(Outcome, Tally, Value), CallError> {
        let outcome = self.run()?;
        Ok((outcome, self.tally, self.last))
    }

    fn run(&mut self) -> Result<Outcome, CallError> {
        self.equips()?;
        let mut was_in_lava = false;
        while self.tally.frames < self.budget {
            let end = self.find_exit(FRAMES)?;
            // `god` is to save it from its foes, and not to have it swim about where the game would kill it.
            let is_in_lava = self.last.get("liquid").and_then(Value::as_str) == Some("lava");
            let stays_in_lava = std::mem::replace(&mut was_in_lava, is_in_lava) && is_in_lava;
            match end.as_str() {
                "level_end" | "level_change" => return Ok(Outcome::LevelEnd),
                "done" if stays_in_lava => self.types("kill")?,
                "done" => continue,
                "death" => {}
                "no_route" => self.types("kill")?,
                other => {
                    return Err(CallError::Refused(format!("find_exit ended by {other}")));
                }
            }
            self.tally.deaths = self.tally.deaths.saturating_add(1);
            was_in_lava = false;
            if self.mode == Mode::Reported && self.tally.deaths > MAX_DEATHS {
                return Ok(Outcome::Died);
            }
            if let Some(outcome) = self.begins_again()? {
                return Ok(outcome);
            }
        }
        Ok(Outcome::Budget)
    }

    /// Plays on until the player that died is alive, and gives it `god` again: id's
    /// `PutClientInServer` takes it ("`self.flags = FL_CLIENT;`", `client.qc`). How the level ended,
    /// when it did first.
    fn begins_again(&mut self) -> Result<Option<Outcome>, CallError> {
        while self.tally.frames < self.budget {
            let end = self.find_exit(BEGINS_AGAIN)?;
            if matches!(end.as_str(), "level_end" | "level_change") {
                return Ok(Some(Outcome::LevelEnd));
            }
            if self.last.get("player").and_then(Value::as_str) == Some("alive") {
                self.equips()?;
                return Ok(None);
            }
        }
        Ok(None)
    }

    /// Gives the player of a gating run `god`: what stops it is then the level or the engine, not a lost
    /// fight. Never `notarget`: id's `monster_use` (`monsters.qc`) wakes no monster for a player that has
    /// it, and in e4m8 the door to a key opens once such monsters are dead. It has what it brings again too.
    fn equips(&mut self) -> Result<(), CallError> {
        if self.mode == Mode::Gating {
            self.types("god")?;
        }
        self.brings
            .iter()
            .try_for_each(|command| self.types(command))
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
            self.tally.doors.extend(doors_near(state));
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
            let (player, liquid) = match player {
                "in lava" => ("alive", Some("lava")),
                player => (player, None),
            };
            let state = json!({ "player": player, "liquid": liquid });
            Ok(json!({ "end": end, "frames": frames, "state": state }))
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
        let played = LevelPlayer::new(&mut game, mode, 21_600)
            .with(&["give 4"])
            .play();
        (
            played.map(|(outcome, tally, _)| (outcome, tally)),
            game.typed,
        )
    }

    // No spec statement: L-254, a player with no way out types kill, and has god and its weapons again
    #[test]
    fn a_trapped_player_begins_again_with_god() {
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
        assert_eq!(typed, ["god", "give 4", "kill", "god", "give 4"]);
        assert_eq!(tally.frames, 3 * FRAMES + 2 * BEGINS_AGAIN);
    }

    // No spec statement: L-265, a player with god that stays in lava types kill, and one that only comes by
    // does not
    #[test]
    fn god_does_not_save_a_player_from_lava() {
        let kills = |ends: &[(&'static str, &'static str)]| {
            let (_, typed) = played(Mode::Gating, ends.iter().copied());
            typed.iter().filter(|command| *command == "kill").count()
        };
        let (wet, dry) = (("done", "in lava"), ("done", "alive"));
        assert_eq!(kills(&[wet, dry, wet, dry]), 0);
        assert_eq!(kills(&[wet, wet, dry]), 1);
        assert_eq!(kills(&[wet, wet, dry, wet, dry]), 1);
        assert_eq!(kills(&[wet, ("level_end", "in lava")]), 0);
    }

    // No spec statement: L-254, the reported run has no cheat and stops after so many deaths
    #[test]
    fn a_player_without_cheats_dies_only_so_often() {
        let ends = std::iter::repeat_n([("death", "dead"), ("done", "alive")], 30).flatten();
        let (result, typed) = played(Mode::Reported, ends);
        let (outcome, tally) = result.unwrap();
        assert_eq!((outcome, tally.deaths), (Outcome::Died, MAX_DEATHS + 1));
        assert!(typed.iter().all(|command| command == "give 4"));
    }

    // No spec statement: L-254, a level not left within its frames, and a game that stops, are failures
    #[test]
    fn a_run_out_of_frames_or_an_error_is_no_exit() {
        assert_eq!(played(Mode::Gating, []).0.unwrap().0, Outcome::Budget);
        assert!(played(Mode::Gating, [("error", "alive")]).0.is_err());
    }
}
