// SPDX-License-Identifier: GPL-3.0-or-later

//! What a player knows of a level, and where it goes to find out more (NAV-6). It knows the places
//! and the things that it has had in sight. It goes to the nearest place that it has not seen, or
//! thing that it has not tried, until it sees a way out of the level, and then it goes there.
//!
//! Implements NAV-6.

use std::collections::BTreeMap;

use qs_sim::UserCmd;
use qs_units::{Bounds, Vec3};

use crate::areas::PlaceId;
use crate::areas::water::Harm;
use crate::explore::causes::COMES_BACK;
use crate::explore::memory::Memory;
use crate::explore::navigator::using::Using;
use crate::explore::usable::Reach;
use crate::motion::level::Level;
use crate::motion::player::Player;
use crate::moves::level_map::LevelMap;
use crate::moving::ground::UNDER;
use crate::moving::scene::Scene;
use crate::route::floor_run::Step;
use crate::route::journey::{Journey, LevelEnd};
use crate::route::planner::{Choice, Planner, Position, Risk};

mod using;

/// How long after it was asked last what to do a player still goes there, in seconds: two of the
/// longest frames of the game (NAV-6.23).
const STILL_GOING: f64 = 0.2;

/// Where a player goes (NAV-6.8). It looks for the way to a goal that it knows no way to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    /// Out of the level.
    Exit,
    /// To this point on a floor.
    Place(Vec3),
    /// To what it has not seen or used yet, but not out of the level.
    Anywhere,
    /// As [`Goal::Anywhere`], and also where the player knows no way back from, as a pit.
    Everywhere,
}

/// What a player has to go by in one frame.
struct Frame<'a> {
    level: &'a Level<'a>,
    me: &'a Player,
    goal: Goal,
    /// How long it is since the frame before, in seconds.
    lasts: f64,
}

/// A player that finds its way through a level it has not seen (NAV-6): each frame, what it does
/// next to come to its [`Goal`].
#[derive(Clone)]
pub struct Navigator {
    journey: Journey,
    memory: Memory,
    using: Option<Using>,
    /// When it was asked last what to do.
    last: f64,
}

/// Whether a way may go into the places that trapped the player before (NAV-6.23).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IntoTraps {
    #[default]
    No,
    Yes,
}

impl core::fmt::Debug for Navigator {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Navigator")
            .field("known", &self.known())
            .field("using", &self.using)
            .finish_non_exhaustive()
    }
}

impl Navigator {
    /// A player that has just come into the level of `map`, in a game that moves it as `me` has it.
    #[must_use]
    pub fn new(map: &LevelMap, me: &Player) -> Self {
        Self {
            journey: Journey::new(map.moves_for(&me.motion)),
            memory: Memory::default(),
            using: None,
            last: 0.0,
        }
    }

    /// The player's weapon has `reach` from now on.
    pub const fn set_reach(&mut self, reach: Reach) {
        self.memory.usables.reach = reach;
    }

    /// The player has died, and with it what it was doing and the items that it had: it goes for
    /// them again where they still are, and knows the level as before (NAV-6.12).
    pub fn dies(&mut self) {
        self.journey.note_death();
        self.using = None;
        self.memory.note_death(&self.journey.planner.note_death());
    }

    /// The player has no way on, and is asked to begin again. It leaves off what it was doing, and
    /// tries all again when it is not made to (NAV-6.7).
    pub fn leaves_off(&mut self) {
        self.journey.note_death();
        self.using = None;
        self.memory.leave_off();
    }

    /// Nothing is left to do for `goal` but what lies in places that trapped the player before. It
    /// goes into them from now on, until it begins again, and as it searches until it learns
    /// something. False when it does so already or there is none (NAV-6.23).
    pub fn goes_into_traps(&mut self, goal: Goal) -> bool {
        let goes = self.memory.retries.enters_traps(goal) == IntoTraps::No
            && self.journey.planner.has_traps();
        if goes {
            self.memory.retries.note_into_traps(goal);
        }
        goes
    }

    /// The player goes on after all from where it had no way on, as to a foe that it left (NAV-6.23).
    pub fn goes_on(&mut self) {
        self.journey.planner.note_goes_on();
    }

