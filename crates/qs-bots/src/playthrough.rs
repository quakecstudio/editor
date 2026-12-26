// SPDX-License-Identifier: GPL-3.0-or-later

//! A level played from its start by one bot, to find out whether it can be finished (BOT-12). The
//! game's own compiled QuakeC opens its doors, moves its lifts and gives its items, so nothing here
//! knows what any entity does.
//!
//! Implements BOT-12.

mod pits;

use std::collections::BTreeSet;

use qc_progs::Progs;
use qs_bsp::Bsp;
use qs_nav::{Level, PlaceId, has_left_level};
use qs_sim::{BotSkill, ClientId, EdictNumber, HostCommand, World, WorldError};
use qs_units::Vec3;

use crate::mind::{has_flag, standing};
use crate::{BotError, Bots, Mind, Purpose};
use pits::Pits;

/// The length of a frame, `Host_FilterTime`'s 72 a second.
const FRAME: f64 = 1.0 / 72.0;
/// `FL_GODMODE` (`WinQuake/server.h`).
const FL_GODMODE: u32 = 64;
/// How long, in seconds, after the player asked for `god` it asks again when it is not in it.
const ASKS_AGAIN: f64 = 1.0;
/// How often, in seconds, the game is kept as it is, to have it as it was before the player left.
const KEPT_EVERY: f64 = 1.0;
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

/// How much of a level the playthrough has settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Each thing sought, and each place that may be a trap.
    All,
    /// A part, as the time was over or the player went out by chance.
    Part,
}

/// Why a level was not played.
#[derive(Debug)]
pub enum PlayError {
    /// A bot cannot go about in the map.
    Bot(BotError),
    /// The game stopped.
    World(WorldError),
    /// The game has no free place for a player.
    Full,
}

impl core::fmt::Display for PlayError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Bot(why) => why.fmt(f),
            Self::World(why) => why.fmt(f),
            Self::Full => f.write_str("the game has no free place for a player"),
        }
    }
}

impl core::error::Error for PlayError {}

/// What a player came to in a level.
#[derive(Clone, Debug, PartialEq)]
pub struct Playthrough {
    /// How it ended.
    pub ending: Ending,
    /// How much of the level it has settled.
    pub seen: Seen,
    /// How long it was, in seconds of the game.
    pub seconds: f64,
    /// The edicts sought that the player cannot come to, once each has been settled.
    pub missed: Vec<EdictNumber>,
    /// Each point that a player comes to and finds no way out of the level from.
    pub traps: Vec<Vec3>,
}

impl Playthrough {
    /// Plays the level of `world`, just loaded from the map `bsp`, while `goes_on` says so of the
    /// seconds played (BOT-12.7). The player goes for the way out. Then the places beside its way
    /// are looked at for traps (BOT-12.8), and those of `sought` that it has not come to are gone
    /// for (BOT-12.9).
    ///
    /// # Errors
    ///
    /// [`PlayError`] when a player cannot go about in the map, or the game stops.
    pub fn of(
        world: &World,
        progs: &Progs<'_>,
        bsp: &Bsp<'_>,
        sought: &[EdictNumber],
        goes_on: &dyn Fn(f64) -> bool,
    ) -> Result<Self, PlayError> {
        let mut bots = Bots::default();
        bots.enter_level(bsp).map_err(PlayError::Bot)?;
        let mut begun = world.clone();
        begun.settle(progs).map_err(PlayError::World)?;
        let id = begun.connect(progs).map_err(PlayError::World)?;
        let play = Play {
            bots,
            progs,
            id: id.ok_or(PlayError::Full)?,
            begun,
            goes_on,
        };
        let mut run = Run::new(&play);
        let mut traps = Vec::new();
        let ending = run.leaves(&play, &mut traps)?;
        let mut played = Self {
            ending,
            seen: Seen::Part,
            seconds: run.seconds(),
            missed: Vec::new(),
            traps,
        };
        let mut missing = run.missing(&play, sought);
        match ending {
            Ending::OutOfTime => return Ok(played),
            Ending::NoWayOut => {}
            Ending::Left => {
                run.goes_back();
                let Some(areas) = play.bots.areas() else {
                    return Ok(played);
                };
                let pits = Pits::beside(&run.way, areas, &run.world.motion());
                missing.retain(|&edict| !run.may_touch(&play, &pits, edict));
                let (found, seen) = pits.traps(&play, &run)?;
                played.traps.extend(found);
                played.seen = seen;
            }
        }
        if !missing.is_empty() {
            played.seen = run.comes_to(&play, &mut missing)?;
            played.seconds = run.seconds();
        } else if ending == Ending::NoWayOut {
            played.seen = Seen::All;
        }
        if played.seen == Seen::All {
            played.missed = missing;
        }
        Ok(played)
    }
}

