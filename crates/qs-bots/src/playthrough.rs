// SPDX-License-Identifier: GPL-3.0-or-later

//! Can this level be finished? One bot plays it from the start to find out (BOT-12). The game's own
//! QuakeC opens the doors, moves the lifts and hands out the items, so nothing here knows what any
//! entity does.
//!
//! [`Playthrough::of`] asks three questions, in order:
//!
//! 1. Does the bot find the way out ([`run`])?
//! 2. Beside its way, are there traps, places that a player gets into and not out of ([`pits`])?
//! 3. Which of the keys, weapons, items and secrets does no player come to ([`run`])?
//!
//! Implements BOT-12.

mod pits;
mod run;

use qc_progs::Progs;
use qs_bsp::Bsp;
use qs_sim::collision::Solid;
use qs_sim::{Body, ClientId, EdictNumber, EditError, World, WorldError};
use qs_units::Vec3;

use crate::view::{FL_MONSTER, has_flag};
use crate::{BotError, Bots};
use pits::Pits;
use run::Run;

/// The length of a frame, `Host_FilterTime`'s 72 a second.
const FRAME: f64 = 1.0 / 72.0;
/// `FL_GODMODE` (`WinQuake/server.h`).
const FL_GODMODE: u32 = 64;
/// How near a point where it was trapped before a player is trapped there again: a player's width.
const SAME_TRAP: f32 = 32.0;

/// How a playthrough ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// The player left the level by an exit.
    Left,
    /// The player has seen all that it can come to, and found no way out.
    NoWayOut,
    /// The time to play was over.
    OutOfTime,
}

/// How much of a level the playthrough has checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// Each thing sought, and each place that may be a trap.
    All,
    /// A part, as the time was over or the player left the level by chance.
    Part,
}

/// Why a level was not played.
#[derive(Debug)]
pub enum PlayError {
    /// A bot cannot go about in the map.
    Bot(BotError),
    /// The game stopped.
    World(WorldError),
    /// The game refused a change to one of its edicts.
    Edit(EditError),
    /// The game has no free place for a player.
    Full,
}

impl core::fmt::Display for PlayError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Bot(why) => why.fmt(f),
            Self::World(why) => why.fmt(f),
            Self::Edit(why) => why.fmt(f),
            Self::Full => f.write_str("the game has no free place for a player"),
        }
    }
}

impl core::error::Error for PlayError {}

/// A place where the game stops with an error, as at a teleporter that leads nowhere.
#[derive(Clone, Debug, PartialEq)]
pub struct GameStop {
    /// Where the player stood.
    pub at: Vec3,
    /// What the game said.
    pub message: String,
}

/// The dangerous places found so far.
#[derive(Debug, Default)]
struct Dangers {
    traps: Vec<Vec3>,
    stops: Vec<GameStop>,
}

impl Dangers {
    /// Adds the point `at`, where a player was trapped or died, unless one near it is known.
    fn add_trap(&mut self, at: Vec3) {
        if !self
            .traps
            .iter()
            .any(|&was| (was - at).length() < SAME_TRAP)
        {
            self.traps.push(at);
        }
    }

    /// Adds a place where the game stopped, unless one near it is known.
    fn add_stop(&mut self, stop: GameStop) {
        let mut known = self.stops.iter();
        if !known.any(|was| (was.at - stop.at).length() < SAME_TRAP) {
            self.stops.push(stop);
        }
    }
}

/// Whether a level can be finished, and what is wrong with it.
#[derive(Clone, Debug, PartialEq)]
pub struct Playthrough {
    /// How it ended.
    pub ending: Ending,
    /// How much of the level has been checked.
    pub coverage: Coverage,
    /// How long the player took to that end, in seconds of the game.
    pub seconds: f64,
    /// The edicts sought that the player cannot come to. Empty unless all have been checked.
    pub missed: Vec<EdictNumber>,
    /// Each point that a player can come to, and dies at or cannot leave the level from.
    pub traps: Vec<Vec3>,
    /// Each place that the player came to where the game stops with an error (BOT-12.12).
    pub stops: Vec<GameStop>,
}

