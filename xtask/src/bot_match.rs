// SPDX-License-Identifier: GPL-3.0-or-later

//! `cargo xtask bot-match <file> [--repeat <n>] [-- <engine word>...]`: a deathmatch between bots,
//! played in `qs-sim` on a game until the bots have done what a match needs (L-87, L-286):
//!
//! - Each bot has moved around the level.
//! - A bot has killed another bot.
//! - A bot that died has brought itself back and moved around the level again.
//!
//! The scenario's frames are the limit. A match that reaches it fails, and names what never
//! happened. Played again, the same match goes the same way (SCN-2.5).

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use qc_progs::{Game, Progs};
use qs_sim::scenario::{HostWords, Moment, Scenario};
use qs_sim::{ClientId, QcValue, World};
use qs_workbench::scenario::with_game;

/// How far from the place it came in at a bot has moved around the level, in units: farther than
/// a blow or a blast throws it.
const MOVED_AWAY: f32 = 512.0;

/// How long a bot that brings itself back is dead at the most, in seconds. It waits 1 to 2 seconds
/// before it presses fire (BOT-3.6). LibreQuake's `PlayerDeathThink` brings back a player who
/// presses nothing after 10.
const BACK_WITHIN: f64 = 5.0;

/// `cargo xtask bot-match <file> [--repeat <n>] [-- <engine word>...]`.
#[derive(clap::Parser, Debug)]
pub(crate) struct Args {
    /// The scenario that brings the bots in, its frames the match's limit
    /// (`docs/spec/scenario.md`).
    scenario: PathBuf,
    /// How many times to play it; every match must go the same way.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
    repeat: u32,
    /// The engine's command line, after `--`: `-basedir <dir>` and the like.
    #[arg(last = true)]
    engine: Vec<String>,
}

/// Plays the match `args.repeat` times; true when each had all that a match needs and all went
/// the same way.
pub(crate) fn main(_root: &Path, args: &Args) -> Result<bool, String> {
    let file = args.scenario.display();
    let text = fs::read_to_string(&args.scenario).map_err(|e| format!("{file}: {e}"))?;
    let scenario = Scenario::parse(&text).map_err(|e| format!("{file}: {e}"))?;
    let mut words = args.engine.clone();
    words.extend(scenario.engine.iter().cloned());
    let first = Match::play(&words, &scenario)?;
    print!("{first}");
    let missing = first.missing();
    for step in &missing {
        println!("FAIL  {step} in {} frames", first.frames);
    }
    let mut same = true;
    for run in 2..=args.repeat {
        if Match::play(&words, &scenario)? != first {
            println!("FAIL  match {run} went another way than match 1 (SCN-2.5)");
            same = false;
        }
    }
    let passed = missing.is_empty() && same;
    println!(
        "{}  bot match {file}: {} frames, played {} times",
        if passed { "ok  " } else { "FAIL" },
        first.frames,
        args.repeat,
    );
    Ok(passed)
}

/// A bot as one frame left it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seen {
    /// Its `origin`.
    origin: [f32; 3],
    /// Its `frags`.
    frags: f32,
    /// Whether it is alive or dead.
    life: Life,
}

/// Whether a player is alive, by its `deadflag`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Life {
    /// `deadflag` 0.
    Alive,
    /// Any other.
    Dead,
}

impl Seen {
    /// The bot in slot `id`, `None` before it is in the game.
    fn of(world: &World, progs: &Progs<'_>, id: ClientId) -> Option<Self> {
        if !world.host_bots().contains(&id) || !world.is_spawned(id) {
            return None;
        }
        let float = |name| match world.edict_field(progs, id.edict(), name) {
            Some(QcValue::Float(value)) => Some(value),
            _ => None,
        };
        let Some(QcValue::Vector(origin)) = world.edict_field(progs, id.edict(), "origin") else {
            return None;
        };
        Some(Self {
            origin,
            frags: float("frags")?,
            life: if float("deadflag")? == 0.0 {
                Life::Alive
            } else {
                Life::Dead
            },
        })
    }

    /// Whether it is farther along the ground than [`MOVED_AWAY`] from `place`.
    fn is_away_from(&self, place: [f32; 3]) -> bool {
        let [x, y, _] = self.origin;
        let [from_x, from_y, _] = place;
        (x - from_x).hypot(y - from_y) > MOVED_AWAY
    }
}