/// A level to play, the same for each game that it is played in.
struct Play<'a> {
    bots: Bots,
    progs: &'a Progs<'a>,
    /// The player's slot.
    id: ClientId,
    /// The game as the player comes in.
    begun: World,
    /// Whether to play on after so many seconds.
    goes_on: &'a dyn Fn(f64) -> bool,
}

/// What came of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Frame {
    /// The player is in the level.
    InLevel,
    /// The player has left it.
    Left,
}

/// A game and the mind of the player in it, at one moment.
#[derive(Clone)]
struct Kept {
    world: World,
    mind: Mind,
}

/// One player in a game of its own.
struct Run {
    world: World,
    mind: Mind,
    /// The places that the player has been at.
    way: BTreeSet<PlaceId>,
    /// The edicts whose boxes the player's met, and those that the game removed as it played.
    met: BTreeSet<EdictNumber>,
    /// The game and the player's mind as they were when they were kept last, and the time before
    /// that, so long before the player left that it does not run on into the exit.
    kept: Kept,
    kept_before: Kept,
    /// When the player last asked for `god`.
    asked_at: f64,
    /// When it began, by the game's clock.
    began: f64,
}

impl Run {
    /// A player that comes into the level.
    fn new(play: &Play<'_>) -> Self {
        Self::from(play, play.begun.clone())
    }

    /// A player that knows nothing of the level, in the game `world`.
    fn from(play: &Play<'_>, world: World) -> Self {
        let mind = Mind::new(play.id, BotSkill::Hard, crate::DEFAULT_SEED);
        let mind = mind.with_purpose(Purpose::Leave);
        let kept = Kept {
            world: world.clone(),
            mind: mind.clone(),
        };
        Self {
            began: world.time(),
            kept_before: kept.clone(),
            kept,
            world,
            mind,
            way: BTreeSet::new(),
            met: BTreeSet::new(),
            asked_at: f64::NEG_INFINITY,
        }
    }

    /// How long it has played.
    fn seconds(&self) -> f64 {
        self.world.time() - self.began
    }

    /// Puts the game and the player's mind back to a while before the player left.
    fn goes_back(&mut self) {
        let Kept { world, mind } = self.kept_before.clone();
        self.world = world;
        self.mind = mind;
    }

    /// Goes for the way out until it has left the level, has no way out, or the time is over. Adds
    /// each point where it was trapped to `traps` (BOT-12.3).
    fn leaves(&mut self, play: &Play<'_>, traps: &mut Vec<Vec3>) -> Result<Ending, PlayError> {
        while (play.goes_on)(self.seconds()) {
            if self.world.time() - self.kept.world.time() > KEPT_EVERY {
                let now = Kept {
                    world: self.world.clone(),
                    mind: self.mind.clone(),
                };
                self.kept_before = std::mem::replace(&mut self.kept, now);
            }
            if self.frame(play)? == Frame::Left {
                return Ok(Ending::Left);
            }
            if self.mind.has_no_way_on() {
                let at = self.stands_at(play).unwrap_or_default();
                if traps.iter().any(|&trap| (trap - at).length() < SAME_TRAP) {
                    return Ok(Ending::NoWayOut);
                }
                traps.push(at);
                self.world.client_command(play.id, "kill");
            }
        }
        Ok(Ending::OutOfTime)
    }

