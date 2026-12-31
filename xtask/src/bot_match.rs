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

use qc_progs::{Game, OpcodeSet, Progs};
use qs_sim::scenario::{HostWords, Moment, Scenario, Step};
use qs_sim::{ClientId, QcValue, World};
use qs_workbench::scenario::with_game;

/// How far from the place it was put at a bot has moved around the level, in units: farther than
/// a blow or a blast throws it.
const MOVED_AWAY: f32 = 512.0;

/// The farthest a player goes by itself in a frame, in units. `sv_maxvelocity`, 2000 a second
/// along each axis, is 40 in a frame of 1/72 second. A teleporter, a respawn or the
/// intermission puts it farther.
const FARTHEST_STEP: f32 = 64.0;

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
    if scenario
        .steps
        .iter()
        .any(|step| matches!(step, Step::Expect(_) | Step::Screenshot(_)))
    {
        return Err(format!(
            "{file}: a bot match checks no expect or screenshot; play it with cargo xtask scenario"
        ));
    }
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

/// A player as one frame left it.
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
    /// The player in slot `id`, `None` before it is in the game.
    fn of(world: &World, progs: &Progs<'_>, id: ClientId) -> Option<Self> {
        if !world.is_spawned(id) {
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

    /// How far along the ground it is from `place`.
    fn distance_from(&self, place: [f32; 3]) -> f32 {
        let [x, y, _] = self.origin;
        let [from_x, from_y, _] = place;
        (x - from_x).hypot(y - from_y)
    }

    /// Whether it was alive as `last` and is dead now.
    fn has_died_since(&self, last: Option<Self>) -> bool {
        last.is_some_and(|last| last.life == Life::Alive) && self.life == Life::Dead
    }
}

/// What one bot has done in a match. Each frame is the first in which it did it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Story {
    /// The bot as the last frame left it.
    last: Option<Seen>,
    /// Where it was last put: by its spawn, a teleporter or the intermission.
    put_at: [f32; 3],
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

impl Story {
    /// Takes in `frame`, which ended at the server's `time` and left the bot as `now`.
    fn see(&mut self, frame: usize, time: f64, now: Seen) {
        if now.has_died_since(self.last) {
            self.died_at = time;
            self.died.get_or_insert(frame);
        }
        let has_come_back =
            self.last.is_some_and(|last| last.life == Life::Dead) && now.life == Life::Alive;
        if has_come_back && time - self.died_at <= BACK_WITHIN {
            self.came_back.get_or_insert(frame);
        }
        let was_put = self
            .last
            .is_none_or(|last| now.distance_from(last.origin) > FARTHEST_STEP);
        if has_come_back || was_put {
            self.put_at = now.origin;
        }
        if now.life == Life::Alive && now.distance_from(self.put_at) > MOVED_AWAY {
            self.moved.get_or_insert(frame);
            if self.came_back.is_some() {
                self.moved_again.get_or_insert(frame);
            }
        }
        self.last = Some(now);
    }
}

/// A match: what each bot has done, first slot to last.
#[derive(Clone, Debug, PartialEq)]
struct Match {
    /// The frames played.
    frames: usize,
    /// The player, who stands in the first slot, as the last frame left it.
    player: Option<Seen>,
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
        with_game(
            words,
            scenario,
            Game::Quake,
            OpcodeSet::Game,
            |world, progs, driver| {
                scenario.play(world, progs, driver, |moment, frame, world| {
                    if matches!(moment, Moment::Frame) {
                        let seen: Vec<_> =
                            slots.iter().map(|&id| Seen::of(world, progs, id)).collect();
                        let player = Seen::of(world, progs, ClientId::FIRST);
                        bots.see(frame, world.time(), player, &seen);
                    }
                    Ok::<bool, !>(!bots.missing().is_empty())
                })
            },
        )
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        Ok(bots)
    }

    /// A match of `count` bots, before its first frame.
    fn of_bots(count: usize) -> Self {
        Self {
            frames: 0,
            player: None,
            bots: vec![Story::default(); count],
        }
    }

    /// Takes in `frame`, which ended at the server's `time` and left the player and the bots so.
    fn see(&mut self, frame: usize, time: f64, player: Option<Seen>, bots: &[Option<Seen>]) {
        self.frames = frame;
        // A frag in a frame in which the player died too may be for the player.
        let player_died = player.is_some_and(|now| now.has_died_since(self.player));
        self.player = player;
        let died: Vec<bool> = self
            .bots
            .iter()
            .zip(bots)
            .map(|(bot, now)| now.is_some_and(|now| now.has_died_since(bot.last)))
            .collect();
        for (slot, (bot, now)) in self.bots.iter_mut().zip(bots).enumerate() {
            let Some(now) = *now else { continue };
            let another_died = died
                .iter()
                .enumerate()
                .any(|(other, &died)| died && other != slot);
            if another_died && !player_died && bot.last.is_some_and(|last| now.frags > last.frags) {
                bot.killed.get_or_insert(frame);
            }
            bot.see(frame, time, now);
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
        clippy::unwrap_used,
        reason = "test code: a failed index or unwrap is a failed test"
    )]

    use super::*;

    /// A match of the player and two bots, played by hand a second to a frame.
    struct Played {
        bots: Match,
        frame: u32,
        player: Seen,
        now: [Seen; 2],
    }

    impl Played {
        /// The match after its first frame, all three alive at the origin.
        fn new() -> Self {
            let start = Seen {
                origin: [0.0; 3],
                frags: 0.0,
                life: Life::Alive,
            };
            let mut played = Self {
                bots: Match::of_bots(2),
                frame: 0,
                player: start,
                now: [start; 2],
            };
            played.step();
            played
        }

        /// Ends a frame.
        fn step(&mut self) {
            self.frame = self.frame.saturating_add(1);
            self.bots.see(
                usize::try_from(self.frame).unwrap_or(usize::MAX),
                f64::from(self.frame),
                Some(self.player),
                &self.now.map(Some),
            );
        }

        /// Walks `bot` `steps` steps of 60 units.
        fn walk(&mut self, bot: usize, steps: usize) {
            for _ in 0..steps {
                self.now[bot].origin[0] += 60.0;
                self.step();
            }
        }

        /// Kills `bot`, leaves it dead for `seconds` and puts it back in the level.
        fn die_and_come_back(&mut self, bot: usize, seconds: usize) {
            self.now[bot].life = Life::Dead;
            for _ in 0..seconds {
                self.step();
            }
            self.now[bot].life = Life::Alive;
            self.now[bot].origin[0] += 2000.0;
            self.step();
        }
    }

    /// A match is over once each bot moved, one killed another, and the dead one came back and
    /// moved again.
    #[test]
    fn a_match_with_every_step_misses_nothing() {
        let mut played = Played::new();
        played.walk(0, 9);
        played.walk(1, 9);
        played.now[0].frags = 1.0;
        played.die_and_come_back(1, 2);
        assert_eq!(
            played.bots.missing(),
            ["no bot that died brought itself back and moved again"]
        );
        played.walk(1, 9);
        assert_eq!(played.bots.missing(), Vec::<String>::new());
    }

    #[test]
    fn a_bot_that_never_came_or_never_moved_is_named() {
        let mut bots = Match::of_bots(2);
        bots.see(1, 1.0, None, &[None, Some(Played::new().now[1])]);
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

    /// A bot put far away by a teleporter or the intermission has moved nowhere itself.
    #[test]
    fn a_bot_that_is_put_elsewhere_has_not_moved() {
        let mut played = Played::new();
        played.now[0].origin[0] = 2000.0;
        played.step();
        played.walk(0, 8);
        assert_eq!(played.bots.bots[0].moved, None);
        played.walk(0, 1);
        assert!(played.bots.bots[0].moved.is_some());
    }

    /// No bot has killed another when one dies by itself, when one kills the player, and when
    /// both happen in one frame.
    #[test]
    fn only_a_frag_for_a_bot_is_a_kill() {
        for (frags, player, other) in [
            (0.0, Life::Alive, Life::Dead),
            (1.0, Life::Dead, Life::Alive),
            (1.0, Life::Dead, Life::Dead),
        ] {
            let mut played = Played::new();
            played.now[0].frags = frags;
            played.player.life = player;
            played.now[1].life = other;
            played.step();
            assert_eq!(played.bots.bots[0].killed, None);
        }
    }

    /// A bot dead for 5 seconds brought itself back; one dead for 6, the game may have.
    #[test]
    fn a_bot_that_the_game_brings_back_has_not_brought_itself_back() {
        for (seconds, by_itself) in [(5, true), (6, false)] {
            let mut played = Played::new();
            played.die_and_come_back(1, seconds);
            played.walk(1, 9);
            assert_eq!(played.bots.bots[1].came_back.is_some(), by_itself);
            assert_eq!(played.bots.bots[1].moved_again.is_some(), by_itself);
        }
    }

    /// An assertion the match would not check is refused, not passed over.
    #[test]
    fn a_scenario_with_an_assertion_is_refused() {
        let coop =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/scenarios/bots-coop.scenario");
        let args = Args {
            scenario: coop,
            repeat: 1,
            engine: Vec::new(),
        };
        let error = main(Path::new("."), &args).unwrap_err();
        assert!(error.contains("checks no expect"), "{error}");
    }
}