/// What one bot has done in a match. Each frame is the first in which it did it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Story {
    /// The bot as the last frame left it.
    last: Option<Seen>,
    /// Where it last came into the level.
    came_in_at: [f32; 3],
    /// The server's time when it last died.
    died_at: f64,
    /// It had moved around the level.
    moved: Option<usize>,
    /// It killed another bot.
    killed: Option<usize>,
    /// It died.
    died: Option<usize>,
    /// It brought itself back.
    came_back: Option<usize>,
    /// It had brought itself back, and moved around the level again.
    moved_again: Option<usize>,
}

/// A match: what each bot has done, first slot to last.
#[derive(Clone, Debug, PartialEq)]
struct Match {
    /// The frames played.
    frames: usize,
    /// Each slot's bot but the player's.
    bots: Vec<Story>,
}

impl Match {
    /// The match of `scenario`, with a bot in each slot that the engine words give but the
    /// player's, played to its end or the scenario's.
    fn play(words: &[String], scenario: &Scenario) -> Result<Self, String> {
        let slots: Vec<ClientId> = HostWords::of(words)
            .maxplayers
            .ids()
            .filter(|&id| id != ClientId::FIRST)
            .collect();
        let mut bots = Self::of_bots(slots.len());
        with_game(words, scenario, Game::Quake, |world, progs, driver| {
            scenario.play(world, progs, driver, |moment, frame, world| {
                if matches!(moment, Moment::Frame) {
                    let seen: Vec<_> = slots.iter().map(|&id| Seen::of(world, progs, id)).collect();
                    bots.see(frame, world.time(), &seen);
                }
                Ok::<bool, !>(!bots.missing().is_empty())
            })
        })
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        Ok(bots)
    }

    /// A match of `count` bots, before its first frame.
    fn of_bots(count: usize) -> Self {
        Self {
            frames: 0,
            bots: vec![Story::default(); count],
        }
    }

    /// Takes in `frame`, which ended at the server's `time` and left the bots as `seen`.
    fn see(&mut self, frame: usize, time: f64, seen: &[Option<Seen>]) {
        self.frames = frame;
        let died: Vec<bool> = self
            .bots
            .iter()
            .zip(seen)
            .map(|(bot, now)| {
                bot.last.is_some_and(|last| last.life == Life::Alive)
                    && now.is_some_and(|now| now.life == Life::Dead)
            })
            .collect();
        for (slot, (bot, now)) in self.bots.iter_mut().zip(seen).enumerate() {
            let Some(now) = *now else { continue };
            let another_died = died
                .iter()
                .enumerate()
                .any(|(other, &died)| died && other != slot);
            match (bot.last.map(|last| last.life), now.life) {
                (None, Life::Alive) => bot.came_in_at = now.origin,
                (Some(Life::Dead), Life::Alive) => {
                    bot.came_in_at = now.origin;
                    if time - bot.died_at <= BACK_WITHIN {
                        bot.came_back.get_or_insert(frame);
                    }
                }
                (Some(Life::Alive), Life::Dead) => {
                    bot.died_at = time;
                    bot.died.get_or_insert(frame);
                }
                _ => {}
            }
            if another_died && bot.last.is_some_and(|last| now.frags > last.frags) {
                bot.killed.get_or_insert(frame);
            }
            if now.life == Life::Alive && now.is_away_from(bot.came_in_at) {
                bot.moved.get_or_insert(frame);
                if bot.came_back.is_some() {
                    bot.moved_again.get_or_insert(frame);
                }
            }
            bot.last = Some(now);
        }
    }

    /// What a match needs that has not happened.
    fn missing(&self) -> Vec<String> {
        let mut missing: Vec<String> = (1..)
            .zip(&self.bots)
            .filter(|(_, bot)| bot.moved.is_none())
            .map(|(n, bot)| match bot.last {
                None => format!("bot {n} never came into the game"),
                Some(_) => format!("bot {n} never moved around the level"),
            })
            .collect();
        if self.bots.iter().all(|bot| bot.killed.is_none()) {
            missing.push("no bot killed another".to_owned());
        }
        if self.bots.iter().all(|bot| bot.moved_again.is_none()) {
            missing.push("no bot that died brought itself back and moved again".to_owned());
        }
        missing
    }
}

impl fmt::Display for Match {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let frame =
            |at: Option<usize>| at.map_or_else(|| "never".to_owned(), |n| format!("frame {n}"));
        for (n, bot) in (1..).zip(&self.bots) {
            writeln!(
                f,
                "      bot {n}: moved {}, killed another {}, died {}, came back {}, moved again {}",
                frame(bot.moved),
                frame(bot.killed),
                frame(bot.died),
                frame(bot.came_back),
                frame(bot.moved_again)
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::indexing_slicing,
        reason = "test code: a failed index is a failed test"
    )]

