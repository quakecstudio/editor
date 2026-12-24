// SPDX-License-Identifier: GPL-3.0-or-later

//! The way from one floor to another (NAV-4). A route is planned over moves that no one has tried, and
//! each is tried from where the player is, in a copy of the game as it is then, just before it is made.
//! So what a door or a lift does at that moment is in the trial, and nothing is tried that no one goes
//! to make. Quake III keeps a player off a move that failed it for a while (`BotAddToAvoidReach`).
//!
//! Implements NAV-4.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};
use std::sync::Arc;
use std::time::Duration;

use qc_progs::Progs;
use qc_vm::convert::float_to_int;
use qs_sim::{ClientId, EdictNumber, QcValue, STEP_HEIGHT, UserCmd, World};
use qs_units::{Bounds, Vec3};

use crate::areas::{Areas, PlaceId};
use crate::making::{Floats, Making, Mover, RUN, Trial, Trying};
use crate::movers::{AT_REST, Rests, Scene};
use crate::moves::{Lands, Move, Travel};
use crate::round::Round;
use crate::water::Harm;

/// How long, in seconds, a move that failed is kept out of a route, doubled each time it fails again
/// (NAV-4.3). Quake III's `AVOIDREACH_TIME` is 6.
const KEPT_OUT: f64 = 6.0;
/// How many times a move fails before it is given up. Quake III avoids one from its fifth try in a row on
/// (`AVOIDREACH_TRIES`).
const TRIES: u32 = 3;
/// How many times in a row, each within [`KEPT_OUT`] of the last, a player makes a move before that counts
/// as a failure: it goes to and fro. Quake III's `AVOIDREACH_TRIES`.
const IN_A_ROW: u32 = 4;
/// The most frames of trials in a frame of the player's: past them it stands, and goes on with the trial in
/// its next (NAV-4.4).
const FRAMES_TRIED: u8 = 24;
/// How much longer than its trial a move may take before it has failed.
const LONGER: f64 = 1.0;
/// How long a player runs over a floor and comes no nearer before the run has failed, in seconds, and how
/// much nearer counts. One that it has not gone on with for `LEFT_OFF` seconds it has left off.
const HELD_OFF: f64 = 2.0;
const LEFT_OFF: f64 = 0.2;
const NEARER: f32 = 8.0;
/// How far round the point where such a run was stopped by nothing that is known it is taken to be stopped
/// again.
const AROUND: Vec3 = Vec3::splat(32.0);
/// How near the place it goes to a player is there, across.
const THERE: f32 = 24.0;
/// How far a player at no place looks for one, and the most points that it tries in turn.
const BACK: f32 = 256.0;
const WAYS_BACK: usize = 64;
/// The speed a move's length is turned into a time by.
const RUNS: f32 = 320.0;
/// What a move is taken to cost, in milliseconds besides its length, by how likely it is to fail.
const STEP_COST: u32 = 20;
const JUMP_COST: u32 = 300;
const LEAP_COST: u32 = 900;
/// The same for a ride, and for a thing that is to come first.
const RIDE_COST: u32 = 3000;
/// The same for each move to a place that has failed since the player was there.
const FAILED_COST: u32 = 3000;
/// The same for going into slime, so much that a player does it when it has nowhere else to go.
const SLIME_COST: u32 = 60_000;
/// The same for going where the player knows no way back from, as down into a pit (NAV-4.12).
const TRAP_COST: u32 = 60_000;
/// How long the thing that carries a player is stuck before the player gets off it, and before that has no
/// way on from there, in seconds (NAV-5.9).
const GETS_OFF_STUCK: f64 = 2.0;
const GIVES_UP_STUCK: f64 = 20.0;
/// How often, in seconds, a player looks about, and where the things that move are.
pub(crate) const LOOKS: f64 = 0.1;
/// Milliseconds in a second.
const MILLIS: f32 = 1000.0;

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

/// A move that failed a player.
#[derive(Clone, Debug)]
struct Failed {
    /// Where the move goes to.
    to: PlaceId,
    /// Until when it is kept out of a route.
    until: f64,
    times: u32,
    /// When it failed last.
    last: f64,
    /// Where the player was stopped the last time, and the things that did it, by their edicts.
    at: Vec3,
    by: Vec<(usize, Bar)>,
}

impl Failed {
    /// Whether `thing` kept the player from making the move the last time.
    fn is_by(&self, thing: usize) -> bool {
        self.by.iter().any(|&(by, _)| by == thing)
    }
}

/// How a thing kept a player from making a move (NAV-6.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Bar {
    /// It was in the way.
    InTheWay,
    /// It was not there to go on to, at the place on it that the move goes to.
    Away(PlaceId),
}

/// The moves that a player goes by: those of the level, which all its players have, and then those that this
/// one has found.
#[derive(Clone, Debug)]
struct Moves {
    /// In the order of the places that they start from.
    level: Arc<[Move]>,
    found: Vec<Move>,
    /// The found ones from each place, by their numbers among all.
    from: BTreeMap<PlaceId, Vec<usize>>,
}

impl Moves {
    fn len(&self) -> usize {
        self.level.len().saturating_add(self.found.len())
    }

    /// The move numbered `way`.
    fn get(&self, way: usize) -> Option<&Move> {
        match way.checked_sub(self.level.len()) {
            Some(way) => self.found.get(way),
            None => self.level.get(way),
        }
    }

    /// All of them, each with its number.
    fn numbered(&self) -> impl Iterator<Item = (usize, &Move)> {
        self.level.iter().chain(&self.found).enumerate()
    }

    /// The places that lead to `to`, by any of the moves.
    fn leading_to(&self, to: PlaceId) -> BTreeSet<PlaceId> {
        let mut before: BTreeMap<PlaceId, Vec<PlaceId>> = BTreeMap::new();
        for (_, made) in self.numbered() {
            before.entry(made.to).or_default().push(made.from);
        }
        let mut found = BTreeSet::from([to]);
        let mut left = vec![to];
        while let Some(place) = left.pop() {
            for &from in before.get(&place).into_iter().flatten() {
                if found.insert(from) {
                    left.push(from);
                }
            }
        }
        found
    }

