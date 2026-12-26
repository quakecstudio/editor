// SPDX-License-Identifier: GPL-3.0-or-later

//! A level played from its start by one bot, to find out whether it can be finished and what a
//! player comes to in it (BOT-12). The game's own compiled QuakeC opens its doors, moves its lifts
//! and gives its items, so nothing here knows what any entity does.
//!
//! Implements BOT-12.

use std::collections::BTreeSet;

use qc_progs::Progs;
use qs_bsp::Bsp;
use qs_nav::has_left_level;
use qs_sim::{Body, BotSkill, ClientId, EdictNumber, HostCommand, World, WorldError};
use qs_units::Vec3;

use crate::mind::{has_flag, standing};
use crate::{BotError, Bots, Mind, Purpose};

/// The length of a frame, `Host_FilterTime`'s 72 a second.
const FRAME: f64 = 1.0 / 72.0;
/// `FL_GODMODE` (`WinQuake/server.h`).
const FL_GODMODE: u32 = 64;
/// How long, in seconds, after the player asked for `god` it asks again when it is not in it.
const ASKS_AGAIN: f64 = 1.0;
/// How often the player begins the level again when it went out before it had seen it all.
const RUNS: u64 = 3;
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

/// How much of a level the player has seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// All that it can come to.
    All,
    /// A part, as it went out by chance or its time was over.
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
    /// How much of the level the player has seen.
    pub seen: Seen,
    /// How long it was, in seconds of the game.
    pub seconds: f64,
    /// The edicts whose boxes the player's met, and those that the game removed as it played.
    pub met: BTreeSet<EdictNumber>,
    /// Where the player was when it found no way out from there, each once.
    pub traps: Vec<Vec3>,
}

impl Playthrough {
    /// Plays the level of `world`, just loaded from the map `bsp`, while `goes_on` says so of the
    /// seconds played (BOT-12.1). The player first sees all that it can, and then leaves the level.
    /// A player that is trapped begins again at the start (BOT-12.3), and so does one that went out
    /// before it had seen it all (BOT-12.5).
    ///
    /// # Errors
    ///
    /// [`PlayError`] when a player cannot go about in the map, or the game stops.
    pub fn of(
        world: &World,
        progs: &Progs<'_>,
        bsp: &Bsp<'_>,
        goes_on: &dyn Fn(f64) -> bool,
    ) -> Result<Self, PlayError> {
        let mut bots = Bots::default();
        bots.enter_level(bsp).map_err(PlayError::Bot)?;
        let mut played = Self {
            ending: Ending::OutOfTime,
            seen: Seen::Part,
            seconds: 0.0,
            met: BTreeSet::new(),
            traps: Vec::new(),
        };
        for run in 0..RUNS {
            let ending = played.plays(world.clone(), progs, (&bots, run), goes_on)?;
            // Once it has gone out there is a way out, whatever comes of a later run.
            if played.ending != Ending::Left {
                played.ending = ending;
            }
            if ending != Ending::Left || played.seen == Seen::All {
                break;
            }
        }
        Ok(played)
    }

    /// Plays `world` from its start with the `run`th player, until that is out of it, has no way
    /// out, or `goes_on` ends it.
    fn plays(
        &mut self,
        mut world: World,
        progs: &Progs<'_>,
        (bots, run): (&Bots, u64),
        goes_on: &dyn Fn(f64) -> bool,
    ) -> Result<Ending, PlayError> {
        world.settle(progs).map_err(PlayError::World)?;
        let id = world.connect(progs).map_err(PlayError::World)?;
        let id = id.ok_or(PlayError::Full)?;
        let edicts = |world: &World| -> BTreeSet<EdictNumber> {
            let bodies = world.bodies(progs);
            bodies
                .iter()
                .map(|body| EdictNumber::new(body.number))
                .collect()
        };
        let begun = world.clone();
        let there = edicts(&world);
        let seed = crate::DEFAULT_SEED.wrapping_add(run);
        let mut mind = Mind::new(id, BotSkill::Hard, seed).with_purpose(Purpose::SeeAll);
        let before = self.seconds - world.time();
        let mut asked_at = f64::NEG_INFINITY;
        let mut ending = Ending::OutOfTime;
        while goes_on(self.seconds) {
            let me = self.meets(&world.bodies(progs), id);
            // A foe that kills the player says nothing of the level (BOT-12.2).
            if let Some(me) = &me
                && !has_flag(me, FL_GODMODE)
                && world.time() - asked_at > ASKS_AGAIN
            {
                world.client_command(id, "god");
                asked_at = world.time();
            }
            let command = bots.command(&mut mind, &mut world, progs, FRAME);
            if let Some(command) = command.map_err(PlayError::World)? {
                world.set_command(id, command);
            }
            if mind.has_no_way_on() {
                match mind.purpose() {
                    Purpose::SeeAll => {
                        self.seen = Seen::All;
                        mind.set_purpose(Purpose::Leave);
                    }
                    Purpose::Leave | Purpose::Play => {
                        let at = me.as_ref().map_or_default(standing);
                        if self.is_trapped_again(at) {
                            ending = Ending::NoWayOut;
                            break;
                        }
                        self.traps.push(at);
                        self.seen = Seen::Part;
                        world.client_command(id, "kill");
                        mind.set_purpose(Purpose::SeeAll);
                    }
                }
            }
            world.frame(progs, FRAME).map_err(PlayError::World)?;
            // No one reads what the game sends or sounds.
            drop(world.take_messages(id));
            drop(world.take_sounds());
            self.seconds = before + world.time();
            let asked = world.take_host_command();
            if let Some(HostCommand::Restart(_)) = asked {
                self.met.extend(there.difference(&edicts(&world)));
                let now = world.time();
                world = begun.clone();
                world.set_time(now);
                mind.level_begins_again();
            } else if has_left_level(&world, progs, id, asked.as_ref()) {
                ending = Ending::Left;
                break;
            }
        }
        let left = edicts(&world);
        self.met.extend(there.difference(&left));
        Ok(ending)
    }

    /// Notes the edicts that the player in slot `id` meets, and gives the player.
    fn meets(&mut self, bodies: &[Body], id: ClientId) -> Option<Body> {
        let me = bodies.iter().find(|body| body.number == id.edict())?;
        let met = bodies.iter().filter(|body| body.abs.touches(me.abs));
        self.met
            .extend(met.map(|body| EdictNumber::new(body.number)));
        Some(me.clone())
    }

    /// Whether the player was trapped at `at` before.
    fn is_trapped_again(&self, at: Vec3) -> bool {
        let mut traps = self.traps.iter();
        traps.any(|&trap| (trap - at).length() < SAME_TRAP)
    }
}
