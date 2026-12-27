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
use qs_sim::{
    Body, ClientId, EdictNumber, EditError, HostCommand, QcValue, Skill, World, WorldError,
    collision::Solid,
};
use qs_units::Vec3;

use crate::mind::{FL_MONSTER, has_flag, standing};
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

/// How near a trigger is, in units, that a player may touch in the next frame: `sv_maxvelocity`'s 2000 a
/// second go 28 in it.
const NEXT_FRAME: f32 = 28.0;
/// How long, in seconds, a player has air under water, as id's `WaterMove` (`client.qc`) has it.
const BREATH: f64 = 12.0;
/// How often a player may die, or go out of the level by chance, and begin again.
const MOST_LIVES: u8 = 10;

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

/// The places that a player is better off not to come to.
#[derive(Debug, Default)]
struct Dangers {
    traps: Vec<Vec3>,
    stops: Vec<GameStop>,
}

impl Dangers {
    /// Notes that the player was trapped or died at `at`.
    fn traps_at(&mut self, at: Vec3) {
        if !self
            .traps
            .iter()
            .any(|&was| (was - at).length() < SAME_TRAP)
        {
            self.traps.push(at);
        }
    }

    /// Notes that the game stopped.
    fn stops_at(&mut self, stop: GameStop) {
        let mut known = self.stops.iter();
        if !known.any(|was| (was.at - stop.at).length() < SAME_TRAP) {
            self.stops.push(stop);
        }
    }
}

/// What a player came to in a level.
#[derive(Clone, Debug, PartialEq)]
pub struct Playthrough {
    /// How it ended.
    pub ending: Ending,
    /// How much of the level it has settled.
    pub seen: Seen,
    /// How long it was to that end, in seconds of the game.
    pub seconds: f64,
    /// The edicts sought that the player cannot come to, once each has been settled.
    pub missed: Vec<EdictNumber>,
    /// Each point that a player comes to and dies at, or finds no way out of the level from.
    pub traps: Vec<Vec3>,
    /// Each place that it came upon where the game stops with an error (BOT-12.12).
    pub stops: Vec<GameStop>,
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
        let mut run = Run::from(&play, play.begun.clone());
        let mut dangers = Dangers::default();
        let ending = run.leaves(&play, &mut dangers)?;
        let seconds = run.seconds();
        let mut missing = run.missing(&play, sought);
        let mut seen = match ending {
            Ending::OutOfTime => Seen::Part,
            Ending::NoWayOut => {
                run.begins_again(&play);
                Seen::All
            }
            Ending::Left => {
                run.goes_back();
                if let Some(map) = play.bots.map() {
                    let mut pits = Pits::beside(&play, &run, map);
                    missing.retain(|&edict| !run.may_touch(&play, &pits, edict));
                    let seen = pits.find(&play, &run.world, &mut dangers)?;
                    run.has_played(pits.seconds);
                    seen
                } else {
                    Seen::Part
                }
            }
        };
        if seen == Seen::All && !missing.is_empty() {
            seen = run.comes_to(&play, &mut missing, &mut dangers)?;
        }
        if seen == Seen::Part {
            missing.clear();
        }
        Ok(Self {
            ending,
            seen,
            seconds,
            missed: missing,
            traps: dangers.traps,
            stops: dangers.stops,
        })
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

impl Play<'_> {
    /// The player in the game `world`, `None` when it is not in it.
    fn player(&self, world: &World) -> Option<Body> {
        let bodies = world.bodies(self.progs);
        bodies
            .into_iter()
            .find(|body| body.number == self.id.edict())
    }

    /// The game `world` with its player not in `god`.
    fn unguarded(&self, mut world: World) -> World {
        if self
            .player(&world)
            .is_some_and(|me| has_flag(&me, FL_GODMODE))
        {
            world.client_command(self.id, "god");
        }
        world
    }

    /// What the next frame leaves of the player in `world`.
    fn plays_out(&self, mut world: World) -> Result<Fate, PlayError> {
        world.frame(self.progs, FRAME).map_err(PlayError::World)?;
        let me = self.player(&world);
        let alive = me.filter(|me| me.health > 0.0 && me.deadflag <= 0.0);
        Ok(alive.map_or(Fate::Dead, |me| Fate::Alive(me.health)))
    }
}