    /// The numbers of the moves from `place`.
    fn from(&self, place: PlaceId) -> impl Iterator<Item = usize> {
        let first = self.level.partition_point(|made| made.from < place);
        let end = self.level.partition_point(|made| made.from <= place);
        let found = self.from.get(&place).into_iter().flatten().copied();
        (first..end).chain(found)
    }

    fn add(&mut self, made: Move) {
        let way = self.len();
        self.from.entry(made.from).or_default().push(way);
        self.found.push(made);
    }
}

/// Where a thing stopped a player, and when.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stop {
    pub(crate) at: Vec3,
    pub(crate) when: f64,
    pub(crate) bar: Bar,
}

/// The moves that have failed a player, by their places among those it goes by.
#[derive(Clone, Debug, Default)]
struct Failures {
    moves: BTreeMap<usize, Failed>,
    /// How often moves to each place have failed since the player came to it last (NAV-4.9).
    to: BTreeMap<PlaceId, u32>,
}

impl Failures {
    /// The move `way` among `moves` has failed at `now`: the player was stopped at `at`, in `scene`. The
    /// others through what stands across it have failed with it (NAV-4.10).
    fn stop(&mut self, moves: &Moves, scene: &Scene<'_>, (way, at): (usize, Vec3), now: f64) {
        let Some(made) = moves.get(way) else {
            return;
        };
        let by = scene.bars(at, made.to);
        for &(thing, bar) in &by {
            let across = (bar == Bar::InTheWay)
                .then(|| scene.stands(EdictNumber::new(thing)))
                .flatten()
                .filter(|&bounds| made.is_through(bounds));
            let Some(bounds) = across else {
                continue;
            };
            for (other, through) in moves.numbered() {
                if other != way && through.is_through(bounds) {
                    self.keep((other, through.to), now, at, vec![(thing, bar)]);
                }
            }
        }
        self.add((way, made.to), now, at, by);
    }

    /// The move `way` to `to` has failed: it is kept out of routes, and the place put off (NAV-4.9).
    fn add(&mut self, (way, to): (usize, PlaceId), now: f64, at: Vec3, by: Vec<(usize, Bar)>) {
        let times = self.to.entry(to).or_insert(0);
        *times = times.saturating_add(1);
        self.keep((way, to), now, at, by);
    }

    /// Keeps the move `way`, in which the things `by` stopped the player at `at`, out of routes for a while
    /// from `now`, or gives it up (NAV-4.3). `to` is where it goes to.
    fn keep(&mut self, (way, to): (usize, PlaceId), now: f64, at: Vec3, by: Vec<(usize, Bar)>) {
        let failed = self.moves.entry(way).or_insert(Failed {
            to,
            until: now,
            times: 0,
            last: now,
            at,
            by: Vec::new(),
        });
        failed.at = at;
        failed.by = by;
        failed.last = now;
        failed.until = if failed.times.saturating_add(1) < TRIES {
            now + KEPT_OUT * f64::from(failed.times).exp2()
        } else {
            f64::INFINITY
        };
        failed.times = failed.times.saturating_add(1);
    }

    /// Has the moves that were given up in routes again; false when there is none.
    fn take_up(&mut self) -> bool {
        self.to.clear();
        let known = self.moves.len();
        self.moves.retain(|_, failed| failed.until.is_finite());
        self.moves.len() < known
    }

    /// Whether it means to make a move again that is kept out of routes at `now`.
    fn is_waited_for(&self, now: f64) -> bool {
        let mut until = self.moves.values().map(|failed| failed.until);
        until.any(|until| until > now && until.is_finite())
    }

    /// Has the moves that `thing` stopped before `opened`, and that are not given up, in routes again.
    fn lets_by(&mut self, thing: usize, opened: f64) {
        for failed in self.moves.values_mut() {
            if failed.until.is_finite() && failed.last < opened && failed.is_by(thing) {
                failed.until = failed.until.min(opened);
                self.to.remove(&failed.to);
            }
        }
    }

    /// Has all the moves that `thing` stopped in routes again.
    fn may_pass(&mut self, thing: usize) {
        for (_, failed) in self.moves.extract_if(.., |_, failed| failed.is_by(thing)) {
            self.to.remove(&failed.to);
        }
    }

    /// The things that stopped the player in the moves that are kept out at `now` but not given up, by
    /// their edicts, with the last time that each did.
    fn stopped_by(&self, now: f64) -> BTreeMap<usize, Stop> {
        let failed = self.moves.values();
        let mut stops: Vec<(usize, Stop)> = failed
            .filter(|failed| failed.until > now && failed.until.is_finite())
            .flat_map(|failed| {
                failed.by.iter().map(|&(thing, bar)| {
                    let stop = Stop {
                        at: failed.at,
                        when: failed.last,
                        bar,
                    };
                    (thing, stop)
                })
            })
            .collect();
        // The latest of each comes last, and is the one kept.
        stops.sort_by(|a, b| a.1.when.total_cmp(&b.1.when));
        stops.into_iter().collect()
    }

    /// What the failed moves to `place` add to the cost of one there, in milliseconds (NAV-4.9).
    fn puts_off(&self, place: PlaceId) -> u32 {
        self.to
            .get(&place)
            .map_or(0, |&times| times.saturating_mul(FAILED_COST))
    }

    /// Whether the move `way` is kept out of routes at `now`.
    fn keep_out(&self, way: usize, now: f64) -> bool {
        self.moves
            .get(&way)
            .is_some_and(|failed| failed.until > now)
    }
}

/// How often in a row a move was made, and when last.
#[derive(Clone, Copy, Debug)]
struct Made {
    times: u32,
    last: f64,
}

/// A run over the floor that the player is on.
#[derive(Clone, Copy, Debug)]
struct Over {
    to: Vec3,
    /// How near to there it has come, and since when it has come no nearer.
    nearest: f32,
    since: f64,
    /// When it went on with it last.
    last: f64,
    /// Where a thing stopped it last.
    stopped: Vec3,
}

/// A move being made, and when it has taken too long.
#[derive(Clone, Copy, Debug)]
struct Under {
    /// The move's place among those the player goes by, `None` for one back to a place (NAV-4.6).
    way: Option<usize>,
    making: Making,
    until: f64,
}