    /// Whether the player goes into the places that trapped it before as it goes to `goal`: once it
    /// has begun to, until it begins again for a place, and until it learns something for the way
    /// out (NAV-6.23).
    #[must_use]
    pub const fn enters_traps(&self, goal: Goal) -> IntoTraps {
        self.memory.retries.enters_traps(goal)
    }

    /// The level itself has killed the player, as with lava, and not a foe: it leaves that place
    /// for last (NAV-6.23). It is said before [`Navigator::dies`].
    pub fn note_killed_by_level(&mut self, level: Level<'_>) {
        // Something else has moved it since it last went anywhere.
        if level.world.time() - self.last > STILL_GOING {
            self.using = None;
            self.journey.note_goes_nowhere();
        }
        self.journey.note_killed_by_level(&level);
        // It may have died at the end of a floor whose rest is safe.
        match self.using {
            Some(Using::Thing(thing)) => self.memory.usables.note_killed_by(thing.edict()),
            Some(Using::Floor { to, .. }) => self.memory.note_been(to),
            None => {}
        }
    }

    /// The player lies dead. A game that is played does not say what killed it, so the level did
    /// when that is in lava or slime (NAV-6.23). It is said before [`Navigator::dies`].
    pub fn note_dead(&mut self, level: Level<'_>) {
        let harm = level
            .player()
            .map_or(Harm::None, |me| level.map.areas.harm_at(me.at));
        match harm {
            Harm::None => {}
            Harm::Hurts | Harm::Kills => self.note_killed_by_level(level),
        }
    }

    /// The player looks about without going anywhere, as it does at each [`Navigator::step`]
    /// (NAV-6.1).
    pub fn look(&mut self, level: Level<'_>) {
        if let Some(me) = level.player() {
            self.look_about(&level, &me);
        }
    }

    /// The player goes back, before it gives up, to what did nothing when it tried it, as it does
    /// when it has found out that something works (NAV-6.5).
    pub const fn tries_again(&mut self) {
        self.memory.retries.note_news();
        self.memory.look_now();
        self.journey.look_now();
    }

    /// The places that a player touches what is in `bounds` from, with a point in each, on the
    /// world's floors and on the things that are there now (NAV-6.3).
    #[must_use]
    pub fn touches(&self, level: Level<'_>, bounds: Bounds) -> BTreeMap<PlaceId, Vec3> {
        let scene = level.scene(self.journey.things());
        scene.ground().touched_from(bounds, UNDER)
    }

    /// Whether a player may stand or swim at `point`, now or once a thing that it has seen there is
    /// back (NAV-6.19).
    #[must_use]
    pub fn is_place(&self, level: Level<'_>, point: Vec3) -> bool {
        level
            .scene(self.journey.things())
            .place_ever_at(point)
            .is_some()
    }

    /// The middles of the places that the player has seen and that are there now.
    pub fn places_seen<'a>(&'a self, level: Level<'a>) -> impl Iterator<Item = Vec3> + 'a {
        let scene = level.scene(self.journey.things());
        let seen = self.memory.seen.places().iter();
        seen.filter_map(move |&place| scene.middle_of(place))
    }

    /// The middles of the places on things that move, those that are there now (NAV-5.3).
    pub fn places_on_things<'a>(&'a self, level: Level<'a>) -> impl Iterator<Item = Vec3> + 'a {
        let scene = level.scene(self.journey.things());
        let places = self.journey.things().places();
        places.filter_map(move |(place, _)| scene.middle_of(place))
    }

    /// How many places the player has seen, and how many squares of the level it has been in.
    #[must_use]
    pub fn known(&self) -> (usize, usize) {
        (self.memory.seen.places().len(), self.memory.seen.squares())
    }

    /// The middle of one of the places that the player has seen, the one numbered `n` of them,
    /// `None` when it has seen fewer or that one is not there now (NAV-6.11).
    #[must_use]
    pub fn place_seen(&self, level: Level<'_>, n: usize) -> Option<Vec3> {
        let &place = self.memory.seen.places().iter().nth(n)?;
        level.scene(self.journey.things()).middle_of(place)
    }