    use super::*;

    /// A bot alive at `x` with `frags`.
    fn alive(x: f32, frags: f32) -> Option<Seen> {
        Some(Seen {
            origin: [x, 0.0, 0.0],
            frags,
            life: Life::Alive,
        })
    }

    /// The bot, dead.
    fn dead(bot: Option<Seen>) -> Option<Seen> {
        bot.map(|bot| Seen {
            life: Life::Dead,
            ..bot
        })
    }

    /// The match of two bots that `frames`, a second apart, leave so.
    fn played(frames: &[[Option<Seen>; 2]]) -> Match {
        let mut bots = Match::of_bots(2);
        for ((frame, time), seen) in (1..).zip((1..).map(f64::from)).zip(frames) {
            bots.see(frame, time, seen);
        }
        bots
    }

    /// A match is over once each bot moved, one killed another, and the dead one came back and moved
    /// again.
    #[test]
    fn a_match_with_every_step_misses_nothing() {
        let bots = played(&[
            [alive(0.0, 0.0), alive(0.0, 0.0)],
            [alive(600.0, 0.0), alive(600.0, 0.0)],
            [alive(600.0, 1.0), dead(alive(600.0, 0.0))],
            [alive(600.0, 1.0), alive(2000.0, 0.0)],
            [alive(600.0, 1.0), alive(2600.0, 0.0)],
        ]);
        assert_eq!(bots.missing(), Vec::<String>::new());
        assert_eq!(bots.bots[0].killed, Some(3));
        assert_eq!(bots.bots[1].came_back, Some(4));
        assert_eq!(bots.bots[1].moved_again, Some(5));
    }

    #[test]
    fn a_bot_that_never_came_or_never_moved_is_named() {
        let bots = played(&[[None, alive(0.0, 0.0)], [None, alive(512.0, 0.0)]]);
        assert_eq!(
            bots.missing(),
            [
                "bot 1 never came into the game",
                "bot 2 never moved around the level",
                "no bot killed another",
                "no bot that died brought itself back and moved again",
            ]
        );
    }

    /// A bot that dies by itself while another's frags stay the same, and one that kills the
    /// player, have killed no bot.
    #[test]
    fn only_a_frag_as_another_bot_dies_is_a_kill() {
        let alone = played(&[
            [alive(0.0, 0.0), alive(0.0, 0.0)],
            [alive(0.0, 0.0), dead(alive(0.0, -1.0))],
        ]);
        let the_player = played(&[
            [alive(0.0, 0.0), alive(0.0, 0.0)],
            [alive(0.0, 1.0), alive(0.0, 0.0)],
        ]);
        for bots in [alone, the_player] {
            assert!(bots.bots.iter().all(|bot| bot.killed.is_none()));
        }
    }

    /// Coming back is not enough: a bot put at a start far from where it died has not moved.
    #[test]
    fn a_bot_that_comes_back_and_stands_has_not_come_back_to_the_match() {
        let bots = played(&[
            [alive(0.0, 0.0), alive(0.0, 0.0)],
            [alive(0.0, 0.0), dead(alive(0.0, 0.0))],
            [alive(0.0, 0.0), alive(2000.0, 0.0)],
            [alive(0.0, 0.0), alive(2100.0, 0.0)],
        ]);
        assert_eq!(bots.bots[1].died, Some(2));
        assert_eq!(bots.bots[1].came_back, Some(3));
        assert_eq!(bots.bots[1].moved_again, None);
    }

    /// A bot dead for 5 seconds brought itself back; one dead for 6, the game may have.
    #[test]
    fn a_bot_that_the_game_brings_back_has_not_brought_itself_back() {
        let dead_for = |seconds: usize| {
            let mut frames = vec![[alive(0.0, 0.0), alive(0.0, 0.0)]];
            frames.extend(vec![[alive(0.0, 0.0), dead(alive(0.0, 0.0))]; seconds]);
            frames.push([alive(0.0, 0.0), alive(2000.0, 0.0)]);
            frames.push([alive(0.0, 0.0), alive(2600.0, 0.0)]);
            played(&frames)
        };
        assert!(dead_for(5).bots[1].moved_again.is_some());
        assert_eq!(dead_for(6).bots[1].moved_again, None);
    }
}