    /// Goes all over the level until it has come to each of `missing`, which are left out as it
    /// does (BOT-12.9).
    fn comes_to(
        &mut self,
        play: &Play<'_>,
        missing: &mut Vec<EdictNumber>,
    ) -> Result<Seen, PlayError> {
        self.mind.set_purpose(Purpose::SeeAll);
        while (play.goes_on)(self.seconds()) {
            let frame = self.frame(play)?;
            *missing = self.missing(play, missing);
            if missing.is_empty() || self.mind.has_no_way_on() {
                return Ok(Seen::All);
            }
            if frame == Frame::Left {
                break;
            }
        }
        Ok(Seen::Part)
    }

    /// Plays a frame of the game.
    fn frame(&mut self, play: &Play<'_>) -> Result<Frame, PlayError> {
        let (progs, id) = (play.progs, play.id);
        self.looks_round(play);
        let command = play
            .bots
            .command(&mut self.mind, &mut self.world, progs, FRAME)
            .map_err(PlayError::World)?;
        if let Some(command) = command {
            self.world.set_command(id, command);
        }
        self.world.frame(progs, FRAME).map_err(PlayError::World)?;
        // No one reads what the game sends or sounds.
        drop(self.world.take_messages(id));
        drop(self.world.take_sounds());
        let asked = self.world.take_host_command();
        if let Some(HostCommand::Restart(_)) = asked {
            let now = self.world.time();
            self.world = play.begun.clone();
            self.world.set_time(now);
            self.mind.level_begins_again();
        } else if has_left_level(&self.world, progs, id, asked.as_ref()) {
            return Ok(Frame::Left);
        }
        Ok(Frame::InLevel)
    }

    /// Notes where the player is and what it meets there, and has it ask for `god` when it is not in
    /// it: a foe that kills the player says nothing of the level (BOT-12.2).
    fn looks_round(&mut self, play: &Play<'_>) {
        let bodies = self.world.bodies(play.progs);
        let Some(me) = bodies.iter().find(|body| body.number == play.id.edict()) else {
            return;
        };
        let met = bodies.iter().filter(|body| body.abs.touches(me.abs));
        self.met
            .extend(met.map(|body| EdictNumber::new(body.number)));
        let areas = play.bots.areas();
        self.way
            .extend(areas.and_then(|areas| areas.place_at(standing(me))));
        if !has_flag(me, FL_GODMODE) && self.world.time() - self.asked_at > ASKS_AGAIN {
            self.world.client_command(play.id, "god");
            self.asked_at = self.world.time();
        }
    }

    /// Where the player stands, `None` when there is none.
    fn stands_at(&self, play: &Play<'_>) -> Option<Vec3> {
        let bodies = self.world.bodies(play.progs);
        let me = bodies.iter().find(|body| body.number == play.id.edict());
        me.map(standing)
    }

    /// Those of `sought` that are in the game and that the player has not come to (BOT-12.4).
    fn missing(&self, play: &Play<'_>, sought: &[EdictNumber]) -> Vec<EdictNumber> {
        let bodies = self.world.bodies(play.progs);
        let is_there = |edict: EdictNumber| bodies.iter().any(|body| body.number == edict.index());
        let left = sought.iter().copied();
        left.filter(|&edict| !self.met.contains(&edict) && is_there(edict))
            .collect()
    }

    /// Whether a player touches `edict` from a place that moves lead to (BOT-12.9).
    fn may_touch(&self, play: &Play<'_>, pits: &Pits<'_>, edict: EdictNumber) -> bool {
        let areas = pits.areas;
        let level = Level {
            areas,
            world: &self.world,
            progs: play.progs,
            id: play.id,
        };
        let bodies = self.world.bodies(play.progs);
        let body = bodies.iter().find(|body| body.number == edict.index());
        let points = body
            .zip(self.mind.navigator())
            .map(|(body, navigator)| navigator.touches(level, body.abs));
        points
            .into_iter()
            .flatten()
            .filter_map(|point| areas.place_at(point))
            .any(|place| pits.is_reached(place))
    }
}
