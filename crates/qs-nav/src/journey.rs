// SPDX-License-Identifier: GPL-3.0-or-later

//! The way from one floor to another (NAV-4). A route is planned over moves that no one has tried,
//! and each is tried from where the player is, in a copy of the game as it is then, just before it
//! is made. So what a door or a lift does at that moment is in the trial, and nothing is tried that
//! no one goes to make. Quake III keeps a player off a move that failed it for a while
//! (`BotAddToAvoidReach`).
//!
//! Implements NAV-4.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::sync::Arc;
use std::time::Duration;

use qs_sim::{EdictNumber, STEP_HEIGHT, UserCmd, World};
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::attempt::{Attempt, RUN, SLIDES_OFF};
use crate::failures::{Blocked, Failures, KEPT_OUT, Stopped, TRIES};
use crate::goals::{Goals, Pursuit};
use crate::known_moves::{KnownMoves, MoveId};
use crate::level::Level;
use crate::moves::{Lands, Move, Travel, running};
use crate::player::{AirSteering, Player};
use crate::scene::Scene;
use crate::sidestep::Sidestep;
use crate::stops::{AT_REST, MovingThings};
use crate::trial::{Outcome, Trial};
use crate::water::Harm;

/// How many times in a row, each within [`KEPT_OUT`] of the last, a player makes a move before that
/// counts as a failure: it goes to and fro. Quake III's `AVOIDREACH_TRIES`.
const IN_A_ROW: u32 = 4;
/// The most frames of trials in a frame of the player's: past them it stands, and goes on with the
/// trial in its next (NAV-4.4).
const FRAMES_TRIED: u8 = 24;
/// How much longer than its trial a move may take before it has failed.
const LONGER: f64 = 1.0;
/// How long a player runs over a floor and comes no nearer before the run has failed, in seconds,
/// and how much nearer counts. One that it has not gone on with for `LEFT_OFF` seconds it has left
/// off.
const HELD_OFF: f64 = 2.0;
const LEFT_OFF: f64 = 0.2;
const NEARER: f32 = 8.0;
/// How near the place it goes to a player is there, across.
const THERE: f32 = 24.0;
/// The speed a move's length is turned into a time by.
pub(crate) const RUNS: f32 = 320.0;
/// The same for a ride, and for a thing that is to come first.
pub(crate) const RIDE_COST: u32 = 3000;
/// The same for a run that something which has moved there stands across: the way round it, or a
/// try in vain.
const ROUND_COST: u32 = 3000;
/// The same for going into slime, so much that a player does it when it has nowhere else to go.
const SLIME_COST: u32 = 60_000;
/// The same for going where the player knows no way back from, as down into a pit (NAV-4.12).
const TRAP_COST: u32 = 60_000;
/// How long the thing that carries a player is stuck before the player gets off it, and before that
/// has no way on from there, in seconds (NAV-5.9).
const GETS_OFF_STUCK: f64 = 2.0;
const GIVES_UP_STUCK: f64 = 20.0;
/// How often, in seconds, a player looks about, and where the things that move are.
pub(crate) const LOOKS: f64 = 0.1;

/// What a player does next on its way (NAV-4.1).
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// It sends this command.
    Go(UserCmd),
    /// It has come to where it goes.
    Arrived,
    /// No route is left that it has not failed on lately.
    NoWay,
}

/// How often in a row a move was made, and when last.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Repeats {
    times: u32,
    last: f64,
}

/// A run over the floor that the player is on.
#[derive(Clone, Copy, Debug)]
struct FloorRun {
    to: Vec3,
    /// How near to there it has come, and since when it has come no nearer.
    nearest: f32,
    since: f64,
    /// When it went on with it last.
    last: f64,
    /// Where a thing stopped it last.
    stopped: Vec3,
    /// How it goes round what holds it up (NAV-3.10).
    sidestep: Sidestep,
}

/// A move being made, and when it has taken too long.
#[derive(Clone, Copy, Debug)]
struct Current {
    /// The move's place among those the player goes by, `None` for one back to a place (NAV-4.6).
    way: Option<MoveId>,
    attempt: Attempt,
    until: f64,
}

/// A route: the first of its moves, by its place among those the player goes by, and where the
/// player has set out for, to which it goes on when it goes elsewhere first (NAV-6.21). `None` when
/// it goes to what comes before all that it sets out for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Route {
    first: MoveId,
    sets_out_for: Option<PlaceId>,
}

impl Route {
    /// The same way, to what comes before all that the player sets out for: it goes there first,
    /// and then on to what it had set out for (NAV-6.22).
    pub(crate) const fn to_first(self) -> Self {
        Self {
            sets_out_for: None,
            ..self
        }
    }
}

/// Where a player goes on to from a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    /// Along a route.
    Go(Route),
    /// It is where it wants to be.
    Here,
    /// It has no way on.
    Nowhere,
}

impl Choice {
    /// Along `route`, when there is one.
    pub(crate) fn of(route: Option<Route>) -> Self {
        route.map_or(Self::Nowhere, Self::Go)
    }
}

/// Where a player is that a route is planned for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Position {
    pub(crate) place: PlaceId,
    pub(crate) at: Vec3,
}

/// A move that a trial has found to lead to another place than it was to.
#[derive(Clone, Copy, Debug)]
struct Found {
    way: MoveId,
    mv: Move,
    finding: Finding,
}

/// What a player found out of where a move leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Finding {
    /// To another place, or to none that it knows, as in the midst of a pool.
    Way,
    Nothing,
    /// To where the player knew it to lead.
    Known,
    /// To a place that it wants to go to, and knew no way to.
    Wanted,
    /// Out of the level, and the player means to leave it.
    LevelEnd,
}

