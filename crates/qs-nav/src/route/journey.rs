// SPDX-License-Identifier: GPL-3.0-or-later

//! The way from one floor to another (NAV-4). A route is planned over moves that no one has tried,
//! and each is tried from where the player is, in a copy of the game as it is then, just before it
//! is made. So what a door or a lift does at that moment is in the trial, and nothing is tried that
//! no one goes to make. Quake III keeps a player off a move that failed it for a while
//! (`BotAddToAvoidReach`).
//!
//! Implements NAV-4.

use std::collections::BTreeMap;
use std::sync::Arc;

use qs_sim::{EdictNumber, Motion, UserCmd, World};
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::areas::water::Harm;
use crate::motion::attempt::Attempt;
use crate::motion::level::Level;
use crate::motion::player::{AirSteering, Player};
use crate::motion::trial::{Outcome, Trial};
use crate::moves::Move;
use crate::moving::rests::MovingThings;
use crate::moving::scene::Scene;
use crate::route::carrier::{Carrier, Ride};
use crate::route::failures::Blocked;
use crate::route::floor_run::{FloorRun, Step};
use crate::route::goals::Pursuit;
use crate::route::known_moves::MoveId;
use crate::route::made::Made;
use crate::route::planner::{Choice, Planner, Position, Risk, Route};

pub(crate) mod finding;

/// The most frames of trials in a frame of the player's: past them it stands, and goes on with the
/// trial in its next (NAV-4.4).
const FRAMES_TRIED: u8 = 24;
/// How much longer than its trial a move may take before it has failed.
const LONGER: f64 = 1.0;
/// How often, in seconds, a player looks about, and where the things that move are.
pub(crate) const LOOKS: f64 = 0.1;

/// A move being made, and when it has taken too long.
#[derive(Clone)]
struct Current {
    /// The move's place among those the player goes by, `None` for one back to a place (NAV-4.6).
    way: Option<MoveId>,
    attempt: Attempt,
    until: f64,
    /// The game as the trial of the move left it, from which the next is planned, but while that is
    /// being done.
    ahead: Option<Box<World>>,
}

/// What gives the way on from a place that a player comes to.
pub(crate) type Choose<'a> = &'a dyn Fn(&Planner, &Scene<'_>, Position) -> Choice;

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
    pub(crate) planner: Planner,
    made: Made,
    current: Option<Current>,
    /// Where it set out for from the last place that does it no harm, until it is at such a place
    /// again.
    set_out_for: Option<PlaceId>,
    /// The trial of the move that it makes next, by that move's place in `moves` as [`Current`] has
    /// it.
    trial: Option<(Option<MoveId>, Box<Trial>)>,
    /// How many ways back to a place have failed since the player was last at one.
    lost: usize,
    carrier: Carrier,
    /// What it does in the air with no move under way.
    air: AirSteering,
    level_end: LevelEnd,
    floor_run: FloorRun,
    /// How many frames of trials it has left this frame.
    left: u8,
    /// The things that move, as the player has seen them, and when it looks again.
    things: MovingThings,
    looks: f64,
}

impl Journey {
    /// A journey in a level that has `moves`, in the order of the places that they start from, as
    /// [`LevelMap::moves_for`](crate::LevelMap::moves_for) gives them.
    #[must_use]
    pub fn new(moves: Arc<[Move]>) -> Self {
        Self {
            planner: Planner::new(moves),
            made: Made::default(),
            current: None,
            set_out_for: None,
            trial: None,
            lost: 0,
            carrier: Carrier::default(),
            air: AirSteering::NEW,
            level_end: LevelEnd::KeptOut,
            floor_run: FloorRun::default(),
            left: 0,
            things: MovingThings::default(),
            looks: 0.0,
        }
    }

    /// The player has died, and is about to be somewhere else: it leaves off what it was doing.
    pub(crate) fn note_death(&mut self) {
        self.current = None;
        self.set_out_for = None;
        self.made.last = None;
        self.trial = None;
        self.lost = 0;
        self.carrier.note_gone();
        self.air = AirSteering::NEW;
        self.floor_run = FloorRun::default();
    }