impl Playthrough {
    /// Plays the level of `world`, which has just been loaded from the map `bsp`, and looks for the
    /// edicts `sought` in it. It plays on while `keep_playing` says so of the seconds played
    /// (BOT-12.7).
    ///
    /// # Errors
    ///
    /// [`PlayError`] when a player cannot go about in the map, or the game stops.
    pub fn of(
        world: &World,
        progs: &Progs<'_>,
        bsp: &Bsp<'_>,
        sought: &[EdictNumber],
        keep_playing: &dyn Fn(f64) -> bool,
    ) -> Result<Self, PlayError> {
        let mut bots = Bots::default();
        bots.enter_level(bsp).map_err(PlayError::Bot)?;
        let mut start = world.clone();
        start.settle(progs).map_err(PlayError::World)?;
        let id = start.connect(progs).map_err(PlayError::World)?;
        let setup = Setup {
            bots,
            progs,
            id: id.ok_or(PlayError::Full)?,
            start,
            keep_playing,
        };
        let mut run = Run::new(&setup, setup.start.clone());
        let mut dangers = Dangers::default();

        // 1. The way out.
        let ending = run.find_exit(&setup, &mut dangers)?;
        let seconds = run.seconds();
        let mut missing = run.not_touched(&setup, sought);

        // 2. The traps beside the way (BOT-12.8).
        let mut coverage = match ending {
            Ending::OutOfTime => Coverage::Part,
            Ending::NoWayOut => {
                run.restart_level(&setup);
                Coverage::All
            }
            Ending::Left => {
                run.rewind();
                if let Some(map) = setup.bots.map() {
                    let mut pits = Pits::new(&setup, &run, map);
                    missing.retain(|&edict| !run.can_touch(&setup, &pits, edict));
                    let coverage = pits.find_traps(&setup, &run.world, &mut dangers)?;
                    run.set_seconds(pits.seconds);
                    coverage
                } else {
                    Coverage::Part
                }
            }
        };

        // 3. What the player has not come to (BOT-12.9).
        if coverage == Coverage::All && !missing.is_empty() {
            coverage = run.touch_all(&setup, &mut missing, &mut dangers)?;
        }
        if coverage == Coverage::Part {
            missing.clear();
        }
        Ok(Self {
            ending,
            coverage,
            seconds,
            missed: missing,
            traps: dangers.traps,
            stops: dangers.stops,
        })
    }
}

/// What is the same for each game that the level is played in.
struct Setup<'a> {
    bots: Bots,
    progs: &'a Progs<'a>,
    /// The player's slot.
    id: ClientId,
    /// The game as the player comes in.
    start: World,
    /// Whether to play on after so many seconds.
    keep_playing: &'a dyn Fn(f64) -> bool,
}

impl Setup<'_> {
    /// The player in the game `world`, `None` when it is not in it.
    fn player(&self, world: &World) -> Option<Body> {
        let bodies = world.bodies(self.progs);
        bodies
            .into_iter()
            .find(|body| body.number == self.id.edict())
    }

    /// The game `world` with `god` switched off for its player.
    fn without_god(&self, mut world: World) -> World {
        if self
            .player(&world)
            .is_some_and(|me| has_flag(&me, FL_GODMODE))
        {
            world.client_command(self.id, "god");
        }
        world
    }

    /// The game `world` with no monster or missile in it.
    fn without_foes(&self, mut world: World) -> Result<World, PlayError> {
        for body in world.bodies(self.progs) {
            // A grenade that lies still is no less a missile. What else has a box does no harm.
            let has_box = match Solid::from_float(body.solid) {
                Solid::BBox | Solid::SlideBox => true,
                Solid::Not
                | Solid::Trigger
                | Solid::Bsp
                | Solid::Corpse
                | Solid::Ladder
                | Solid::Portal
                | Solid::BspTrigger
                | Solid::Other(_) => false,
            };
            if body.number != self.id.edict() && (has_box || has_flag(&body, FL_MONSTER)) {
                world
                    .remove_entity(self.progs, body.number)
                    .map_err(PlayError::Edit)?;
            }
        }
        Ok(world)
    }

    /// The player after one more frame of `world`, a copy of the game. `None` when it is dead then.
    fn player_after_frame(&self, mut world: World) -> Result<Option<Body>, PlayError> {
        world.frame(self.progs, FRAME).map_err(PlayError::World)?;
        let me = self.player(&world);
        Ok(me.filter(|me| me.health > 0.0 && me.deadflag <= 0.0))
    }
}