/// What a player goes into on its way (NAV-4.7, NAV-4.12), each with all before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Risk {
    /// Only places that it can come back from.
    Return,
    /// Places that it knows no way back from, as the bottom of a pit, when no other is left.
    NoReturn,
    /// Lava.
    Lava,
}

/// The places that a player can come back to one from, by the moves that it knew then (NAV-4.12).
#[derive(Clone, Debug)]
struct WaysBack {
    to: PlaceId,
    /// How many moves it knew.
    moves: usize,
    from: BTreeSet<PlaceId>,
}

/// Whether a player makes a move that ends the level (NAV-6.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LevelEnd {
    Taken,
    KeptOut,
}

/// One player's way round a level (NAV-4): the moves of the level, those that have failed the
/// player lately, and the one it is making.
#[derive(Clone)]
pub struct Journey {
    moves: KnownMoves,
    failed: Failures,
    returns: Option<WaysBack>,
    /// Where it has set out for (NAV-6.21, NAV-6.22).
    pub(crate) goals: Goals,
    /// Where the player goes to stand, and the place of that.
    stands: Option<(PlaceId, Vec3)>,
    /// The moves that it has made lately, and the one that it made last, until it plans the next.
    lately: BTreeMap<MoveId, Repeats>,
    /// How often each move that it made has left it elsewhere than the move goes to, since it last
    /// came there by that move.
    strayed: BTreeMap<MoveId, u32>,
    last_made: Option<MoveId>,
    current: Option<Current>,
    /// The game as the trial of the move being made left it, from which the next is planned.
    ahead: Option<Box<World>>,
    /// The trial of the move that it makes next, by that move's place in `moves` as [`Current`] has
    /// it.
    trial: Option<(Option<MoveId>, Box<Trial>)>,
    /// How many ways back to a place have failed since the player was last at one.
    lost: usize,
    /// Whether a thing carries the player, and how many times one has set off with it since the
    /// player last made a move.
    is_carried: bool,
    carried: u8,
    /// Where the thing that carries the player was when it moved last, and when that was.
    carrier: Option<(Vec3, f64)>,
    /// What it does in the air with no move under way.
    air: AirSteering,
    level_end: LevelEnd,
    floor_run: Option<FloorRun>,
    /// How many frames of trials it has left this frame.
    left: u8,
    /// The things that move, as the player has seen them, and when it looks again.
    things: MovingThings,
    looks: f64,
}

impl Journey {
    /// A journey in a level that has `moves`, in the order of the places that they start from, as
    /// [`Areas::moves`] gives them.
    #[must_use]
    pub fn new(moves: Arc<[Move]>) -> Self {
        Self {
            moves: KnownMoves::of(moves),
            failed: Failures::default(),
            returns: None,
            goals: Goals::default(),
            stands: None,
            lately: BTreeMap::new(),
            strayed: BTreeMap::new(),
            last_made: None,
            current: None,
            ahead: None,
            trial: None,
            lost: 0,
            is_carried: false,
            carried: 0,
            carrier: None,
            air: AirSteering::NEW,
            level_end: LevelEnd::KeptOut,
            floor_run: None,
            left: 0,
            things: MovingThings::default(),
            looks: 0.0,
        }
    }

    /// The player has died, and is about to be somewhere else: it leaves off what it was doing.
    pub(crate) fn dies(&mut self) {
        self.goals.forgets();
        self.current = None;
        self.last_made = None;
        self.ahead = None;
        self.trial = None;
        self.lost = 0;
        self.is_carried = false;
        self.carried = 0;
        self.air = AirSteering::NEW;
        self.floor_run = None;
    }

    /// Has the moves that it gave up in its routes again (NAV-4.3); false when it gave none up.
    pub(crate) fn takes_up(&mut self) -> bool {
        self.failed.take_up()
    }

    /// Whether a move that is kept out of its routes at `now` comes back into them by itself
    /// (NAV-4.3).
    pub(crate) fn waits_for_a_way(&mut self, now: f64) -> bool {
        self.failed.waits_for_one(now)
    }

    /// The things that stopped the player in the moves that it means to make again, by their
    /// edicts, with the last time that each did (NAV-6.13).
    pub(crate) fn stopped_by(&self, now: f64) -> BTreeMap<EdictNumber, Blocked> {
        self.failed.stopped_by(now)
    }

    /// Has the moves that `thing` stopped, and that are not given up, in its routes again, as that
    /// set off at `opened`.
    pub(crate) fn lets_by(&mut self, thing: EdictNumber, opened: f64) {
        self.failed.lets_by(thing, opened);
    }

    /// Has the moves that `thing` stopped in its routes again, given up or not, as the player has
    /// set it off at `opened` by what it used.
    pub(crate) fn moved_by_use(&mut self, thing: EdictNumber, opened: f64) {
        self.failed.moved_by_use(thing, opened);
    }

    /// Has all the moves that `thing` stopped in its routes again, given up or not, as the player
    /// has found out that it moves.
    pub(crate) fn may_pass(&mut self, thing: EdictNumber) {
        self.failed.may_pass(thing);
    }

    /// Adds `moves` to those it goes by.
    fn learn(&mut self, moves: Vec<Move>) {
        for mv in moves {
            self.moves.add(mv);
        }
    }