    /// The level has killed the player in `level` (NAV-6.23): on a floor by what is there, and in a
    /// liquid or in the air on its way to where it last set out for. What it did in lava was to get
    /// out.
    pub(crate) fn note_killed_by_level(&mut self, level: &Level<'_>) {
        let scene = level.scene(&self.things);
        // A floor may be only partly in a liquid.
        let stood = level.player().and_then(|me| {
            let place = scene.place_at(me.at)?;
            Some((place, scene.areas.harm_at(me.at)))
        });
        match stood {
            Some((place, Harm::None)) => self.planner.note_killed_at(place),
            Some((place, Harm::Hurts)) => {
                self.planner.note_killed_in_pool(&scene, place);
                self.note_did_not_come_there();
            }
            Some((_, Harm::Kills)) | None => self.note_did_not_come_there(),
        }
    }

    /// The player has come to where it set out for, or to another place, when it stands or swims
    /// where nothing harms it, on the world or on a thing that carries it.
    fn note_came_somewhere(&mut self, level: &Level<'_>, me: &Player) {
        let scene = level.scene(&self.things);
        let is_safe = (me.on_ground || me.swims)
            && scene.areas.harm_at(me.at) == Harm::None
            && scene.place_at(me.at).is_some();
        self.set_out_for.take_if(|_| is_safe);
    }

    /// The player is no more on its way to where it last set out for.
    pub(crate) const fn note_goes_nowhere(&mut self) {
        self.set_out_for = None;
    }

    /// The level killed the player before it came to where it had set out for.
    fn note_did_not_come_there(&mut self) {
        if let Some(place) = self.set_out_for {
            self.planner.note_killed_at(place);
        }
    }

    /// Has the moves that it gave up in its routes again (NAV-4.3); false when it gave none up.
    pub(crate) fn take_up_failed(&mut self) -> bool {
        self.planner.failed.take_up()
    }

    /// Whether a move that is kept out of its routes at `now` comes back into them by itself
    /// (NAV-4.3).
    pub(crate) fn waits_for_a_way(&mut self, now: f64) -> bool {
        self.planner.failed.waits_for_one(now)
    }

    /// The things that stopped the player in the moves that it means to make again, by their
    /// edicts, with the last time that each did (NAV-6.13).
    pub(crate) fn stopped_by(&self, now: f64) -> BTreeMap<EdictNumber, Blocked> {
        self.planner.failed.stopped_by(now)
    }

    /// Has the moves that `thing` stopped, and that are not given up, in its routes again, as that
    /// set off at `opened`.
    pub(crate) fn note_set_off(&mut self, thing: EdictNumber, opened: f64) {
        self.planner.failed.note_set_off(thing, opened);
    }

    /// Has the moves that `thing` stopped in its routes again, given up or not, as the player has
    /// set it off at `opened` by what it used.
    pub(crate) fn note_moved_by_use(&mut self, thing: EdictNumber, opened: f64) {
        self.planner.failed.note_moved_by_use(thing, opened);
    }

    /// Has all the moves that `thing` stopped in its routes again, given up or not, as the player
    /// has found out that it moves.
    pub(crate) fn note_movable(&mut self, thing: EdictNumber) {
        self.planner.failed.note_movable(thing);
    }