/// What came of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Frame {
    /// The player is in the level.
    InLevel,
    /// The player has left it.
    Left,
    /// The level has killed the player.
    Died,
    /// The game asks for its level again.
    BeginsAgain,
}

/// What a frame leaves of a player.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fate {
    /// It is alive, with this health.
    Alive(f32),
    Dead,
}

/// What the player is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Meets {
    /// A liquid, or a trigger that it touches or may touch in the next frame, which may harm it.
    Harmful,
    /// Neither.
    Nothing,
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
    /// The places that the player has been at since the level began.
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
    /// A player that knows nothing of the level, in the game `world`.
    fn from(play: &Play<'_>, world: World) -> Self {
        let mind = Mind::new(play.id, Skill::Hard, crate::DEFAULT_SEED);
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

    /// Counts `seconds` as played.
    fn has_played(&mut self, seconds: f64) {
        self.began = self.world.time() - seconds;
    }

    /// The level begins again as it was at first, and the player with it, which still knows what it
    /// has seen (BOT-12.6). What the game removed is there again, so the player has come to that. The
    /// way that it went is no way out.
    fn begins_again(&mut self, play: &Play<'_>) {
        let there: BTreeSet<usize> = self.numbers(play).collect();
        let bodies = play.begun.bodies(play.progs);
        let removed = bodies.iter().filter(|body| !there.contains(&body.number));
        self.met
            .extend(removed.map(|body| EdictNumber::new(body.number)));
        let now = self.world.time();
        self.world = play.begun.clone();
        self.world.set_time(now);
        self.mind.level_begins_again();
        self.way.clear();
        self.asked_at = f64::NEG_INFINITY;
        self.kept = self.now();
        self.kept_before = self.now();
    }

    /// The numbers of the edicts in the game.
    fn numbers(&self, play: &Play<'_>) -> impl Iterator<Item = usize> {
        let bodies = self.world.bodies(play.progs);
        bodies.into_iter().map(|body| body.number)
    }

    /// The game and the player's mind as they are.
    fn now(&self) -> Kept {
        Kept {
            world: self.world.clone(),
            mind: self.mind.clone(),
        }
    }

    /// Notes in `stuck` that the player has no way on from where it stands, and says whether it had
    /// none there before.
    fn is_stuck_again(&self, play: &Play<'_>, stuck: &mut Vec<Vec3>) -> bool {
        let at = self.stands_at(play);
        let is_again = stuck.iter().any(|&was| (was - at).length() < SAME_TRAP);
        stuck.push(at);
        is_again
    }

    /// Goes for the way out until it has left the level, has no way out, or the time is over. Notes
    /// each point where it was trapped or died in `dangers` (BOT-12.10).
    fn leaves(&mut self, play: &Play<'_>, dangers: &mut Dangers) -> Result<Ending, PlayError> {
        let mut stuck = Vec::new();
        let mut lives = MOST_LIVES;
        while (play.goes_on)(self.seconds()) {
            if self.world.time() - self.kept.world.time() > KEPT_EVERY {
                let now = self.now();
                self.kept_before = std::mem::replace(&mut self.kept, now);
            }
            let is_over = match self.frame(play)? {
                Frame::Left => return Ok(Ending::Left),
                Frame::BeginsAgain => {
                    self.begins_again(play);
                    continue;
                }
                Frame::Died => {
                    lives = lives.saturating_sub(1);
                    lives == 0
                }
                Frame::InLevel if self.mind.has_no_way_on() => {
                    self.is_stuck_again(play, &mut stuck)
                }
                Frame::InLevel => continue,
            };
            dangers.traps_at(self.stands_at(play));
            if is_over {
                return Ok(Ending::NoWayOut);
            }
            self.begins_again(play);
        }
        Ok(Ending::OutOfTime)
    }

    /// Goes all over the level until it has come to each of `missing`, which are left out as it
    /// does. With no way on, dead or out of the level, it begins again (BOT-12.9), and so it does when
    /// the game stops, which `dangers` notes (BOT-12.12).
    fn comes_to(
        &mut self,
        play: &Play<'_>,
        missing: &mut Vec<EdictNumber>,
        dangers: &mut Dangers,
    ) -> Result<Seen, PlayError> {
        self.mind.set_purpose(Purpose::SeeAll);
        let mut stuck = Vec::new();
        let (mut lives, mut left_by_chance) = (MOST_LIVES, 0_u8);
        // What the player could come to if the game went on is not known.
        let mut at_last = Seen::All;
        while (play.goes_on)(self.seconds()) {
            let frame = match self.frame(play) {
                Ok(frame) => frame,
                Err(PlayError::World(why)) => {
                    dangers.stops_at(self.stopped(play, &why));
                    at_last = Seen::Part;
                    Frame::Died
                }
                Err(why @ (PlayError::Bot(_) | PlayError::Edit(_) | PlayError::Full)) => {
                    return Err(why);
                }
            };
            *missing = self.missing(play, missing);
            if missing.is_empty() {
                return Ok(Seen::All);
            }
            match frame {
                Frame::BeginsAgain => {}
                Frame::Left => {
                    left_by_chance = left_by_chance.saturating_add(1);
                    if left_by_chance == MOST_LIVES {
                        break;
                    }
                }
                Frame::Died => {
                    lives = lives.saturating_sub(1);
                    if lives == 0 {
                        return Ok(at_last);
                    }
                }
                Frame::InLevel if self.mind.has_no_way_on() => {
                    if self.is_stuck_again(play, &mut stuck) {
                        return Ok(at_last);
                    }
                }
                Frame::InLevel => continue,
            }
            self.begins_again(play);
        }
        Ok(Seen::Part)
    }

    /// Where the game stopped, and that it said `why`.
    fn stopped(&self, play: &Play<'_>, why: &WorldError) -> GameStop {
        GameStop {
            at: self.stands_at(play),
            message: why.to_string(),
        }
    }

    /// Plays a frame of the game.
    fn frame(&mut self, play: &Play<'_>) -> Result<Frame, PlayError> {
        let (progs, id) = (play.progs, play.id);
        let meets = self.looks_round(play);
        let command = play
            .bots
            .command(&mut self.mind, &mut self.world, progs, FRAME)
            .map_err(PlayError::World)?;
        if let Some(command) = command {
            self.world.set_command(id, command);
        }
        let alone = match meets {
            Meets::Harmful => {
                let alone = self.alone(play)?;
                let unguarded = play.plays_out(play.unguarded(alone.clone()))?;
                Some((alone, unguarded))
            }
            Meets::Nothing => None,
        };
        self.world.frame(progs, FRAME).map_err(PlayError::World)?;
        // No one reads what the game sends or sounds.
        drop(self.world.take_messages(id));
        drop(self.world.take_sounds());
        let asked = self.world.take_host_command();
        if let Some(HostCommand::Restart(_)) = asked {
            return Ok(Frame::BeginsAgain);
        }
        if has_left_level(&self.world, progs, id, asked.as_ref()) {
            return Ok(Frame::Left);
        }
        match alone {
            Some((before, Fate::Dead)) => {
                // The frame may have taken it out of the liquid that killed it.
                let swam = play.player(&before).is_some_and(|me| me.waterlevel > 0.0);
                let world = if swam { &before } else { &self.world };
                if let Some(map) = play.bots.map() {
                    self.mind.note_killed_by_level(Level {
                        map,
                        world,
                        progs,
                        id,
                    });
                }
                return Ok(Frame::Died);
            }
            Some((alone, Fate::Alive(health))) => {
                // What `god` kept from the player is what the level takes. The rest of what happened to
                // it, as what heals it, holds.
                if let Some(me) = play.player(&self.world)
                    && health < me.health
                    && let Fate::Alive(guarded) = play.plays_out(alone)?
                {
                    let health = QcValue::Float((me.health - (guarded - health)).max(health));
                    self.world
                        .set_field_value(progs, me.number, "health", &health)
                        .map_err(PlayError::Edit)?;
                }
            }
            None => {}
        }
        Ok(Frame::InLevel)
    }

    /// A copy of the game with no foe nor missile in it (BOT-12.11).
    fn alone(&self, play: &Play<'_>) -> Result<World, PlayError> {
        let mut world = self.world.copy_to_try();
        for body in world.bodies(play.progs) {
            // A grenade that lies still is no less a missile. What else has a box does no harm.
            let has_box = match Solid::from_float(body.solid) {
                Solid::BBox | Solid::SlideBox => true,
                Solid::Not | Solid::Trigger | Solid::Bsp | Solid::Other(_) => false,
            };
            if body.number != play.id.edict() && (has_box || has_flag(&body, FL_MONSTER)) {
                world
                    .remove_entity(play.progs, body.number)
                    .map_err(PlayError::Edit)?;
            }
        }
        // The player does not come up for air as a person does, so that it drowns says nothing of the
        // level. A game that has no such field keeps no such time.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "QuakeC's `time` is a float"
        )]
        let has_air = QcValue::Float((world.time() + BREATH) as f32);
        match world.set_field_value(play.progs, play.id.edict(), "air_finished", &has_air) {
            Ok(()) | Err(EditError::NoSuchField(_)) => {}
            Err(why) => return Err(PlayError::Edit(why)),
        }
        Ok(world)
    }

    /// Notes where the player is and what it meets there, and has it ask for `god` when it is not in
    /// it: a foe that kills the player says nothing of the level (BOT-12.2). Says whether what it
    /// meets may harm it.
    fn looks_round(&mut self, play: &Play<'_>) -> Meets {
        let bodies = self.world.bodies(play.progs);
        let Some(me) = bodies.iter().find(|body| body.number == play.id.edict()) else {
            return Meets::Nothing;
        };
        let met = bodies.iter().filter(|body| body.abs.touches(me.abs));
        let near = me.abs.grown(Vec3::splat(NEXT_FRAME));
        let is_trigger =
            |body: &Body| Solid::from_float(body.solid) == Solid::Trigger && body.abs.touches(near);
        let meets = if me.waterlevel > 0.0 || bodies.iter().any(is_trigger) {
            Meets::Harmful
        } else {
            Meets::Nothing
        };
        self.met
            .extend(met.map(|body| EdictNumber::new(body.number)));
        let areas = play.bots.areas();
        self.way
            .extend(areas.and_then(|areas| areas.place_at(standing(me))));
        if !has_flag(me, FL_GODMODE) && self.world.time() - self.asked_at > ASKS_AGAIN {
            self.world.client_command(play.id, "god");
            self.asked_at = self.world.time();
        }
        meets
    }

    /// Where the player stands.
    fn stands_at(&self, play: &Play<'_>) -> Vec3 {
        play.player(&self.world).map_or_default(|me| standing(&me))
    }

    /// Those of `sought` that are in the game and that the player has not come to (BOT-12.4).
    fn missing(&self, play: &Play<'_>, sought: &[EdictNumber]) -> Vec<EdictNumber> {
        let there: BTreeSet<usize> = self.numbers(play).collect();
        let is_there = |edict: EdictNumber| there.contains(&edict.index());
        let left = sought.iter().copied();
        left.filter(|&edict| !self.met.contains(&edict) && is_there(edict))
            .collect()
    }

    /// Whether a player touches `edict` from a place that moves lead to (BOT-12.9).
    fn may_touch(&self, play: &Play<'_>, pits: &Pits<'_>, edict: EdictNumber) -> bool {
        let level = Level {
            map: pits.map,
            world: &self.world,
            progs: play.progs,
            id: play.id,
        };
        let bodies = self.world.bodies(play.progs);
        let body = bodies.iter().find(|body| body.number == edict.index());
        let places = body
            .zip(self.mind.navigator())
            .map(|(body, navigator)| navigator.touch_points(level, body.abs));
        places
            .into_iter()
            .flatten()
            .any(|(place, _)| pits.is_reached(place))
    }
}