    /// How long the way to each of `points` is that the player of `level` knows, in the units that
    /// it runs in as long, `None` for one that it knows no way to (NAV-6.9). `into` says whether a
    /// way may go into what trapped it before. It looks about first.
    pub fn ways_to(
        &mut self,
        level: Level<'_>,
        points: &[Vec3],
        into: IntoTraps,
    ) -> Vec<Option<f32>> {
        let Some(me) = level.player() else {
            return vec![None; points.len()];
        };
        self.look_about(&level, &me);
        let scene = level.scene(self.journey.things());
        let Some(place) = scene.place_at(me.at) else {
            return vec![None; points.len()];
        };
        let here = Position { place, at: me.at };
        let risk = match into {
            IntoTraps::No => Risk::NoReturn,
            IntoTraps::Yes => Risk::Trap,
        };
        let lengths = self
            .journey
            .planner
            .lengths(&scene, here, risk, |place| self.memory.seen.has(place));
        let to = |&point: &Vec3| {
            let &(length, at) = lengths.get(&scene.place_ever_at(point)?)?;
            Some(length + (point - at).with_z(0.0).length())
        };
        points.iter().map(to).collect()
    }

    /// What the player of `level` does this frame to come to `goal` (NAV-6.2). It has no way when
    /// it has been everywhere that it can and tried all it has seen.
    ///
    /// It goes on with what it does, or on its way, and where neither leads on it does the first of
    /// what it can do where it is. A new thing to do there is a method at its place in that list.
    pub fn step(&mut self, level: Level<'_>, goal: Goal) -> Step {
        let Some(me) = level.player() else {
            return Step::NoWay;
        };
        let last = std::mem::replace(&mut self.last, level.world.time());
        let frame = Frame {
            level: &level,
            me: &me,
            goal,
            lasts: level.world.time() - last,
        };
        self.begin(&frame);
        let command = self.go_on_using(&frame);
        // What that set off counts before the player chooses where to go (NAV-6.13).
        self.memory.note_causes(&level, &mut self.journey, &me);
        if let Some(command) = command.or_else(|| self.go_on_way(&frame, self.uses_traps(goal))) {
            return Step::Go(command);
        }
        // Where it is may be where it wants to be.
        let place = level.scene(self.journey.things()).place_at(me.at);
        let Some(place) = place else {
            return if self.memory.retries.gives_up(level.world.time()) {
                Step::NoWay
            } else {
                Step::Go(UserCmd::default())
            };
        };
        let here = Position { place, at: me.at };
        self.stand_at_goal(&frame, here)
            .or_else(|| self.begin_to_use(&frame, here))
            .or_else(|| self.take_up_some(&frame))
            .or_else(|| self.begin_to_cover(&frame, here))
            // It may itself hold up the lift that it is to go by.
            .or_else(|| self.stand_clear(&frame).map(Step::Go))
            .or_else(|| self.wait_or_give_up(&frame, here))
            .or_else(|| self.leaves_traps(&frame))
            .or_else(|| self.take_up_all(&frame, here))
            .unwrap_or_else(|| self.give_up(&frame, here))
    }

    /// Whether the player goes into what trapped it before by what it does first for `goal`. One that
    /// was sent to a place may have to wait for a way instead, and goes through that only to the place
    /// itself, last (NAV-6.18, NAV-6.23).
    const fn uses_traps(&self, goal: Goal) -> IntoTraps {
        match goal {
            Goal::Exit | Goal::Everywhere => self.enters_traps(goal),
            Goal::Place(_) | Goal::Anywhere => IntoTraps::No,
        }
    }

    /// The player looks about, and has its goal in mind.
    fn begin(
        &mut self,
        &Frame {
            level, me, goal, ..
        }: &Frame<'_>,
    ) {
        self.journey.set_level_end(match goal {
            Goal::Exit => LevelEnd::Taken,
            Goal::Place(_) | Goal::Anywhere | Goal::Everywhere => LevelEnd::KeptOut,
        });
        self.look_about(level, me);
        let stands = match goal {
            Goal::Place(at) => {
                let place = level.scene(self.journey.things()).place_ever_at(at);
                place.map(|place| (place, at))
            }
            Goal::Exit | Goal::Anywhere | Goal::Everywhere => None,
        };
        self.journey.set_stand(stands);
    }