    /// Looks where the things of `level` are, and adds the moves that come of what is new to those
    /// it goes by; false when nothing is new (NAV-5.2, NAV-5.4).
    fn note_news_of_things(&mut self, level: &Level<'_>, motion: &Motion) -> bool {
        let areas = &level.map.areas;
        let Some(news) = self.things.look(areas, level.world, level.progs) else {
            return false;
        };
        for mv in self.things.moves_of(areas, motion, &news) {
            self.planner.moves.add(mv);
        }
        true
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
        let choose = |planner: &Planner, scene: &Scene<'_>, here: Position| {
            if Some(here.place) == goal {
                return Choice::Here;
            }
            let is_goal = |there: Position| Some(there.place) == goal;
            Choice::of(planner.route(scene, here, Risk::Trap, is_goal, |_| true))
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
            if !self.note_news_of_things(level, &me.motion) {
                self.looks = level.world.time() + LOOKS;
            }
        }
    }

    /// Has the player make a move that ends the level from now on, or keep out of it.
    pub(crate) const fn set_level_end(&mut self, level_end: LevelEnd) {
        self.level_end = level_end;
    }

    /// Has the player go to `stands`, a point and the place of that, from now on.
    pub(crate) const fn set_stand(&mut self, stands: Option<(PlaceId, Vec3)>) {
        self.planner.stands = stands;
    }

    /// Has the player look where the things that move are at its next step, and not when it is time
    /// to.
    pub(crate) const fn look_now(&mut self) {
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
        choose: Choose<'_>,
    ) -> Option<UserCmd> {
        if let Some(command) = self.go_on_moving(level, me) {
            self.carrier.note_move();
            self.air = AirSteering::NEW;
            let ahead = self
                .current
                .as_mut()
                .and_then(|current| current.ahead.take());
            if let Some(ahead) = ahead {
                let from = Level {
                    world: &ahead,
                    ..*level
                };
                self.try_moves(&from, choose);
                if let Some(current) = &mut self.current {
                    current.ahead = Some(ahead);
                }
            }
            return Some(command);
        }
        self.note_came_somewhere(level, me);
        let ride = self.carrier.note(me, level.world.time());
        if ride == Ride::GivesUp {
            return None;
        }
        // What it tried while it made the last move it makes at once, though what it is on sets
        // off.
        let goes_on = |(_, trial): &(Option<MoveId>, Box<Trial>)| {
            matches!(trial.outcome, Some(Outcome::Made(_))) && trial.holds_for(me)
        };
        if me.carried_by.is_some()
            && self.trial.as_ref().is_some_and(goes_on)
            && let Some(command) = self.set_out(level, me)
        {
            return Some(command);
        }
        if let Some(edict) = me.carried_by.filter(|_| ride == Ride::GetsOff) {
            return Some(self.get_off(level, me, edict, choose));
        }
        // It plans from where it lands, or where it is taken. What it was trying in water goes on:
        // by a wall the game throws it up there and it falls back, again and again.
        if me.carried_by.is_some() || me.is_in_the_air() {
            self.trial.take_if(|(_, trial)| !trial.began_in_water());
            self.go_on_trying(level);
            self.note_failure(level);
            return Some(self.come_down(level, me));
        }
        // At the top of its way up it hardly moves, and is in the air still.
        if me.on_ground || me.swims {
            self.air = AirSteering::NEW;
        }
        self.trial.take_if(|(_, trial)| !trial.holds_for(me));
        if me.has_stopped() {
            let place = level.scene(&self.things).place_at(me.at);
            self.made
                .note_arrival(&mut self.planner, place, me.at, level.world.time());
        }
        if !self.try_moves(level, choose) {
            return None;
        }
        Some(
            self.set_out(level, me)
                .unwrap_or_else(|| me.stops(&level.map.areas)),
        )
    }

    /// The command of a player in the air, or on a thing that moves. One that has been in the air
    /// for longer than a fall takes is held up there, as by a wind: it steers one way after another
    /// (NAV-4.11).
    fn come_down(&mut self, level: &Level<'_>, me: &Player) -> UserCmd {
        if me.carried_by.is_some() {
            self.air = AirSteering::NEW;
            return me.holds_on();
        }
        let steers = self.air.steers(level.world.time());
        steers.unwrap_or_else(|| me.stops(&level.map.areas))
    }

    /// The command of a player that the thing `edict` carries, and has set off with again before
    /// the player could leave it: it tries the moves off the thing from where that is now, and
    /// makes the first that can be made and has a way on (NAV-5.8).
    fn get_off(
        &mut self,
        level: &Level<'_>,
        me: &Player,
        edict: EdictNumber,
        choose: Choose<'_>,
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
                choose(&self.planner, &scene, there) != Choice::Nowhere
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
        self.go_on_trying(level);
        self.note_failure(level);
        self.set_out(level, me).unwrap_or_else(|| me.holds_on())
    }

    /// The command of a player that no route leads on for from where it is but through lava: it
    /// goes that way (NAV-4.7). `None` when another does, or none does.
    pub(crate) fn go_through_lava(&mut self, level: &Level<'_>, me: &Player) -> Option<UserCmd> {
        self.advance(level, me, &Planner::way_through_lava)
    }

    /// Runs over the floor that the player and `to` are both on.
    pub(crate) fn over_floor(&mut self, level: &Level<'_>, me: &Player, to: Vec3) -> Step {
        self.floor_run
            .step((&mut self.planner, &self.things), level, me, to)
    }

    /// The command that goes on with the move being made, `None` when there is none, or it is made
    /// or has failed.
    fn go_on_moving(&mut self, level: &Level<'_>, me: &Player) -> Option<UserCmd> {
        let now = level.world.time();
        let current = self.current.as_mut()?;
        let scene = level.scene(&self.things);
        if current.attempt.is_made(&scene, me) {
            self.made.last = current.way;
            self.planner.failed.to.remove(&current.attempt.planned().to);
        } else if now > current.until {
            match current.way {
                Some(way) => {
                    self.planner
                        .failed
                        .note_stopped(&self.planner.moves, &scene, (way, me.at), now)
                }
                None => self.lost = self.lost.saturating_add(1),
            }
        } else {
            return Some(current.attempt.command(&scene, me));
        }
        self.current = None;
        None
    }

    /// Tries the moves that `choose` gives from the player's place in `level` until one can be made
    /// or this frame's share is used up; false when `choose` gives none.
    fn try_moves(&mut self, level: &Level<'_>, choose: Choose<'_>) -> bool {
        loop {
            if self.trial.is_none() {
                let scene = level.scene(&self.things);
                let Some(me) = Player::of(level.world, level.progs, level.id) else {
                    return false;
                };
                let place = scene.place_at(me.at);
                if let Some(here) = place {
                    self.planner.note_ways_back(here);
                }
                let choice =
                    place.map(|place| choose(&self.planner, &scene, Position { place, at: me.at }));
                let is_cut_off =
                    || place.is_some_and(|here| self.planner.moves.from(here).next().is_none());
                let (way, attempt) = match choice {
                    Some(Choice::Go(Route {
                        first: way,
                        sets_out_for,
                    })) => {
                        self.lost = 0;
                        // It chooses again, with that left alone.
                        let now = level.world.time();
                        if self.planner.goals.set_out_for(sets_out_for, now) == Pursuit::LeftOff {
                            continue;
                        }
                        let mv = self.planner.moves.get(way).copied();
                        let stand = |mv: &Move| {
                            let goal = self.planner.stands.filter(|(place, _)| *place == mv.to);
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
            self.go_on_trying(level);
            let failed = self.note_failure(level);
            // What it is to do about a thing in its way it knows only in the next frame.
            let is_stopped = failed.is_some_and(|way| self.planner.failed.is_by_a_thing(way));
            if is_stopped || self.trial.is_some() {
                return true;
            }
        }
    }

    /// Notes that the trial under way has failed, when it has, and what it found (NAV-4.3,
    /// NAV-4.5). Gives the move that failed.
    fn note_failure(&mut self, level: &Level<'_>) -> Option<MoveId> {
        let level_end = self.level_end;
        let failed = self.trial.take_if(|(_, trial)| match trial.outcome {
            Some(Outcome::LevelEnd) => level_end == LevelEnd::KeptOut,
            Some(Outcome::Missed(_) | Outcome::Stopped | Outcome::Untried) => true,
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
        self.planner.failed.note_stopped(
            &self.planner.moves,
            &scene,
            (way, at),
            level.world.time(),
        );
        self.note_where_it_led(level, way, &trial, |_| false);
        Some(way)
    }

    /// Goes on with the trial under way until it is over or this frame's share is used up.
    fn go_on_trying(&mut self, level: &Level<'_>) {
        let scene = level.scene(&self.things);
        let Some((_, trial)) = &mut self.trial else {
            return;
        };
        while trial.outcome.is_none() && self.left > 0 {
            self.left = self.left.saturating_sub(1);
            trial.go_on(&scene);
        }
    }

    /// Begins to make the move whose trial said that it can be made; `None` while that is not over.
    fn set_out(&mut self, level: &Level<'_>, me: &Player) -> Option<UserCmd> {
        self.trial.as_ref()?.1.outcome?;
        let (way, trial) = self.trial.take()?;
        // One that is no move of the level's was tried from where the player was.
        let mv = *trial.attempt.planned();
        let mut attempt = if way.is_some() {
            Attempt::from_floor(mv).to_stand_at(trial.attempt.stands_at())
        } else {
            Attempt::new(mv)
        };
        let scene = level.scene(&self.things);
        let command = attempt.command(&scene, me);
        if scene.areas.harm_at(me.at) == Harm::None {
            self.set_out_for = Some(mv.to);
        }
        if let Some(way) = way {
            let now = level.world.time();
            self.made
                .note_arrival(&mut self.planner, Some(mv.from), me.at, now);
            self.made.note_set_out(&mut self.planner, way, now, me.at);
        }
        self.current = Some(Current {
            way,
            attempt,
            until: level.world.time() + trial.time() + LONGER,
            ahead: Some(Box::new(trial.into_world())),
        });
        Some(command)
    }
}