/// The level that a player is in, as the game has it at one moment.
#[derive(Clone, Copy)]
pub struct Level<'a> {
    /// The areas it is cut into.
    pub areas: &'a Areas,
    /// The game that runs it.
    pub world: &'a World,
    /// The game's progs.
    pub progs: &'a Progs<'a>,
    /// The player's slot.
    pub id: ClientId,
}

impl<'a> Level<'a> {
    /// The player, `None` when its slot has none.
    #[must_use]
    pub fn player(&self) -> Option<Mover> {
        Mover::of(self.world, self.progs, self.id)
    }

    /// The game with what a player knows of its things.
    pub(crate) fn scene(self, rests: &'a Rests) -> Scene<'a> {
        Scene {
            areas: self.areas,
            rests,
            world: self.world,
            progs: self.progs,
        }
    }

    /// The bits of the `items` of edict `n`.
    pub(crate) fn items_of(&self, n: usize) -> u32 {
        match self.world.edict_field(self.progs, n, "items") {
            Some(QcValue::Float(items)) => float_to_int(items).cast_unsigned(),
            Some(_) | None => 0,
        }
    }
}

/// The start of a route: the first of its moves, by its place among those the player goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Route {
    first: usize,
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
pub(crate) struct Stand {
    pub(crate) place: PlaceId,
    pub(crate) at: Vec3,
}

/// What a player found out of where a move leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Finding {
    /// To a place that it did not know this way to.
    Way,
    Nothing,
    /// To where the player knew it to lead.
    Known,
    /// Out of the level, and the player means to leave it.
    LevelEnd,
}

/// What a player goes into on its way (NAV-4.7, NAV-4.12), each with all before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Dares {
    /// Only places that it can come back from.
    Return,
    /// Places that it knows no way back from, as the bottom of a pit, when no other is left.
    NoReturn,
    /// Lava.
    Lava,
}

/// The places that a player can come back to one from, by the moves that it knew then (NAV-4.12).
#[derive(Clone, Debug)]
struct Returns {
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

/// One player's way round a level (NAV-4): the moves of the level, those that have failed the player
/// lately, and the one it is making.
#[derive(Clone)]
pub struct Journey {
    moves: Moves,
    failed: Failures,
    returns: Option<Returns>,
    /// Where the player goes to stand, and the place of that.
    stands: Option<(PlaceId, Vec3)>,
    /// The moves that it has made lately, and the one that it made last, until it plans the next.
    lately: BTreeMap<usize, Made>,
    /// How often each move that it made has left it elsewhere than the move goes to, since it last came
    /// there by that move.
    strayed: BTreeMap<usize, u32>,
    made: Option<usize>,
    under: Option<Under>,
    /// The game as the trial of the move being made left it, from which the next is planned.
    ahead: Option<Box<World>>,
    /// The trial of the move that it makes next, by that move's place in `moves` as [`Under`] has it.
    trying: Option<(Option<usize>, Box<Trying>)>,
    /// How many ways back to a place have failed since the player was last at one.
    lost: usize,
    /// Whether a thing carries the player, and how many times one has set off with it since the player last
    /// made a move.
    is_carried: bool,
    carried: u8,
    /// Where the thing that carries the player was when it moved last, and when that was.
    carrier: Option<(Vec3, f64)>,
    /// What it does in the air with no move under way.
    floats: Floats,
    level_end: LevelEnd,
    /// How it runs over the floor that it is on, and where to.
    round: Round,
    over: Option<Over>,
    /// How many frames of trials it has left this frame.
    left: u8,
    /// The things that move, as the player has seen them, and when it looks again.
    rests: Rests,
    looks: f64,
}

impl Journey {
    /// A journey in a level that has `moves`, in the order of the places that they start from, as
    /// [`Areas::moves`] gives them.
    #[must_use]
    pub fn new(moves: Arc<[Move]>) -> Self {
        Self {
            moves: Moves {
                level: moves,
                found: Vec::new(),
                from: BTreeMap::new(),
            },
            failed: Failures::default(),
            returns: None,
            stands: None,
            lately: BTreeMap::new(),
            strayed: BTreeMap::new(),
            made: None,
            under: None,
            ahead: None,
            trying: None,
            lost: 0,
            is_carried: false,
            carried: 0,
            carrier: None,
            floats: Floats::NEW,
            level_end: LevelEnd::KeptOut,
            round: Round::NEW,
            over: None,
            left: 0,
            rests: Rests::default(),
            looks: 0.0,
        }
    }

    /// The player has died, and is about to be somewhere else: it leaves off what it was doing.
    pub(crate) fn dies(&mut self) {
        self.under = None;
        self.made = None;
        self.ahead = None;
        self.trying = None;
        self.lost = 0;
        self.is_carried = false;
        self.carried = 0;
        self.floats = Floats::NEW;
        self.round = Round::NEW;
    }

    /// Has the moves that it gave up in its routes again (NAV-4.3); false when it gave none up.
    pub(crate) fn takes_up(&mut self) -> bool {
        self.failed.take_up()
    }

    /// Whether a move that is kept out of its routes at `now` comes back into them by itself (NAV-4.3).
    pub(crate) fn waits_for_a_way(&self, now: f64) -> bool {
        self.failed.is_waited_for(now)
    }

    /// The things that stopped the player in the moves that it means to make again, by their edicts, with
    /// the last time that each did (NAV-6.13).
    pub(crate) fn stopped_by(&self, now: f64) -> BTreeMap<usize, Stop> {
        self.failed.stopped_by(now)
    }

    /// Has the moves that `thing` stopped in its routes again, as the player has opened it at `opened`.
    pub(crate) fn lets_by(&mut self, thing: usize, opened: f64) {
        self.failed.lets_by(thing, opened);
    }

    /// Has all the moves that `thing` stopped in its routes again, given up or not, as the player has found
    /// out that it moves.
    pub(crate) fn may_pass(&mut self, thing: usize) {
        self.failed.may_pass(thing);
    }

    /// Adds `moves` to those it goes by.
    fn learn(&mut self, moves: Vec<Move>) {
        for made in moves {
            self.moves.add(made);
        }
    }