    /// The command that takes the player on to what it chooses to go to, `None` when it is there or
    /// that is nowhere.
    fn go_on_way(
        &mut self,
        &Frame {
            level, me, goal, ..
        }: &Frame<'_>,
        into: IntoTraps,
    ) -> Option<UserCmd> {
        let memory = &self.memory;
        let choose = |planner: &Planner, scene: &Scene<'_>, here| {
            memory.choose(planner, scene, here, (goal, into))
        };
        let command = self.journey.advance(level, me, &choose)?;
        if let Some(mv) = self.journey.is_sent_by() {
            self.memory.usables.note_entered(mv);
        }
        Some(command)
    }

    /// At the place that it was sent to it runs to the point there.
    fn stand_at_goal(
        &mut self,
        &Frame {
            level, me, goal, ..
        }: &Frame<'_>,
        here: Position,
    ) -> Option<Step> {
        let Goal::Place(to) = goal else {
            return None;
        };
        let scene = level.scene(self.journey.things());
        if scene.place_ever_at(to) != Some(here.place)
            || self.journey.planner.is_kept_from(&scene, here, to)
        {
            return None;
        }
        Some(match self.journey.over_floor(level, me, to) {
            // It looks for what lets it by next.
            Step::NoWay => Step::Go(me.stops(&level.map.areas)),
            step => step,
        })
    }

    /// Something works now that did not, or a teleporter is left to go into (NAV-6.5, NAV-6.7).
    fn take_up_some(&mut self, frame: &Frame<'_>) -> Option<Step> {
        let into = self.uses_traps(frame.goal);
        let any = self
            .memory
            .take_up_some(&mut self.journey, (frame.goal, into));
        any.then(|| Step::Go(UserCmd::default()))
    }

    /// A player that was sent to a place, or that keeps out of what it cannot come back from, waits
    /// for a way or has none. One that was sent to a place, and need not wait, goes there through what
    /// trapped it before once it goes into that (NAV-6.23).
    fn wait_or_give_up(&mut self, frame: &Frame<'_>, here: Position) -> Option<Step> {
        match frame.goal {
            Goal::Exit | Goal::Everywhere => None,
            // It has seen what there is, and may only have to wait for a door or a lift.
            Goal::Place(_) if self.waits(frame.level.world.time()) => {
                Some(Step::Go(frame.me.stops(&frame.level.map.areas)))
            }
            Goal::Place(_) => Some(
                self.go_through_a_trap(frame, here)
                    .map_or(Step::NoWay, Step::Go),
            ),
            Goal::Anywhere => Some(Step::NoWay),
        }
    }

    /// The command of a player that goes to its goal through what trapped it before; `None` when it
    /// knows no such way (NAV-6.23).
    fn go_through_a_trap(&mut self, frame: &Frame<'_>, here: Position) -> Option<UserCmd> {
        let planner = &self.journey.planner;
        let scene = frame.level.scene(self.journey.things());
        let going = (frame.goal, IntoTraps::Yes);
        let is_known = self.memory.retries.enters_traps(frame.goal) == IntoTraps::Yes
            && matches!(
                self.memory.choose(planner, &scene, here, going),
                Choice::Go(_)
            );
        if !is_known {
            return None;
        }
        self.go_on_way(frame, IntoTraps::Yes)
    }

    /// A player that has only the places left that trapped it before says that it has no way, before
    /// it tries all once more: a foe that it left may open one (NAV-6.23, BOT-4.30).
    /// It waits for a move first that comes back by itself (NAV-6.7).
    fn leaves_traps(&mut self, &Frame { level, me, .. }: &Frame<'_>) -> Option<Step> {
        let only_traps =
            self.enters_traps(Goal::Exit) == IntoTraps::No && self.journey.planner.has_traps();
        only_traps.then(|| {
            // In lava or slime it does not wait.
            let is_safe = level.map.areas.harm_at(me.at) == Harm::None;
            if is_safe && self.journey.waits_for_a_way(level.world.time()) {
                Step::Go(me.stops(&level.map.areas))
            } else {
                Step::NoWay
            }
        })
    }

    /// The player goes through lava when nothing else leads on, or tries all once more (NAV-4.7,
    /// NAV-6.7).
    fn take_up_all(
        &mut self,
        &Frame { level, me, .. }: &Frame<'_>,
        here: Position,
    ) -> Option<Step> {
        let points = level.scene(self.journey.things()).points_over(here.place);
        let now = level.world.time();
        let is_hemmed_in = !me.swims && self.memory.retries.is_hemmed_in(&points, now);
        if let Some(command) = self.journey.go_through_lava(level, me) {
            return Some(Step::Go(command));
        }
        let any = !is_hemmed_in && self.memory.take_up_all(level, &mut self.journey);
        any.then(|| Step::Go(UserCmd::default()))
    }

    /// The player has no way on, and knows where that was (NAV-6.12).
    fn give_up(&mut self, &Frame { level, .. }: &Frame<'_>, here: Position) -> Step {
        let scene = level.scene(self.journey.things());
        let seen = |place| self.memory.seen.has(place);
        let left = self
            .journey
            .planner
            .lengths(&scene, here, Risk::NoReturn, seen);
        self.journey.planner.note_no_way_on(left.into_keys());
        Step::NoWay
    }

    /// The command of a player with no way on that is where a thing that moves comes to: it goes
    /// where none does, as from under a lift that would not come down on it, on the floor that it
    /// is on or else on another (NAV-6.18). `None` when it is there, or has no way there.
    fn stand_clear(&mut self, Frame { level, me, .. }: &Frame<'_>) -> Option<UserCmd> {
        let scene = level.scene(self.journey.things());
        let is_clear = |at: Vec3| !scene.is_in_the_way_of_a_thing(at);
        let far = |at: &Vec3| (*at - me.at).length();
        let here = scene.place_at(me.at).filter(|_| !is_clear(me.at));
        let clear = here.and_then(|here| {
            let points = scene.points_over(here).into_iter();
            points
                .filter(|&at| is_clear(at))
                .min_by(|a, b| far(a).total_cmp(&far(b)))
        });
        if let Some(Step::Go(command)) = clear.map(|at| self.journey.over_floor(level, me, at)) {
            return Some(command);
        }
        let choose = |planner: &Planner, scene: &Scene<'_>, here: Position| {
            if !scene.is_in_the_way_of_a_thing(here.at) {
                return Choice::Here;
            }
            let is_clear = |there: Position| {
                let middle = scene.middle_of(there.place);
                there.place != here.place
                    && middle.is_some_and(|at| !scene.is_in_the_way_of_a_thing(at))
            };
            // Into a trap when there is nowhere else, but not where it knows no way back from.
            let is_clear_trap = |there: Position| {
                is_clear(there)
                    && planner.is_trap(there.place)
                    && !planner.is_one_way(here.place, there.place)
            };
            let to_trap = || planner.route(scene, here, Risk::Trap, is_clear_trap, |_| true);
            let clear = planner.route(scene, here, Risk::Return, is_clear, |_| true);
            Choice::of(clear.or_else(to_trap))
        };
        self.journey.advance(level, me, &choose)
    }

    /// Whether a way may open by itself soon: a move is kept out for a time only, or something that
    /// moves set off a short time ago, as a lift that comes back (NAV-6.18).
    fn waits(&mut self, now: f64) -> bool {
        self.journey.waits_for_a_way(now)
            || (self.memory.causes.has_set_off_since(now - COMES_BACK)
                && !self.memory.retries.gives_up(now))
    }

    /// The player looks about, when it is time to (NAV-5.2, NAV-6.1).
    fn look_about(&mut self, level: &Level<'_>, me: &Player) {
        self.journey.look(level, me);
        let place = level.scene(self.journey.things()).place_at(me.at);
        if let Some(place) = place {
            self.journey.planner.note_at(place);
        }
        let new = self.memory.look(level, self.journey.things(), me);
        self.journey.planner.goals.note_new_at(&new);
    }
}