    /// What the player of `level` does this frame to come to `to`, a place on one of its floors
    /// (NAV-4.1).
    pub fn step(&mut self, level: Level<'_>, to: Vec3) -> Step {
        let Some(me) = level.player() else {
            return Step::NoWay;
        };
        self.look(&level, &me);
        let scene = level.scene(&self.things);
        let goal = scene.place_at(to);
        let is_there = goal.is_some() && scene.place_at(me.at) == goal;
        if self.current.is_none() && is_there {
            return self.over_floor(&level, &me, to);
        }
        let choose = |journey: &Self, scene: &Scene<'_>, here: Position| {
            if Some(here.place) == goal {
                return Choice::Here;
            }
            let is_goal = |there: Position| Some(there.place) == goal;
            Choice::of(journey.route(scene, here, Risk::NoReturn, is_goal, |_| true))
        };
        match self.advance(&level, &me, &choose) {
            Some(command) => Step::Go(command),
            // The move that it was making has just brought it there.
            None if is_there => self.over_floor(&level, &me, to),
            None => Step::NoWay,
        }
    }

    /// Looks where the things of the level are, a few times a second (NAV-5.2), and has its frame's
    /// share of trials again.
    pub(crate) fn look(&mut self, level: &Level<'_>, me: &Player) {
        self.left = FRAMES_TRIED;
        if level.world.time() >= self.looks {
            // It looks again in the next frame while it finds something.
            match self
                .things
                .look(level.areas, level.world, level.progs, &me.motion)
            {
                Some(moves) => self.learn(moves),
                None => self.looks = level.world.time() + LOOKS,
            }
        }
    }

    /// Has the player make a move that ends the level from now on, or keep out of it.
    pub(crate) const fn on_level_end(&mut self, level_end: LevelEnd) {
        self.level_end = level_end;
    }

    /// Has the player go to `stands`, a point and the place of that, from now on.
    pub(crate) const fn goes_to(&mut self, stands: Option<(PlaceId, Vec3)>) {
        self.stands = stands;
    }

    /// Has the player look where the things that move are at its next step, and not when it is time
    /// to.
    pub(crate) const fn looks_now(&mut self) {
        self.looks = 0.0;
    }

    /// The things that move, as the player has seen them.
    pub(crate) const fn things(&self) -> &MovingThings {
        &self.things
    }

    /// The command of a player that makes the moves that `choose` gives from each place it comes
    /// to, `None` when that gives it none from where it is (NAV-4.1). While it makes one it tries
    /// the next, from the game as the trial of the one left it (NAV-4.4).
    pub(crate) fn advance(
        &mut self,
        level: &Level<'_>,
        me: &Player,
        choose: &dyn Fn(&Self, &Scene<'_>, Position) -> Choice,
    ) -> Option<UserCmd> {
        if let Some(command) = self.makes_on(level, me) {
            self.carried = 0;
            self.air = AirSteering::NEW;
            if let Some(ahead) = self.ahead.take() {
                let from = Level {
                    world: &ahead,
                    ..*level
                };
                self.tries(&from, choose);
                self.ahead = Some(ahead);
            }
            return Some(command);
        }
        if me.carried_by.is_some() && !self.is_carried {
            self.carried = self.carried.saturating_add(1);
        }
        self.is_carried = me.carried_by.is_some();
        let stuck = self.stuck_for(me, level.world.time());
        if stuck > GIVES_UP_STUCK {
            return None;
        }
        // What it tried while it made the last move it makes at once, though what it is on sets
        // off.
        let goes_on = |(_, trial): &(Option<MoveId>, Box<Trial>)| {
            matches!(trial.outcome, Some(Outcome::Made(_))) && trial.holds_for(me)
        };
        if me.carried_by.is_some()
            && self.trial.as_ref().is_some_and(goes_on)
            && let Some(command) = self.sets_out(level, me)
        {
            return Some(command);
        }
        let gets_off = self.carried > 1 || stuck > GETS_OFF_STUCK;
        if let Some(edict) = me.carried_by.filter(|_| gets_off) {
            return Some(self.gets_off(level, me, edict, choose));
        }
        // It plans from where it lands, or where it is taken. What it was trying in water goes on:
        // by a wall the game throws it up there and it falls back, again and again.
        if me.carried_by.is_some() || me.is_in_the_air() {
            self.trial.take_if(|(_, trial)| !trial.began_in_water());
            self.goes_on_trying(level);
            self.notes_failure(level);
            return Some(self.comes_down(level, me));
        }
        // At the top of its way up it hardly moves, and is in the air still.
        if me.on_ground || me.swims {
            self.air = AirSteering::NEW;
        }
        self.trial.take_if(|(_, trial)| !trial.holds_for(me));
        if me.has_stopped() {
            let place = level.scene(&self.things).place_at(me.at);
            self.has_come(place, me.at, level.world.time());
        }
        if !self.tries(level, choose) {
            return None;
        }
        Some(
            self.sets_out(level, me)
                .unwrap_or_else(|| me.stops(level.areas)),
        )
    }

    /// The command of a player in the air, or on a thing that moves. One that has been in the air
    /// for longer than a fall takes is held up there, as by a wind: it steers one way after another
    /// (NAV-4.11).
    fn comes_down(&mut self, level: &Level<'_>, me: &Player) -> UserCmd {
        if me.carried_by.is_some() {
            self.air = AirSteering::NEW;
            return me.holds_on();
        }
        let steers = self.air.steers(level.world.time());
        steers.unwrap_or_else(|| me.stops(level.areas))
    }

    /// How long the thing that carries the player has not moved by `now`, in seconds, as something
    /// is in its way (NAV-5.9). 0 when none carries it.
    fn stuck_for(&mut self, me: &Player, now: f64) -> f64 {
        let Some(at) = me.carried_at else {
            self.carrier = None;
            return 0.0;
        };
        let (_, since) = self
            .carrier
            .filter(|(was, _)| (*was - at).length() < AT_REST)
            .unwrap_or((at, now));
        self.carrier = Some((at, since));
        now - since
    }

    /// The player is at rest at `place` after a move, or goes on from there: the move has not
    /// failed it when that is where it goes to, and the player has not slid on (NAV-4.8).
    fn has_come(&mut self, place: Option<PlaceId>, at: Vec3, now: f64) {
        let Some(way) = self.last_made.take() else {
            return;
        };
        if self.moves.get(way).map(|mv| mv.to) == place {
            self.failed.makes(way, now);
            self.strayed.remove(&way);
            return;
        }
        let times = self.strayed.entry(way).or_insert(0);
        *times = times.saturating_add(1);
        if *times >= TRIES
            && let Some(mv) = self.moves.get(way)
        {
            self.failed.strays(way);
            self.failed.add(
                (way, mv.to),
                now,
                Stopped {
                    at,
                    ..Stopped::default()
                },
            );
        }
    }

    /// Notes that the player makes the move `way` from `now`, which has failed when the player goes
    /// to and fro by it (NAV-4.8).
    fn makes(&mut self, way: MoveId, now: f64, at: Vec3) {
        self.lately.retain(|_, mv| now - mv.last < KEPT_OUT);
        let mv = self.lately.entry(way).or_insert(Repeats {
            times: 0,
            last: now,
        });
        mv.times = mv.times.saturating_add(1);
        mv.last = now;
        if mv.times > IN_A_ROW {
            self.lately.remove(&way);
            if let Some(mv) = self.moves.get(way) {
                self.failed.add(
                    (way, mv.to),
                    now,
                    Stopped {
                        at,
                        ..Stopped::default()
                    },
                );
            }
        }
    }

    /// The command of a player that the thing `edict` carries, and has set off with again before
    /// the player could leave it: it tries the moves off the thing from where that is now, and
    /// makes the first that can be made and has a way on (NAV-5.8).
    fn gets_off(
        &mut self,
        level: &Level<'_>,
        me: &Player,
        edict: EdictNumber,
        choose: &dyn Fn(&Self, &Scene<'_>, Position) -> Choice,
    ) -> UserCmd {
        self.trial
            .take_if(|(way, trial)| way.is_some() || !trial.holds_for(me));
        if self.trial.is_none() {
            let scene = level.scene(&self.things);
            let mut ways = scene.ways_off(edict, &me.motion);
            ways.retain(|mv| {
                let there = Position {
                    place: mv.to,
                    at: mv.end,
                };
                choose(self, &scene, there) != Choice::Nowhere
            });
            let way = self.lost.checked_rem(ways.len());
            self.trial = way
                .and_then(|way| ways.get(way).copied())
                .and_then(|mv| {
                    Trial::new(
                        Attempt::new(mv),
                        &scene,
                        level.world.copy_to_try(),
                        level.id,
                    )
                })
                .map(|trial| (None, Box::new(trial)));
        }
        self.goes_on_trying(level);
        self.notes_failure(level);
        self.sets_out(level, me).unwrap_or_else(|| me.holds_on())
    }

    /// The command of a player that no route leads on for from where it is but through lava: it
    /// goes that way (NAV-4.7). `None` when another does, or none does.
    pub(crate) fn breaks_out(&mut self, level: &Level<'_>, me: &Player) -> Option<UserCmd> {
        let choose = |journey: &Self, scene: &Scene<'_>, here: Position| {
            let to_dry = |place| place != here.place && scene.harm(place) != Harm::Kills;
            let to_any = |place| place != here.place;
            let route = |risk, is_goal: &dyn Fn(PlaceId) -> bool| {
                let mut found = None;
                journey.search(
                    scene,
                    here,
                    (risk, None),
                    |_| true,
                    |there, _, first| {
                        found = first.filter(|_| is_goal(there.place)).map(|first| Route {
                            first,
                            sets_out_for: None,
                        });
                        found.is_none()
                    },
                );
                found
            };
            // It has tried the ways back to a place already.
            if route(Risk::NoReturn, &to_any).is_some() {
                return Choice::Here;
            }
            let route = route(Risk::Lava, &to_dry).or_else(|| route(Risk::Lava, &to_any));
            route.map_or(Choice::Here, Choice::Go)
        };
        self.advance(level, me, &choose)
    }

    /// The command that goes on with the move being made, `None` when there is none, or it is made
    /// or has failed.
    fn makes_on(&mut self, level: &Level<'_>, me: &Player) -> Option<UserCmd> {
        let now = level.world.time();
        let current = self.current.as_mut()?;
        let scene = level.scene(&self.things);
        if current.attempt.is_made(&scene, me) {
            self.last_made = current.way;
            self.failed.to.remove(&current.attempt.planned().to);
        } else if now > current.until {
            match current.way {
                Some(way) => self.failed.stop(&self.moves, &scene, (way, me.at), now),
                None => self.lost = self.lost.saturating_add(1),
            }
        } else {
            return Some(current.attempt.command(&scene, me));
        }
        self.current = None;
        self.ahead = None;
        None
    }

    /// Tries the moves that `choose` gives from the player's place in `level` until one can be made
    /// or this frame's share is used up; false when `choose` gives none.
    fn tries(
        &mut self,
        level: &Level<'_>,
        choose: &dyn Fn(&Self, &Scene<'_>, Position) -> Choice,
    ) -> bool {
        loop {
            if self.trial.is_none() {
                let scene = level.scene(&self.things);
                let Some(me) = Player::of(level.world, level.progs, level.id) else {
                    return false;
                };
                let place = scene.place_at(me.at);
                if let Some(here) = place
                    && !self.knows_returns_to(here)
                {
                    self.returns = Some(WaysBack {
                        to: here,
                        moves: self.moves.len(),
                        from: self.moves.leading_to(here),
                    });
                }
                let choice = place.map(|place| choose(self, &scene, Position { place, at: me.at }));
                let is_cut_off =
                    || place.is_some_and(|here| self.moves.from(here).next().is_none());
                let (way, attempt) = match choice {
                    Some(Choice::Go(Route {
                        first: way,
                        sets_out_for,
                    })) => {
                        self.lost = 0;
                        // It chooses again, with that left alone.
                        let now = level.world.time();
                        if self.goals.goes_for(sets_out_for, now) == Pursuit::LeftOff {
                            continue;
                        }
                        let mv = self.moves.get(way).copied();
                        let stand = |mv: &Move| {
                            let goal = self.stands.filter(|(place, _)| *place == mv.to);
                            goal.map(|(_, at)| at)
                        };
                        let attempt = mv.map(|mv| Attempt::from_floor(mv).to_stand_at(stand(&mv)));
                        (Some(way), attempt)
                    }
                    Some(Choice::Nowhere) if is_cut_off() => {
                        let back = scene.way_back(me.at, place, self.lost);
                        (None, back.map(Attempt::new))
                    }
                    Some(Choice::Here | Choice::Nowhere) => {
                        self.lost = 0;
                        return false;
                    }
                    None => {
                        let back = scene.way_back(me.at, None, self.lost);
                        (None, back.map(Attempt::new))
                    }
                };
                self.trial = attempt
                    .and_then(|attempt| {
                        Trial::new(attempt, &scene, level.world.copy_to_try(), level.id)
                    })
                    .map(|trial| (way, Box::new(trial)));
            }
            if self.trial.is_none() {
                self.lost = 0;
                return false;
            }
            self.goes_on_trying(level);
            let failed = self.notes_failure(level);
            // What it is to do about a thing in its way it knows only in the next frame.
            let is_stopped = failed.is_some_and(|way| self.failed.is_by_a_thing(way));
            if is_stopped || self.trial.is_some() {
                return true;
            }
        }
    }

    /// Whether `returns` has the places that lead to `here` by all the moves known now.
    fn knows_returns_to(&self, here: PlaceId) -> bool {
        let known = self.returns.as_ref();
        known.is_some_and(|known| known.to == here && known.moves == self.moves.len())
    }

    /// Whether a player that goes from `place` to `to` knows no way back.
    fn is_one_way(&self, place: PlaceId, to: PlaceId) -> bool {
        self.returns
            .as_ref()
            .is_some_and(|returns| returns.from.contains(&place) && !returns.from.contains(&to))
    }

    /// Notes that the trial under way has failed, when it has, and what it found (NAV-4.3,
    /// NAV-4.5). Gives the move that failed.
    fn notes_failure(&mut self, level: &Level<'_>) -> Option<MoveId> {
        let level_end = self.level_end;
        let failed = self.trial.take_if(|(_, trial)| match trial.outcome {
            Some(Outcome::LevelEnd) => level_end == LevelEnd::KeptOut,
            Some(Outcome::Missed(_) | Outcome::Untried) => true,
            Some(Outcome::Made(_)) | None => false,
        });
        let (way, trial) = failed?;
        let Some(way) = way else {
            self.lost = self.lost.saturating_add(1);
            return None;
        };
        let after = Level {
            world: trial.world(),
            ..*level
        };
        let at = trial.at();
        let scene = after.scene(&self.things);
        self.failed
            .stop(&self.moves, &scene, (way, at), level.world.time());
        self.finds(level, way, &trial, |_| false);
        Some(way)
    }

    /// Goes on with the trial under way until it is over or this frame's share is used up.
    fn goes_on_trying(&mut self, level: &Level<'_>) {
        let scene = level.scene(&self.things);
        let Some((_, trial)) = &mut self.trial else {
            return;
        };
        while trial.outcome.is_none() && self.left > 0 {
            self.left = self.left.saturating_sub(1);
            trial.goes_on(&scene);
        }
    }

    /// Begins to try `made`, a move from the player's place that leads no one knows where, to find
    /// out (NAV-4.5).
    pub(crate) fn finds_out(&mut self, level: &Level<'_>, mv: Move) {
        let way = self.moves.add(mv);
        let attempt = Attempt::from_floor(mv);
        let scene = level.scene(&self.things);
        self.trial = Trial::new(attempt, &scene, level.world.copy_to_try(), level.id)
            .map(|trial| (Some(way), Box::new(trial)));
    }

    /// Whether the player can still make the move that it has tried last.
    pub(crate) fn is_ready(&self, me: &Player) -> bool {
        self.trial
            .as_ref()
            .is_some_and(|(_, trial)| trial.holds_for(me))
    }

    /// Tries the move that it has tried last once more from where the player has slid to since
    /// (NAV-6.16), unless it is somewhere else by now, as after a fight.
    pub(crate) fn tries_again(&mut self, level: &Level<'_>, me: &Player) {
        let slid = self.trial.take().filter(|(_, trial)| trial.is_near(me));
        let scene = level.scene(&self.things);
        self.trial = slid.and_then(|(way, trial)| {
            let attempt = Attempt::from_floor(*trial.attempt.planned());
            Trial::new(attempt, &scene, level.world.copy_to_try(), level.id)
                .map(|trial| (way, Box::new(trial)))
        });
    }

    /// Does not make the move that it has tried last.
    pub(crate) fn stays(&mut self) {
        self.trial = None;
    }

    /// The move under way, when it leads where something sends the player.
    pub(crate) fn is_sent_by(&self) -> Option<&Move> {
        let mv = self.moves.get(self.current.as_ref()?.way?)?;
        (mv.lands == Lands::Elsewhere).then_some(mv)
    }

    /// Goes where `entered` was found to lead, by the move that the player learnt then (NAV-6.7);
    /// false when it has not found that out from there.
    pub(crate) fn enters(&mut self, level: &Level<'_>, entered: &Move) -> bool {
        let mut ways = self.moves.from(entered.from);
        let known = ways.find_map(|way| {
            let mv = *self.moves.get(way)?;
            let is_it = mv.lands == Lands::Elsewhere && mv.to != mv.from;
            (is_it && mv.end == entered.end).then_some((way, mv))
        });
        let scene = level.scene(&self.things);
        self.trial = known.and_then(|(way, mv)| {
            Trial::new(
                Attempt::from_floor(mv),
                &scene,
                level.world.copy_to_try(),
                level.id,
            )
            .map(|trial| (Some(way), Box::new(trial)))
        });
        self.trial.is_some()
    }

    /// Goes on finding out where that move leads: `None` until it is over, and then whether it
    /// leads to another place. The player goes in at once where it leads to one that `is_wanted`.
    pub(crate) fn found_out(
        &mut self,
        level: &Level<'_>,
        is_wanted: impl Fn(PlaceId) -> bool,
    ) -> Option<Finding> {
        self.goes_on_trying(level);
        if self
            .trial
            .as_ref()
            .is_some_and(|(_, trial)| trial.outcome.is_none())
        {
            return None;
        }
        let scene = level.scene(&self.things);
        let kills = |place| scene.harm(place) == Harm::Kills;
        let found = self.trial.as_ref().and_then(|(_, trial)| {
            let mv = trial.attempt.planned();
            match trial.outcome? {
                Outcome::LevelEnd if self.level_end == LevelEnd::Taken => Some(Finding::LevelEnd),
                Outcome::Made(_) if mv.to != mv.from && !kills(mv.to) => Some(Finding::Known),
                Outcome::LevelEnd | Outcome::Made(_) | Outcome::Missed(_) | Outcome::Untried => {
                    None
                }
            }
        });
        // The trial stays, for the player to set out by.
        if found.is_some() {
            return found;
        }
        // What it has seen on the way is no way that this leads.
        let Some((Some(way), mut trial)) = self.trial.take() else {
            return Some(Finding::Nothing);
        };
        let Some(found) = self.finds(level, way, &trial, is_wanted) else {
            return Some(if trial.is_sent {
                Finding::Way
            } else {
                Finding::Nothing
            });
        };
        if found.finding == Finding::Wanted {
            trial.leads_by(found.mv);
            self.trial = Some((Some(found.way), trial));
        }
        Some(found.finding)
    }

    /// Learns where the move `way` leads when its trial ended in another place than it was to: up
    /// on a lift that the player did not know, or past a teleporter (NAV-4.5). Gives the move
    /// there.
    fn finds(
        &mut self,
        level: &Level<'_>,
        way: MoveId,
        trial: &Trial,
        is_wanted: impl Fn(PlaceId) -> bool,
    ) -> Option<Found> {
        let (&mv, ended) = self.moves.get(way).zip(trial.ended())?;
        let after = Level {
            world: trial.world(),
            ..*level
        };
        while let Some(moves) =
            self.things
                .look(after.areas, after.world, after.progs, &ended.motion)
        {
            self.learn(moves);
        }
        let to = after.scene(&self.things).place_at(ended.at)?;
        if to == mv.from {
            return None;
        }
        let known = self.moves.from(mv.from).find(|&way| {
            let known = self.moves.get(way);
            known.is_some_and(|known| known.to == to && known.lands == Lands::Elsewhere)
        });
        let mv = Move {
            to,
            lands: Lands::Elsewhere,
            ..mv
        };
        if let Some(way) = known {
            let finding = Finding::Way;
            return Some(Found { way, mv, finding });
        }
        let here = Position {
            place: mv.from,
            at: mv.start,
        };
        let scene = level.scene(&self.things);
        let kills = scene.harm(to) == Harm::Kills;
        let has_way = || self.lengths(&scene, here, |_| true).contains_key(&to);
        let finding = if is_wanted(to) && !kills && !has_way() {
            Finding::Wanted
        } else {
            Finding::Way
        };
        Some(Found {
            way: self.moves.add(mv),
            mv,
            finding,
        })
    }

    /// Begins to make the move whose trial said that it can be made; `None` while that is not over.
    fn sets_out(&mut self, level: &Level<'_>, me: &Player) -> Option<UserCmd> {
        self.trial.as_ref()?.1.outcome?;
        let (way, trial) = self.trial.take()?;
        // One that is no move of the level's was tried from where the player was.
        let mv = *trial.attempt.planned();
        let mut attempt = if way.is_some() {
            Attempt::from_floor(mv).to_stand_at(trial.attempt.stands_at())
        } else {
            Attempt::new(mv)
        };
        let command = attempt.command(&level.scene(&self.things), me);
        if let Some(way) = way {
            self.has_come(Some(mv.from), me.at, level.world.time());
            self.makes(way, level.world.time(), me.at);
        }
        self.current = Some(Current {
            way,
            attempt,
            until: level.world.time() + trial.time() + LONGER,
        });
        self.ahead = Some(Box::new(trial.into_world()));
        Some(command)
    }

    /// Whether the player, on its way over the floor to `to`, has come no nearer for long, as a
    /// shut door stands across. The run is then a move that has failed it (NAV-4.13).
    fn is_held_off(&mut self, level: &Level<'_>, me: &Player, to: Vec3) -> bool {
        let now = level.world.time();
        let away = (to - me.at).length();
        let scene = level.scene(&self.things);
        // One that it left off to do something else begins anew.
        let going_on = self.floor_run.filter(|run| now - run.last < LEFT_OFF);
        // What it goes round is still in its way to somewhere else ahead, as to one that walks on.
        let is_ahead = |run: &FloorRun| (run.to - me.at).with_z(0.0).dot(to - me.at) > 0.0;
        let ahead = going_on.filter(is_ahead);
        let sidestep = ahead.map_or(Sidestep::NEW, |run| run.sidestep);
        let mut run = going_on.filter(|run| run.to == to).unwrap_or(FloorRun {
            to,
            last: now,
            nearest: f32::INFINITY,
            since: now,
            stopped: me.at,
            sidestep,
        });
        run.last = now;
        if away < run.nearest - NEARER {
            run.nearest = away;
            run.since = now;
        }
        if !scene.against(me.at).is_empty() {
            run.stopped = me.at;
        }
        let place = scene.place_at(me.at);
        if now - run.since < HELD_OFF {
            self.floor_run = Some(run);
            return false;
        }
        self.floor_run = None;
        let Some(place) = place else {
            return true;
        };
        let way = self.run_over(place, to).unwrap_or_else(|| {
            self.moves.add(Move {
                from: place,
                to: place,
                travel: Travel::Walk,
                start: me.at,
                end: to,
                edge: 0.0,
                lands: Lands::AtEnd,
            })
        });
        let scene = level.scene(&self.things);
        self.failed
            .stop(&self.moves, &scene, (way, run.stopped), now);
        true
    }

    /// The run over the floor `place` to `to` that has failed the player, by its number among the
    /// moves.
    fn run_over(&self, place: PlaceId, to: Vec3) -> Option<MoveId> {
        self.moves.from(place).find(|&way| {
            let mv = self.moves.get(way);
            mv.is_some_and(|mv| mv.to == place && mv.end == to)
        })
    }

    /// Whether the run to `to` over the floor that a player at `here` is on has failed it and is
    /// kept out of its way now, as what stopped it then is between them (NAV-4.13).
    pub(crate) fn is_kept_from(&self, scene: &Scene<'_>, here: Position, to: Vec3) -> bool {
        let Some(way) = self.run_over(here.place, to) else {
            return false;
        };
        let Some((mv, failed)) = self.moves.get(way).zip(self.failed.moves.get(&way)) else {
            return false;
        };
        let run = Move {
            start: here.at,
            ..*mv
        };
        failed.until > scene.world.time() && failed.still_stops(&run, scene)
    }

    /// Runs over the floor that the player and the place are both on.
    pub(crate) fn over_floor(&mut self, level: &Level<'_>, me: &Player, to: Vec3) -> Step {
        let way = (to - me.at).with_z(0.0);
        // One that swims comes to its height too.
        let up = to.z() - me.at.z();
        let is_level = !me.swims || up.abs() <= STEP_HEIGHT;
        let is_over = way.length() < THERE;
        if is_over && is_level {
            self.floor_run = None;
            return Step::Arrived;
        }
        if self.is_held_off(level, me, to) {
            return Step::NoWay;
        }
        let mut sidestep = self.floor_run.map_or(Sidestep::NEW, |run| run.sidestep);
        // One that slides the other way, as after a jump, stops first, and so does one that would
        // slide over an edge. One that goes round a thing may go away from its goal for that.
        let scene = level.scene(&self.things);
        let slides_off = me.on_ground && scene.is_over_a_drop(me.slides_to(), SLIDES_OFF);
        let slides_back = me.velocity.dot(way) < 0.0 && !sidestep.is_held_up();
        if (slides_back || slides_off) && !me.is_at_rest() {
            return Step::Go(me.stops(level.areas));
        }
        let is_let_by = || scene.moves_beside(me.at);
        let across = if is_over {
            UserCmd::default()
        } else {
            sidestep.command(me, way, is_let_by)
        };
        if let Some(run) = &mut self.floor_run {
            run.sidestep = sidestep;
        }
        let up = if is_level { 0.0 } else { RUN.copysign(up) };
        Step::Go(UserCmd { up, ..across })
    }

    /// The quickest route from `here` to a place that `is_goal`, `None` when there is none
    /// (NAV-4.2). It goes only through places that the player `knows`. When the player has set out
    /// for another such place, it goes there, and to the nearest first only when that is on its way
    /// (NAV-6.21).
    pub(crate) fn route(
        &self,
        scene: &Scene<'_>,
        here: Position,
        risk: Risk,
        is_goal: impl Fn(Position) -> bool,
        knows: impl Fn(PlaceId) -> bool,
    ) -> Option<Route> {
        let quickest = |from, is_end: &dyn Fn(Position) -> bool| {
            let mut found = None;
            self.search(
                scene,
                from,
                (risk, self.stands),
                &knows,
                |there, cost, first| {
                    found = first
                        .filter(|_| is_end(there))
                        .map(|first| (first, there, cost));
                    found.is_none()
                },
            );
            found
        };
        let (first, end, _) = quickest(here, &is_goal)?;
        let nearest = Route {
            first,
            sets_out_for: Some(end.place),
        };
        let Some(kept) = self.goals.place().filter(|&kept| kept != end.place) else {
            return Some(nearest);
        };
        let Some((first, _, left)) = quickest(here, &|there| there.place == kept && is_goal(there))
        else {
            return Some(nearest);
        };
        let on_from_there = quickest(end, &|there| there.place == kept);
        let is_on_the_way = on_from_there.is_some_and(|(_, _, cost)| cost <= left);
        Some(Route {
            first: if is_on_the_way { nearest.first } else { first },
            sets_out_for: Some(kept),
        })
    }

    /// How long the way from `here` to each place that the player `knows` is, in the units that it
    /// runs in the time, and where it comes to the place (NAV-6.9).
    pub(crate) fn lengths(
        &self,
        scene: &Scene<'_>,
        here: Position,
        knows: impl Fn(PlaceId) -> bool,
    ) -> BTreeMap<PlaceId, (f32, Vec3)> {
        let mut lengths = BTreeMap::new();
        self.search(
            scene,
            here,
            (Risk::NoReturn, None),
            &knows,
            |there, cost, _| {
                if knows(there.place) || there.place == here.place {
                    let seconds = Duration::from_millis(cost.into()).as_secs_f32();
                    lengths.insert(there.place, (seconds * RUNS, there.at));
                }
                true
            },
        );
        lengths
    }

    /// Goes on from `here` to one place after another, the nearest first, through those that the
    /// player `knows`, while `goes_on` with where it comes to the place, its cost and the first
    /// move of the way. When it goes to stand somewhere, the run there over the last floor counts,
    /// so that it leaves a doorway on the far side when the floor on both sides is one place
    /// (NAV-4.2).
    fn search(
        &self,
        scene: &Scene<'_>,
        here: Position,
        (risk, stands): (Risk, Option<(PlaceId, Vec3)>),
        knows: impl Fn(PlaceId) -> bool,
        mut goes_on: impl FnMut(Position, u32, Option<MoveId>) -> bool,
    ) {
        let now = scene.world.time();
        let moved_away = scene.moved_away();
        let mut done = BTreeSet::new();
        // Each place still to go on from, with the last move of the way there and the first.
        let mut left = BinaryHeap::from([(Reverse(0_u32), here.place, None::<MoveId>, None)]);
        while let Some((Reverse(cost), place, last, first)) = left.pop() {
            if !done.insert(place) {
                continue;
            }
            let last = last.and_then(|way| self.moves.get(way));
            let at = last.map_or(here.at, |mv| match mv.lands {
                Lands::AtEnd => mv.end,
                Lands::Elsewhere => scene.middle_of(place).unwrap_or(mv.end),
            });
            if !goes_on(Position { place, at }, cost, first) {
                return;
            }
            if !knows(place) && place != here.place {
                continue;
            }
            for way in self.moves.from(place) {
                let Some(mv) = self.moves.get(way) else {
                    continue;
                };
                if done.contains(&mv.to) || self.failed.keep_out(way, now) {
                    continue;
                }
                let is_there = mv.travel == Travel::Ride
                    || mv.lands == Lands::Elsewhere
                    || scene.is_there(mv.to);
                if !is_there && !scene.may_come(mv.to) {
                    continue;
                }
                let hurts = match (scene.harm(place), scene.harm(mv.to)) {
                    (Harm::None | Harm::Hurts, Harm::Kills) if risk < Risk::Lava => continue,
                    (Harm::None, Harm::Hurts) => SLIME_COST,
                    _ => 0,
                };
                let waits = if is_there { 0 } else { RIDE_COST };
                let traps = match self.is_one_way(place, mv.to) {
                    true if risk == Risk::Return => continue,
                    true => TRAP_COST,
                    false => 0,
                };
                let run = Move {
                    start: at,
                    end: mv.start,
                    travel: Travel::Walk,
                    ..*mv
                };
                let is_blocked = moved_away
                    .iter()
                    .any(|&bounds| run.is_through(bounds) || mv.is_through(bounds));
                let goes_round = if is_blocked { ROUND_COST } else { 0 };
                let runs_on = stands
                    .filter(|&(place, _)| place == mv.to)
                    .map_or(0, |(_, to)| running((to - mv.end).with_z(0.0).length()));
                let cost = cost
                    .saturating_add(runs_on)
                    .saturating_add(running((mv.start - at).with_z(0.0).length()))
                    .saturating_add(mv.cost())
                    .saturating_add(waits)
                    .saturating_add(goes_round)
                    .saturating_add(self.failed.puts_off(way, mv.to))
                    .saturating_add(hurts)
                    .saturating_add(traps);
                left.push((Reverse(cost), mv.to, Some(way), first.or(Some(way))));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![expect(
        clippy::unwrap_used,
        reason = "test code: a failed unwrap is a failed test"
    )]

    use super::*;

    /// A walk from one place to the next.
    fn walk() -> Move {
        Move {
            from: PlaceId::numbered(1).unwrap(),
            to: PlaceId::numbered(2).unwrap(),
            travel: Travel::Walk,
            start: Vec3::ZERO,
            end: Vec3::ZERO,
            edge: 0.0,
            lands: Lands::AtEnd,
        }
    }

    // spec NAV-4.8: a move made more than four times, each within six seconds of the last, has
    // failed
    #[test]
    fn a_move_made_over_and_over_has_failed() {
        for (apart, is_out) in [(5.0, true), (7.0, false)] {
            let mut journey = Journey::new(Arc::from([walk()]));
            let mut now = 1.0;
            for times in 1..=5 {
                now += apart;
                journey.makes(MoveId::numbered(0), now, Vec3::ZERO);
                // To come there each time does not undo it.
                journey.last_made = Some(MoveId::numbered(0));
                journey.has_come(Some(walk().to), Vec3::ZERO, now + 0.5);
                assert_eq!(
                    journey.failed.keep_out(MoveId::numbered(0), now),
                    is_out && times == 5
                );
            }
        }
    }

    // spec NAV-4.8: a move that leaves the player elsewhere than it goes to three times in a row
    // has failed, however long it is between them; one that the player comes to the end of begins
    // anew
    #[test]
    fn a_move_that_leaves_the_player_elsewhere_has_failed() {
        let mv = walk();
        let mut journey = Journey::new(Arc::from([mv]));
        let mut now = 1.0;
        for (comes_to, is_out) in [
            (1, false),
            (1, false),
            (2, false),
            (1, false),
            (1, false),
            (1, true),
        ] {
            now += 100.0;
            journey.last_made = Some(MoveId::numbered(0));
            journey.has_come(PlaceId::numbered(comes_to), Vec3::ZERO, now);
            assert_eq!(
                journey.failed.keep_out(MoveId::numbered(0), now),
                is_out,
                "{now}"
            );
        }
    }
}