    /// What the player of `level` does this frame to come to `to`, a place on one of its floors (NAV-4.1).
    pub fn step(&mut self, level: Level<'_>, to: Vec3) -> Step {
        let Some(me) = level.player() else {
            return Step::NoWay;
        };
        self.look(&level, &me);
        let scene = level.scene(&self.rests);
        let goal = scene.place_at(to);
        let is_there = goal.is_some() && scene.place_at(me.at) == goal;
        if self.under.is_none() && is_there {
            return self.over_floor(&level, &me, to);
        }
        let choose = |journey: &Self, scene: &Scene<'_>, here: Stand| {
            if Some(here.place) == goal {
                return Choice::Here;
            }
            let is_goal = |there: Stand| Some(there.place) == goal;
            Choice::of(journey.route(scene, here, Dares::NoReturn, is_goal, |_| true))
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
    pub(crate) fn look(&mut self, level: &Level<'_>, me: &Mover) {
        self.left = FRAMES_TRIED;
        if level.world.time() >= self.looks {
            // It looks again in the next frame while it finds something.
            match self
                .rests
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

    /// Has the player look where the things that move are at its next step, and not when it is time to.
    pub(crate) const fn looks_now(&mut self) {
        self.looks = 0.0;
    }

    /// The things that move, as the player has seen them.
    pub(crate) const fn rests(&self) -> &Rests {
        &self.rests
    }

    /// The command of a player that makes the moves that `choose` gives from each place it comes to, `None`
    /// when that gives it none from where it is (NAV-4.1). While it makes one it tries the next, from
    /// the game as the trial of the one left it (NAV-4.4).
    pub(crate) fn advance(
        &mut self,
        level: &Level<'_>,
        me: &Mover,
        choose: &dyn Fn(&Self, &Scene<'_>, Stand) -> Choice,
    ) -> Option<UserCmd> {
        if let Some(command) = self.makes_on(level, me) {
            self.carried = 0;
            self.floats = Floats::NEW;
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
        // What it tried while it made the last move it makes at once, though what it is on sets off.
        let goes_on = |(_, trying): &(Option<usize>, Box<Trying>)| {
            matches!(trying.came_to, Some(Trial::Made(_))) && trying.holds_for(me)
        };
        if me.carried_by.is_some()
            && self.trying.as_ref().is_some_and(goes_on)
            && let Some(command) = self.sets_out(level, me)
        {
            return Some(command);
        }
        let gets_off = self.carried > 1 || stuck > GETS_OFF_STUCK;
        if let Some(edict) = me.carried_by.filter(|_| gets_off) {
            return Some(self.gets_off(level, me, EdictNumber::new(edict), choose));
        }
        // It plans from where it lands, or where it is taken. What it was trying in water goes on: by a wall
        // the game throws it up there and it falls back, again and again.
        if me.carried_by.is_some() || me.is_in_the_air() {
            self.trying.take_if(|(_, trying)| !trying.began_in_water());
            self.goes_on_trying(level);
            self.notes_failure(level);
            return Some(self.comes_down(me, level.world.time()));
        }
        // At the top of its way up it hardly moves, and is in the air still.
        if me.on_ground || me.swims {
            self.floats = Floats::NEW;
        }
        self.trying.take_if(|(_, trying)| !trying.holds_for(me));
        if me.has_stopped() {
            let place = level.scene(&self.rests).place_at(me.at);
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

    /// The command of a player in the air, or on a thing that moves. One that has been in the air for longer
    /// than a fall takes is held up there, as by a wind: it steers one way after another (NAV-4.11).
    fn comes_down(&mut self, me: &Mover, now: f64) -> UserCmd {
        if me.carried_by.is_some() {
            self.floats = Floats::NEW;
            return me.holds_on();
        }
        self.floats.steers(now).unwrap_or_else(|| me.holds_on())
    }

    /// How long the thing that carries the player has not moved by `now`, in seconds, as something is in
    /// its way (NAV-5.9). 0 when none carries it.
    fn stuck_for(&mut self, me: &Mover, now: f64) -> f64 {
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

    /// The player is at rest at `place` after a move, or goes on from there: the move has not failed it
    /// when that is where it goes to, and the player has not slid on (NAV-4.8).
    fn has_come(&mut self, place: Option<PlaceId>, at: Vec3, now: f64) {
        let Some(way) = self.made.take() else {
            return;
        };
        if self.moves.get(way).map(|made| made.to) == place {
            self.failed.moves.remove(&way);
            self.strayed.remove(&way);
            return;
        }
        let times = self.strayed.entry(way).or_insert(0);
        *times = times.saturating_add(1);
        if *times >= TRIES
            && let Some(made) = self.moves.get(way)
        {
            self.failed.add((way, made.to), now, at, Vec::new());
        }
    }

    /// Notes that the player makes the move `way` from `now`, which has failed when the player goes to and
    /// fro by it (NAV-4.8).
    fn makes(&mut self, way: usize, now: f64, at: Vec3) {
        self.lately.retain(|_, made| now - made.last < KEPT_OUT);
        let made = self.lately.entry(way).or_insert(Made {
            times: 0,
            last: now,
        });
        made.times = made.times.saturating_add(1);
        made.last = now;
        if made.times > IN_A_ROW {
            self.lately.remove(&way);
            if let Some(made) = self.moves.get(way) {
                self.failed.add((way, made.to), now, at, Vec::new());
            }
        }
    }

    /// The command of a player that the thing `edict` carries, and has set off with again before the player
    /// could leave it: it tries the moves off the thing from where that is now, and makes the first that
    /// can be made and has a way on (NAV-5.8).
    fn gets_off(
        &mut self,
        level: &Level<'_>,
        me: &Mover,
        edict: EdictNumber,
        choose: &dyn Fn(&Self, &Scene<'_>, Stand) -> Choice,
    ) -> UserCmd {
        self.trying
            .take_if(|(way, trying)| way.is_some() || !trying.holds_for(me));
        if self.trying.is_none() {
            let scene = level.scene(&self.rests);
            let mut ways = scene.ways_off(edict, &me.motion);
            ways.retain(|made| {
                let there = Stand {
                    place: made.to,
                    at: made.end,
                };
                choose(self, &scene, there) != Choice::Nowhere
            });
            let way = self.lost.checked_rem(ways.len());
            self.trying = way
                .and_then(|way| ways.get(way).copied())
                .and_then(|made| {
                    Trying::new(
                        Making::new(made),
                        &scene,
                        level.world.copy_to_try(),
                        level.id,
                    )
                })
                .map(|trying| (None, Box::new(trying)));
        }
        self.goes_on_trying(level);
        self.notes_failure(level);
        self.sets_out(level, me).unwrap_or_else(|| me.holds_on())
    }

    /// The command of a player that no route leads on for from where it is but through lava: it goes that
    /// way (NAV-4.7). `None` when another does, or none does.
    pub(crate) fn breaks_out(&mut self, level: &Level<'_>, me: &Mover) -> Option<UserCmd> {
        let choose = |journey: &Self, scene: &Scene<'_>, here: Stand| {
            let to_dry = |place| place != here.place && scene.harm(place) != Harm::Kills;
            let to_any = |place| place != here.place;
            let route = |dares, is_goal: &dyn Fn(PlaceId) -> bool| {
                let mut found = None;
                journey.search(
                    scene,
                    here,
                    (dares, None),
                    |_| true,
                    |there, _, first| {
                        found = first.filter(|_| is_goal(there.place));
                        found.is_none()
                    },
                );
                found.map(|first| Route { first })
            };
            // It has tried the ways back to a place already.
            if route(Dares::NoReturn, &to_any).is_some() {
                return Choice::Here;
            }
            let route = route(Dares::Lava, &to_dry).or_else(|| route(Dares::Lava, &to_any));
            route.map_or(Choice::Here, Choice::Go)
        };
        self.advance(level, me, &choose)
    }

    /// The command that goes on with the move being made, `None` when there is none, or it is made or has
    /// failed.
    fn makes_on(&mut self, level: &Level<'_>, me: &Mover) -> Option<UserCmd> {
        let now = level.world.time();
        let under = self.under.as_mut()?;
        let scene = level.scene(&self.rests);
        if under.making.is_made(&scene, me) {
            self.made = under.way;
            self.failed.to.remove(&under.making.made().to);
        } else if now > under.until {
            match under.way {
                Some(way) => self.failed.stop(&self.moves, &scene, (way, me.at), now),
                None => self.lost = self.lost.saturating_add(1),
            }
        } else {
            return Some(under.making.command(&scene, me));
        }
        self.under = None;
        self.ahead = None;
        None
    }

    /// Tries the moves that `choose` gives from the player's place in `level` until one can be made or
    /// this frame's share is used up; false when `choose` gives none.
    fn tries(
        &mut self,
        level: &Level<'_>,
        choose: &dyn Fn(&Self, &Scene<'_>, Stand) -> Choice,
    ) -> bool {
        loop {
            if self.trying.is_none() {
                let scene = level.scene(&self.rests);
                let Some(me) = Mover::of(level.world, level.progs, level.id) else {
                    return false;
                };
                let place = scene.place_at(me.at);
                if let Some(here) = place
                    && !self.knows_returns_to(here)
                {
                    self.returns = Some(Returns {
                        to: here,
                        moves: self.moves.len(),
                        from: self.moves.leading_to(here),
                    });
                }
                let choice = place.map(|place| choose(self, &scene, Stand { place, at: me.at }));
                let is_cut_off =
                    || place.is_some_and(|here| self.moves.from(here).next().is_none());
                let (way, making) = match choice {
                    Some(Choice::Go(Route { first: way })) => {
                        self.lost = 0;
                        let made = self.moves.get(way).copied();
                        let stand = |made: &Move| {
                            let goal = self.stands.filter(|(place, _)| *place == made.to);
                            goal.map(|(_, at)| at)
                        };
                        let making =
                            made.map(|made| Making::from_floor(made).to_stand_at(stand(&made)));
                        (Some(way), making)
                    }
                    Some(Choice::Nowhere) if is_cut_off() => {
                        let back = scene.way_back(me.at, place, self.lost);
                        (None, back.map(Making::new))
                    }
                    Some(Choice::Here | Choice::Nowhere) => {
                        self.lost = 0;
                        return false;
                    }
                    None => {
                        let back = scene.way_back(me.at, None, self.lost);
                        (None, back.map(Making::new))
                    }
                };
                self.trying = making
                    .and_then(|making| {
                        Trying::new(making, &scene, level.world.copy_to_try(), level.id)
                    })
                    .map(|trying| (way, Box::new(trying)));
            }
            if self.trying.is_none() {
                self.lost = 0;
                return false;
            }
            self.goes_on_trying(level);
            self.notes_failure(level);
            if self.trying.is_some() {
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

    /// Notes that the trial under way has failed, when it has, and what it found (NAV-4.3, NAV-4.5).
    fn notes_failure(&mut self, level: &Level<'_>) {
        let level_end = self.level_end;
        let failed = self.trying.take_if(|(_, trying)| match trying.came_to {
            Some(Trial::LevelEnd) => level_end == LevelEnd::KeptOut,
            Some(Trial::Missed(_) | Trial::Untried) => true,
            Some(Trial::Made(_)) | None => false,
        });
        let Some((way, trying)) = failed else {
            return;
        };
        let Some(way) = way else {
            self.lost = self.lost.saturating_add(1);
            return;
        };
        let after = Level {
            world: trying.world(),
            ..*level
        };
        let at = trying.at();
        let scene = after.scene(&self.rests);
        self.failed
            .stop(&self.moves, &scene, (way, at), level.world.time());
        self.finds(level, way, &trying);
    }

    /// Goes on with the trial under way until it is over or this frame's share is used up.
    fn goes_on_trying(&mut self, level: &Level<'_>) {
        let scene = level.scene(&self.rests);
        let Some((_, trying)) = &mut self.trying else {
            return;
        };
        while trying.came_to.is_none() && self.left > 0 {
            self.left = self.left.saturating_sub(1);
            trying.goes_on(&scene);
        }
    }

    /// Begins to try `made`, a move from the player's place that leads no one knows where, to find out
    /// (NAV-4.5).
    pub(crate) fn finds_out(&mut self, level: &Level<'_>, made: Move) {
        let way = self.moves.len();
        self.learn(vec![made]);
        let making = Making::from_floor(made);
        let scene = level.scene(&self.rests);
        self.trying = Trying::new(making, &scene, level.world.copy_to_try(), level.id)
            .map(|trying| (Some(way), Box::new(trying)));
    }

    /// Goes where `entered` was found to lead, by the move that the player learnt then (NAV-6.7); false
    /// when it has not found that out from there.
    pub(crate) fn enters(&mut self, level: &Level<'_>, entered: &Move) -> bool {
        let mut ways = self.moves.from(entered.from);
        let known = ways.find_map(|way| {
            let made = *self.moves.get(way)?;
            let is_it = made.lands == Lands::Elsewhere && made.to != made.from;
            (is_it && made.end == entered.end).then_some((way, made))
        });
        let scene = level.scene(&self.rests);
        self.trying = known.and_then(|(way, made)| {
            Trying::new(
                Making::from_floor(made),
                &scene,
                level.world.copy_to_try(),
                level.id,
            )
            .map(|trying| (Some(way), Box::new(trying)))
        });
        self.trying.is_some()
    }

    /// Goes on finding out where that move leads: `None` until it is over, and then whether it leads to
    /// another place.
    pub(crate) fn found_out(&mut self, level: &Level<'_>) -> Option<Finding> {
        self.goes_on_trying(level);
        if self
            .trying
            .as_ref()
            .is_some_and(|(_, trying)| trying.came_to.is_none())
        {
            return None;
        }
        let found = self.trying.as_ref().and_then(|(_, trying)| {
            let made = trying.making.made();
            match trying.came_to? {
                Trial::LevelEnd if self.level_end == LevelEnd::Taken => Some(Finding::LevelEnd),
                Trial::Made(_) if made.to != made.from => Some(Finding::Known),
                Trial::LevelEnd | Trial::Made(_) | Trial::Missed(_) | Trial::Untried => None,
            }
        });
        // The trial stays, for the player to set out by.
        if found.is_some() {
            return found;
        }
        let known = self.moves.len();
        if let Some((Some(way), trying)) = self.trying.take() {
            self.finds(level, way, &trying);
        }
        Some(if self.moves.len() > known {
            Finding::Way
        } else {
            Finding::Nothing
        })
    }

    /// Learns where the move `way` leads when its trial ended in another place than it was to: up on a lift
    /// that the player did not know, or past a teleporter (NAV-4.5).
    fn finds(&mut self, level: &Level<'_>, way: usize, trying: &Trying) {
        let Some((&made, ended)) = self.moves.get(way).zip(trying.ended()) else {
            return;
        };
        let after = Level {
            world: trying.world(),
            ..*level
        };
        while let Some(moves) =
            self.rests
                .look(after.areas, after.world, after.progs, &ended.motion)
        {
            self.learn(moves);
        }
        let Some(to) = after.scene(&self.rests).place_at(ended.at) else {
            return;
        };
        let ways = self.moves.from(made.from);
        let is_known = ways
            .filter_map(|way| self.moves.get(way))
            .any(|known| known.to == to && known.lands == Lands::Elsewhere);
        if to != made.from && !is_known {
            self.learn(vec![Move {
                to,
                lands: Lands::Elsewhere,
                ..made
            }]);
        }
    }

    /// Begins to make the move whose trial said that it can be made; `None` while that is not over.
    fn sets_out(&mut self, level: &Level<'_>, me: &Mover) -> Option<UserCmd> {
        self.trying.as_ref()?.1.came_to?;
        let (way, trying) = self.trying.take()?;
        // One that is no move of the level's was tried from where the player was.
        let made = *trying.making.made();
        let mut making = if way.is_some() {
            Making::from_floor(made).to_stand_at(trying.making.stands_at())
        } else {
            Making::new(made)
        };
        let command = making.command(&level.scene(&self.rests), me);
        if let Some(way) = way {
            self.has_come(Some(made.from), me.at, level.world.time());
            self.makes(way, level.world.time(), me.at);
        }
        self.under = Some(Under {
            way,
            making,
            until: level.world.time() + trying.time() + LONGER,
        });
        self.ahead = Some(Box::new(trying.into_world()));
        Some(command)
    }

    /// Whether the player, on its way over the floor to `to`, has come no nearer for long, as a shut door
    /// stands across. The run is then a move that has failed it (NAV-4.13).
    fn is_held_off(&mut self, level: &Level<'_>, me: &Mover, to: Vec3) -> bool {
        let now = level.world.time();
        let away = (to - me.at).length();
        let scene = level.scene(&self.rests);
        // One that it left off to do something else begins anew.
        let goes_on = |over: &Over| over.to == to && now - over.last < LEFT_OFF;
        let mut over = self.over.filter(goes_on).unwrap_or(Over {
            to,
            last: now,
            nearest: f32::INFINITY,
            since: now,
            stopped: me.at,
        });
        over.last = now;
        if away < over.nearest - NEARER {
            over.nearest = away;
            over.since = now;
        }
        if !scene.stop(me.at).is_empty() {
            over.stopped = me.at;
        }
        let place = scene.place_at(me.at);
        if now - over.since < HELD_OFF {
            self.over = Some(over);
            return false;
        }
        self.over = None;
        let Some(place) = place else {
            return true;
        };
        let way = self.run_over(place, to).unwrap_or_else(|| {
            let way = self.moves.len();
            self.moves.add(Move {
                from: place,
                to: place,
                travel: Travel::Walk,
                start: me.at,
                end: to,
                edge: 0.0,
                lands: Lands::AtEnd,
            });
            way
        });
        let scene = level.scene(&self.rests);
        self.failed
            .stop(&self.moves, &scene, (way, over.stopped), now);
        true
    }

    /// The run over the floor `place` to `to` that has failed the player, by its number among the moves.
    fn run_over(&self, place: PlaceId, to: Vec3) -> Option<usize> {
        self.moves.from(place).find(|&way| {
            let made = self.moves.get(way);
            made.is_some_and(|made| made.to == place && made.end == to)
        })
    }

    /// Whether the run to `to` over the floor that a player at `here` is on has failed it and is kept out
    /// of its way now, as what stopped it then is between them (NAV-4.13).
    pub(crate) fn is_kept_from(&self, scene: &Scene<'_>, here: Stand, to: Vec3) -> bool {
        let Some(way) = self.run_over(here.place, to) else {
            return false;
        };
        let Some((made, failed)) = self.moves.get(way).zip(self.failed.moves.get(&way)) else {
            return false;
        };
        let run = Move {
            start: here.at,
            ..*made
        };
        // Where it was stopped by nothing that it knows of, that is there still.
        let around = Bounds::new(failed.at - AROUND, failed.at + AROUND);
        let mut stoppers = failed.by.iter();
        let is_across = if failed.by.is_empty() {
            run.is_through(around)
        } else {
            stoppers.any(|&(thing, _)| {
                let bounds = scene.bounds_of(EdictNumber::new(thing));
                bounds.is_some_and(|bounds| run.is_through(bounds))
            })
        };
        is_across && failed.until > scene.world.time()
    }

    /// Runs over the floor that the player and the place are both on.
    pub(crate) fn over_floor(&mut self, level: &Level<'_>, me: &Mover, to: Vec3) -> Step {
        let way = (to - me.at).with_z(0.0);
        // One that swims comes to its height too.
        let up = to.z() - me.at.z();
        let is_level = !me.swims || up.abs() <= STEP_HEIGHT;
        let is_over = way.length() < THERE;
        if is_over && is_level {
            self.over = None;
            return Step::Arrived;
        }
        if self.is_held_off(level, me, to) {
            return Step::NoWay;
        }
        // One that slides the other way, as after a jump, stops first, and so does one that would slide
        // over an edge.
        let scene = level.scene(&self.rests);
        let slides_off = me.on_ground && scene.is_over_an_edge(me.slides_to());
        if (me.velocity.dot(way) < 0.0 || slides_off) && !me.is_at_rest() {
            return Step::Go(me.stops(level.areas));
        }
        let is_let_by = || scene.moves_beside(me.at);
        let across = if is_over {
            UserCmd::default()
        } else {
            self.round.command(me, way, is_let_by)
        };
        let up = if is_level { 0.0 } else { RUN.copysign(up) };
        Step::Go(UserCmd { up, ..across })
    }

    /// The quickest route from `here` to a place that `is_goal`, `None` when there is none (NAV-4.2). It
    /// goes only through places that the player `knows`.
    pub(crate) fn route(
        &self,
        scene: &Scene<'_>,
        here: Stand,
        dares: Dares,
        is_goal: impl Fn(Stand) -> bool,
        knows: impl Fn(PlaceId) -> bool,
    ) -> Option<Route> {
        let mut found = None;
        self.search(
            scene,
            here,
            (dares, self.stands),
            knows,
            |there, _, first| {
                found = first
                    .filter(|_| is_goal(there))
                    .map(|first| Route { first });
                found.is_none()
            },
        );
        found
    }

    /// How long the way from `here` to each place that the player `knows` is, in the units that it runs in
    /// the time, and where it comes to the place (NAV-6.9).
    pub(crate) fn lengths(
        &self,
        scene: &Scene<'_>,
        here: Stand,
        knows: impl Fn(PlaceId) -> bool,
    ) -> BTreeMap<PlaceId, (f32, Vec3)> {
        let mut lengths = BTreeMap::new();
        self.search(
            scene,
            here,
            (Dares::NoReturn, None),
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

    /// Goes on from `here` to one place after another, the nearest first, through those that the player
    /// `knows`, while `goes_on` with where it comes to the place, its cost and the first move of the way.
    /// When it goes to stand somewhere, the run there over the last floor counts, so that it leaves a doorway
    /// on the far side when the floor on both sides is one place (NAV-4.2).
    fn search(
        &self,
        scene: &Scene<'_>,
        here: Stand,
        (dares, stands): (Dares, Option<(PlaceId, Vec3)>),
        knows: impl Fn(PlaceId) -> bool,
        mut goes_on: impl FnMut(Stand, u32, Option<usize>) -> bool,
    ) {
        let now = scene.world.time();
        let mut done = BTreeSet::new();
        // Each place still to go on from, with the last move of the way there and the first.
        let mut left = BinaryHeap::from([(Reverse(0_u32), here.place, None::<usize>, None)]);
        while let Some((Reverse(cost), place, last, first)) = left.pop() {
            if !done.insert(place) {
                continue;
            }
            let last = last.and_then(|way| self.moves.get(way));
            let at = last.map_or(here.at, |made| match made.lands {
                Lands::AtEnd => made.end,
                Lands::Elsewhere => scene.middle_of(place).unwrap_or(made.end),
            });
            if !goes_on(Stand { place, at }, cost, first) {
                return;
            }
            if !knows(place) && place != here.place {
                continue;
            }
            for way in self.moves.from(place) {
                let Some(made) = self.moves.get(way) else {
                    continue;
                };
                if done.contains(&made.to) || self.failed.keep_out(way, now) {
                    continue;
                }
                let is_there = made.travel == Travel::Ride
                    || made.lands == Lands::Elsewhere
                    || scene.is_there(made.to);
                if !is_there && !scene.may_come(made.to) {
                    continue;
                }
                let hurts = match (scene.harm(place), scene.harm(made.to)) {
                    (Harm::None | Harm::Hurts, Harm::Kills) if dares < Dares::Lava => continue,
                    (Harm::None, Harm::Hurts) => SLIME_COST,
                    _ => 0,
                };
                let waits = if is_there { 0 } else { RIDE_COST };
                let traps = match self.is_one_way(place, made.to) {
                    true if dares == Dares::Return => continue,
                    true => TRAP_COST,
                    false => 0,
                };
                let runs_on = stands
                    .filter(|&(place, _)| place == made.to)
                    .map_or(0, |(_, to)| running((to - made.end).with_z(0.0).length()));
                let cost = cost
                    .saturating_add(runs_on)
                    .saturating_add(running((made.start - at).with_z(0.0).length()))
                    .saturating_add(made.cost())
                    .saturating_add(waits)
                    .saturating_add(self.failed.puts_off(made.to))
                    .saturating_add(hurts)
                    .saturating_add(traps);
                left.push((Reverse(cost), made.to, Some(way), first.or(Some(way))));
            }
        }
    }
}

/// How long a player takes to run `length` units, in milliseconds.
fn running(length: f32) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a length is not below 0, and a map's is far inside u32's range"
    )]
    let taken = (length / RUNS * MILLIS) as u32;
    taken
}

impl Scene<'_> {
    /// Whether there is no floor within a step under a player at `at`, which is in the open.
    fn is_over_an_edge(&self, at: Vec3) -> bool {
        self.areas.at(at).is_some() && self.ground().floor_under(at, 2.0 * STEP_HEIGHT).is_none()
    }

    /// What keeps a player at `at` from a move to `to`, by their edicts (NAV-6.13).
    fn bars(&self, at: Vec3, to: PlaceId) -> Vec<(usize, Bar)> {
        let away = self.rests.thing(to).filter(|_| !self.is_there(to));
        let stops = self.stop(at).into_iter().filter(|&n| Some(n) != away);
        stops
            .map(|n| (n, Bar::InTheWay))
            .chain(away.map(|n| (n, Bar::Away(to))))
            .collect()
    }

    /// The move from `at`, which is at no place or at `here` that no move leads from, to the nearest point
    /// of another that a player may land on, leaving out the first `failed` of those and beginning again
    /// after the last (NAV-4.6).
    fn way_back(&self, at: Vec3, here: Option<PlaceId>, failed: usize) -> Option<Move> {
        let floors = self.areas.named_floors().chain(self.rests.places());
        let mut points: Vec<(PlaceId, Vec3)> = floors
            .filter(|&(place, _)| self.is_there(place))
            .flat_map(|(place, floor)| {
                let points = floor.landings();
                points.into_iter().map(move |point| (place, point.to_f32()))
            })
            .chain(self.areas.named_waters())
            .filter(|&(place, point)| Some(place) != here && (point - at).length() < BACK)
            .collect();
        points.sort_by(|a, b| (a.1 - at).length().total_cmp(&(b.1 - at).length()));
        points.truncate(WAYS_BACK);
        let (to, end) = *points.get(failed)?;
        Some(Move {
            from: to,
            to,
            travel: if end.z() - at.z() > STEP_HEIGHT {
                Travel::Jump
            } else {
                Travel::Walk
            },
            start: at,
            end,
            edge: 0.0,
            lands: Lands::AtEnd,
        })
    }
}

impl Move {
    /// How long it is taken to take, in milliseconds, with what it may cost to fail (NAV-4.2).
    fn cost(&self) -> u32 {
        let runs = running(self.across());
        let taken = match self.lands {
            Lands::AtEnd => 0,
            Lands::Elsewhere => RIDE_COST,
        };
        runs.saturating_add(taken)
            .saturating_add(match self.travel {
                Travel::Walk | Travel::Fall | Travel::Swim => STEP_COST,
                Travel::Jump | Travel::ClimbOut => JUMP_COST,
                Travel::Leap => LEAP_COST,
                Travel::Ride => RIDE_COST,
            })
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

    // spec NAV-4.8: a move made more than four times, each within six seconds of the last, has failed
    #[test]
    fn a_move_made_over_and_over_has_failed() {
        for (apart, is_out) in [(5.0, true), (7.0, false)] {
            let mut journey = Journey::new(Arc::from([walk()]));
            let mut now = 1.0;
            for times in 1..=5 {
                now += apart;
                journey.makes(0, now, Vec3::ZERO);
                assert_eq!(journey.failed.keep_out(0, now), is_out && times == 5);
            }
        }
    }

    // spec NAV-4.8: a move that leaves the player elsewhere than it goes to three times in a row has failed,
    // however long it is between them; one that the player comes to the end of begins anew
    #[test]
    fn a_move_that_leaves_the_player_elsewhere_has_failed() {
        let made = walk();
        let mut journey = Journey::new(Arc::from([made]));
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
            journey.made = Some(0);
            journey.has_come(PlaceId::numbered(comes_to), Vec3::ZERO, now);
            assert_eq!(journey.failed.keep_out(0, now), is_out, "{now}");
        }
    }

    // spec NAV-4.9: each move to a place that fails makes it dearer to go there, until the player has taken its
    // failed moves up again
    #[test]
    fn a_place_that_moves_fail_to_reach_is_put_off() {
        let [there, other] = [1, 2].map(|n| PlaceId::numbered(n).unwrap());
        let mut failures = Failures::default();
        for (way, cost) in [(3, 3000), (4, 6000), (4, 9000)] {
            failures.add((way, there), 1.0, Vec3::ZERO, Vec::new());
            assert_eq!(failures.puts_off(there), cost);
        }
        assert_eq!(failures.puts_off(other), 0);
        failures.take_up();
        assert_eq!(failures.puts_off(there), 0);
    }

    // spec NAV-6.7: a move is waited for while it is kept out for a time, and no more once it is back in
    // routes or is given up
    #[test]
    fn a_move_kept_out_for_a_time_is_waited_for() {
        let mut failures = Failures::default();
        assert!(!failures.is_waited_for(1.0));
        failures.add(
            (3, PlaceId::numbered(1).unwrap()),
            1.0,
            Vec3::ZERO,
            Vec::new(),
        );
        assert!(failures.is_waited_for(1.0 + KEPT_OUT / 2.0));
        assert!(!failures.is_waited_for(1.0 + KEPT_OUT));
        failures.add(
            (3, PlaceId::numbered(1).unwrap()),
            20.0,
            Vec3::ZERO,
            Vec::new(),
        );
        failures.add(
            (3, PlaceId::numbered(1).unwrap()),
            40.0,
            Vec3::ZERO,
            Vec::new(),
        );
        assert!(!failures.is_waited_for(41.0));
    }

    // spec NAV-4.3: a move given up is in routes again once what stopped it is found to move
    #[test]
    fn a_move_is_taken_up_when_what_stopped_it_moves() {
        let mut failures = Failures::default();
        for now in [1.0, 20.0, 40.0] {
            failures.add(
                (3, PlaceId::numbered(1).unwrap()),
                now,
                Vec3::ZERO,
                vec![(5, Bar::InTheWay)],
            );
        }
        failures.lets_by(5, 50.0);
        failures.may_pass(6);
        assert!(failures.keep_out(3, 1000.0));
        failures.may_pass(5);
        assert!(!failures.keep_out(3, 51.0));
    }
}
