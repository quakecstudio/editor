// SPDX-License-Identifier: GPL-3.0-or-later

//! What a player knows of a level, and where it goes to find out more (NAV-6). It knows the places
//! and the entities that it has had in sight. It goes to the nearest place that it has not seen, or
//! entity that it has not tried, until it sees a way out of the level, and then it goes there.
//!
//! Implements NAV-6.

use std::collections::BTreeMap;

use qs_sim::UserCmd;
use qs_units::{Bounds, Vec3};

use crate::areas::PlaceId;
use crate::areas::water::Harm;
use crate::explore::activations::OPENING_WAIT;
use crate::explore::known_entity::WeaponRange;
use crate::explore::memory::Memory;
use crate::explore::navigator::activity::Activity;
use crate::motion::level::Level;
use crate::motion::player::Player;
use crate::moving::ground::TOUCH_BELOW;
use crate::moving::scene::Scene;
use crate::reachability::level_map::LevelMap;
use crate::route::floor_run::Step;
use crate::route::journey::{ExitPolicy, Journey};
use crate::route::planner::{Choice, Location, Planner, Risk};

mod activity;

/// How long after it was asked last what to do a player still goes there, in seconds: two of the
/// longest frames of the game (NAV-6.23).
const STEP_EXPIRY: f64 = 0.2;

/// Where a player goes (NAV-6.8). It looks for the way to a goal that it knows no way to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    /// Out of the level.
    Exit,
    /// To this point on a floor.
    Place(Vec3),
    /// To what it has not seen or used yet, but not out of the level.
    Explore,
    /// As [`Goal::Explore`], and also where the player knows no way back from, as a pit.
    ExploreEverything,
}

/// What a player has to go by in one frame.
struct Frame<'a> {
    level: &'a Level<'a>,
    me: &'a Player,
    goal: Goal,
    /// How long it is since the frame before, in seconds.
    elapsed: f64,
}

/// A player that finds its way through a level it has not seen (NAV-6): each frame, what it does
/// next to come to its [`Goal`].
#[derive(Clone)]
pub struct Navigator {
    journey: Journey,
    memory: Memory,
    activity: Option<Activity>,
    /// When it was asked last what to do.
    last_step_time: f64,
}

/// Whether a way may go into the places that trapped the player before (NAV-6.23).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrapPolicy {
    #[default]
    Avoid,
    Enter,
}

impl core::fmt::Debug for Navigator {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Navigator")
            .field("known", &self.known())
            .field("activity", &self.activity)
            .finish_non_exhaustive()
    }
}

impl Navigator {
    /// A player that has just come into the level of `map`, in a game that moves it as `me` has it.
    #[must_use]
    pub fn new(map: &LevelMap, me: &Player) -> Self {
        Self {
            journey: Journey::new(map.reachabilities_for(&me.motion)),
            memory: Memory::default(),
            activity: None,
            last_step_time: 0.0,
        }
    }

    /// The player's weapon has `reach` from now on.
    pub const fn set_weapon_range(&mut self, range: WeaponRange) {
        self.memory.entities.weapon_range = range;
    }

    /// The player has died, and with it what it was doing and the items that it had: it goes for
    /// them again where they still are, and knows the level as before (NAV-6.12).
    pub fn note_death(&mut self) {
        self.journey.note_death();
        self.activity = None;
        self.memory.note_death(&self.journey.planner.note_death());
    }

    /// The player has no way on, and is asked to begin again. It leaves off what it was doing, and
    /// tries all again when it is not made to (NAV-6.7).
    pub fn leaves_off(&mut self) {
        self.journey.note_death();
        self.activity = None;
        self.memory.leave_off();
    }

    /// Nothing is left to do for `goal` but what lies in places that trapped the player before. It
    /// goes into them from now on, until it begins again, and as it searches until it learns
    /// something. False when it does so already, or knows no way into one for that (NAV-6.23).
    pub fn begin_entering_traps(&mut self, level: Level<'_>, goal: Goal) -> bool {
        let goes = self.memory.retries.trap_policy(goal) == TrapPolicy::Avoid
            && level.player().is_some_and(|me| {
                let frame = Frame {
                    level: &level,
                    me: &me,
                    goal,
                    elapsed: 0.0,
                };
                let scene = level.scene(self.journey.entities());
                match scene.place_at(me.position) {
                    Some(place) => {
                        let point = me.position;
                        self.has_way_into_a_trap(&frame, Location { place, point })
                    }
                    // In the air it finds out once it has come down.
                    None => self.journey.planner.has_traps(),
                }
            });
        if goes {
            self.memory.retries.note_enters_traps(goal);
        }
        goes
    }

    /// The player goes on after all from where it had no way on, as to a foe that it left
    /// (NAV-6.23).
    pub fn clear_dead_end(&mut self) {
        self.journey.planner.clear_dead_end();
    }

    /// Whether the player goes into the places that trapped it before as it goes to `goal`: once it
    /// has begun to, until it begins again for a place, and until it learns something for the way
    /// out (NAV-6.23).
    #[must_use]
    pub const fn trap_policy(&self, goal: Goal) -> TrapPolicy {
        self.memory.retries.trap_policy(goal)
    }

    /// The level itself has killed the player, as with lava, and not a foe: it leaves that place
    /// for last (NAV-6.23). It is said before [`Navigator::note_death`].
    pub fn note_killed_by_level(&mut self, level: Level<'_>) {
        let at = level.player().map(|me| me.position);
        self.note_killed_at(level, at);
    }

    fn note_killed_at(&mut self, level: Level<'_>, at: Option<Vec3>) {
        // Something else has moved it since it last went anywhere.
        if level.world.time() - self.last_step_time > STEP_EXPIRY {
            self.activity = None;
            self.journey.forget_destination();
        }
        self.journey.note_killed_by_level(&level, at);
        // It may have died at the end of a floor whose rest is safe.
        match self.activity {
            Some(Activity::ActivateEntity(entity)) => {
                self.memory.entities.note_killed_by(entity.edict())
            }
            Some(Activity::ExploreFloor { target: to, .. }) => self.memory.note_visited(to),
            None => {}
        }
    }

    /// The player died at `at`, which may be past where it had no way on: it may have come there
    /// since it last looked. A game that is played does not say what killed it, so the level did
    /// when that is in lava or slime (NAV-6.23). It is said before [`Navigator::note_death`].
    pub fn note_dead(&mut self, level: Level<'_>, at: Vec3) {
        let place = level.scene(self.journey.entities()).place_at(at);
        if let Some(place) = place {
            self.journey.planner.note_position(place);
        }
        match level.map.areas.harm_at(at) {
            Harm::None => {}
            Harm::Hurts | Harm::Kills => self.note_killed_at(level, Some(at)),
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
    pub const fn retry_failed(&mut self) {
        self.memory.retries.note_news();
        self.memory.look_now();
        self.journey.look_now();
    }

    /// The places that a player touches what is in `bounds` from, with a point in each, on the
    /// world's floors and on the entities that are there now (NAV-6.3).
    #[must_use]
    pub fn touch_points(&self, level: Level<'_>, bounds: Bounds) -> BTreeMap<PlaceId, Vec3> {
        let scene = level.scene(self.journey.entities());
        scene.ground().touch_points(bounds, TOUCH_BELOW)
    }

    /// Whether a player may stand or swim at `point`, now or once an entity that it has seen there
    /// is back (NAV-6.19).
    #[must_use]
    pub fn is_place(&self, level: Level<'_>, point: Vec3) -> bool {
        level
            .scene(self.journey.entities())
            .place_at_any_rest(point)
            .is_some()
    }

    /// The middles of the places that the player has seen and that are there now.
    pub fn places_seen<'a>(&'a self, level: Level<'a>) -> impl Iterator<Item = Vec3> + 'a {
        let scene = level.scene(self.journey.entities());
        let seen = self.memory.seen.places().iter();
        seen.filter_map(move |&place| scene.middle_of(place))
    }

    /// The middles of the places on entities that move, those that are there now (NAV-5.3).
    pub fn places_on_moving_entities<'a>(
        &'a self,
        level: Level<'a>,
    ) -> impl Iterator<Item = Vec3> + 'a {
        let scene = level.scene(self.journey.entities());
        let places = self.journey.entities().places();
        places.filter_map(move |(place, _)| scene.middle_of(place))
    }

    /// How many places the player has seen, and how many squares of the level it has been in.
    #[must_use]
    pub fn known(&self) -> (usize, usize) {
        (
            self.memory.seen.places().len(),
            self.memory.seen.visited_cell_count(),
        )
    }

    /// The middle of one of the places that the player has seen, the one numbered `n` of them,
    /// `None` when it has seen fewer or that one is not there now (NAV-6.11).
    #[must_use]
    pub fn place_seen(&self, level: Level<'_>, n: usize) -> Option<Vec3> {
        let &place = self.memory.seen.places().iter().nth(n)?;
        level.scene(self.journey.entities()).middle_of(place)
    }

    /// How long the way to each of `points` is that the player of `level` knows, in the units that
    /// it runs in as long, `None` for one that it knows no way to (NAV-6.9). `into` says whether a
    /// way may go into what trapped it before. It looks about first.
    pub fn route_lengths(
        &mut self,
        level: Level<'_>,
        points: &[Vec3],
        into: TrapPolicy,
    ) -> Vec<Option<f32>> {
        let Some(me) = level.player() else {
            return vec![None; points.len()];
        };
        self.look_about(&level, &me);
        let scene = level.scene(self.journey.entities());
        let Some(place) = scene.place_at(me.position) else {
            return vec![None; points.len()];
        };
        let here = Location {
            place,
            point: me.position,
        };
        let risk = match into {
            TrapPolicy::Avoid => Risk::NoReturn,
            TrapPolicy::Enter => Risk::Trap,
        };
        let lengths = self
            .journey
            .planner
            .lengths(&scene, here, risk, |place| self.memory.seen.has_seen(place));
        let to = |&point: &Vec3| {
            let &(length, at) = lengths.get(&scene.place_at_any_rest(point)?)?;
            Some(length + (point - at).with_z(0.0).length())
        };
        points.iter().map(to).collect()
    }

    /// What the player of `level` does this frame to come to `goal` (NAV-6.2). It has no way when
    /// it has been everywhere that it can and tried all it has seen.
    ///
    /// It goes on with what it does, or on its way, and where neither leads on it does the first of
    /// what it can do where it is. A new entity to do there is a method at its place in that list.
    pub fn step(&mut self, level: Level<'_>, goal: Goal) -> Step {
        let Some(me) = level.player() else {
            return Step::NoRoute;
        };
        let last = std::mem::replace(&mut self.last_step_time, level.world.time());
        let frame = Frame {
            level: &level,
            me: &me,
            goal,
            elapsed: level.world.time() - last,
        };
        self.begin(&frame);
        let command = self.continue_activity(&frame);
        // What that set off counts before the player chooses where to go (NAV-6.13).
        self.memory.note_activations(&level, &mut self.journey, &me);
        if let Some(command) =
            command.or_else(|| self.follow_route(&frame, self.route_trap_policy(goal)))
        {
            return Step::Move(command);
        }
        // Where it is may be where it wants to be.
        let place = level.scene(self.journey.entities()).place_at(me.position);
        let Some(place) = place else {
            return if self.memory.retries.is_out_of_time(level.world.time()) {
                Step::NoRoute
            } else {
                Step::Move(UserCmd::default())
            };
        };
        let here = Location {
            place,
            point: me.position,
        };
        self.stand_at_goal(&frame, here)
            .or_else(|| self.begin_activating(&frame, here))
            .or_else(|| self.retry_after_news(&frame))
            .or_else(|| self.begin_exploring_floor(&frame, here))
            // It may itself hold up the lift that it is to go by.
            .or_else(|| self.move_out_of_the_way(&frame).map(Step::Move))
            .or_else(|| self.wait_for_route(&frame, here))
            .or_else(|| self.hurry_into_traps(&frame, here))
            .or_else(|| self.retry_everything(&frame, here))
            .unwrap_or_else(|| self.give_up(&frame, here))
    }

    /// Whether the player goes into what trapped it before by what it does first for `goal`. One
    /// that was sent to a place may have to wait for a way instead, and goes through that only to
    /// the place itself, last (NAV-6.18, NAV-6.23).
    const fn route_trap_policy(&self, goal: Goal) -> TrapPolicy {
        match goal {
            Goal::Exit | Goal::ExploreEverything => self.trap_policy(goal),
            Goal::Place(_) | Goal::Explore => TrapPolicy::Avoid,
        }
    }

    /// The player looks about, and has its goal in mind.
    fn begin(
        &mut self,
        &Frame {
            level, me, goal, ..
        }: &Frame<'_>,
    ) {
        self.journey.set_exit_policy(match goal {
            Goal::Exit => ExitPolicy::Allowed,
            Goal::Place(_) | Goal::Explore | Goal::ExploreEverything => ExitPolicy::Forbidden,
        });
        self.look_about(level, me);
        let stands = match goal {
            Goal::Place(at) => {
                let place = level.scene(self.journey.entities()).place_at_any_rest(at);
                place.map(|place| (place, at))
            }
            Goal::Exit | Goal::Explore | Goal::ExploreEverything => None,
        };
        self.journey.set_target(stands);
    }

    /// The command that takes the player on to what it chooses to go to, `None` when it is there or
    /// that is nowhere.
    fn follow_route(
        &mut self,
        &Frame {
            level, me, goal, ..
        }: &Frame<'_>,
        into: TrapPolicy,
    ) -> Option<UserCmd> {
        let memory = &self.memory;
        let choose = |planner: &Planner, scene: &Scene<'_>, here| {
            memory.choose(planner, scene, here, (goal, into))
        };
        let command = self.journey.advance(level, me, &choose)?;
        if let Some(reach) = self.journey.teleporting_reachability() {
            self.memory.entities.note_entered(reach);
        }
        Some(command)
    }

    /// At the place that it was sent to it runs to the point there.
    fn stand_at_goal(
        &mut self,
        &Frame {
            level, me, goal, ..
        }: &Frame<'_>,
        here: Location,
    ) -> Option<Step> {
        let Goal::Place(to) = goal else {
            return None;
        };
        let scene = level.scene(self.journey.entities());
        if scene.place_at_any_rest(to) != Some(here.place)
            || self.journey.planner.is_run_avoided(&scene, here, to)
        {
            return None;
        }
        Some(match self.journey.run_over_floor(level, me, to) {
            // It looks for what lets it by next.
            Step::NoRoute => Step::Move(me.brake_command(&level.map.areas)),
            step => step,
        })
    }

    /// Something works now that did not, or a teleporter is left to go into (NAV-6.5, NAV-6.7).
    fn retry_after_news(&mut self, frame: &Frame<'_>) -> Option<Step> {
        let into = self.route_trap_policy(frame.goal);
        let any = self
            .memory
            .retry_after_news(&mut self.journey, (frame.goal, into));
        any.then(|| Step::Move(UserCmd::default()))
    }

    /// A player that was sent to a place, or that keeps out of what it cannot come back from, waits
    /// for a way or has none. One that was sent to a place goes there through what trapped it before
    /// once it has begun to go into that, and in lava or slime at once: it has waited, or does not
    /// (NAV-6.23).
    fn wait_for_route(&mut self, frame: &Frame<'_>, here: Location) -> Option<Step> {
        let goes_in = self.trap_policy(frame.goal) == TrapPolicy::Enter
            || frame.level.map.areas.harm_at(frame.me.position) != Harm::None;
        if matches!(frame.goal, Goal::Place(_))
            && goes_in
            && self.leads_through_a_trap(frame, here)
            && let Some(command) = self.follow_route(frame, TrapPolicy::Enter)
        {
            return Some(Step::Move(command));
        }
        match frame.goal {
            Goal::Exit | Goal::ExploreEverything => None,
            // It has seen what there is, and may only have to wait for a door or a lift.
            Goal::Place(_) if self.route_may_open(frame.level.world.time()) => {
                Some(Step::Move(frame.me.brake_command(&frame.level.map.areas)))
            }
            Goal::Place(_) | Goal::Explore => Some(Step::NoRoute),
        }
    }

    /// Whether the player knows a way into what trapped it before that may take it on to its goal.
    fn has_way_into_a_trap(&self, frame: &Frame<'_>, here: Location) -> bool {
        match frame.goal {
            Goal::Exit | Goal::ExploreEverything => {
                let scene = frame.level.scene(self.journey.entities());
                let seen = |place| self.memory.seen.has_seen(place);
                self.journey.planner.has_way_into_a_trap(&scene, here, seen)
            }
            Goal::Place(_) => self.leads_through_a_trap(frame, here),
            Goal::Explore => false,
        }
    }

    /// Whether the player knows a way to its goal that may go through what trapped it before.
    fn leads_through_a_trap(&self, frame: &Frame<'_>, here: Location) -> bool {
        let scene = frame.level.scene(self.journey.entities());
        let going = (frame.goal, TrapPolicy::Enter);
        let choice = self
            .memory
            .choose(&self.journey.planner, &scene, here, going);
        matches!(choice, Choice::Follow(_))
    }

    /// A player in lava or slime that has only the places left that trapped it before says that it
    /// has no way, to go into them at once: it does not try all once more there first (NAV-6.23).
    fn hurry_into_traps(&self, frame: &Frame<'_>, here: Location) -> Option<Step> {
        let hurries = frame.level.map.areas.harm_at(frame.me.position) != Harm::None
            && self.trap_policy(Goal::Exit) == TrapPolicy::Avoid
            && self.has_way_into_a_trap(frame, here);
        hurries.then_some(Step::NoRoute)
    }

    /// The player goes through lava when nothing else leads on, or tries all once more (NAV-4.7,
    /// NAV-6.7).
    fn retry_everything(
        &mut self,
        &Frame { level, me, .. }: &Frame<'_>,
        here: Location,
    ) -> Option<Step> {
        let points = level.scene(self.journey.entities()).points_over(here.place);
        let now = level.world.time();
        let is_hemmed_in = !me.is_swimming && self.memory.retries.is_confined(&points, now);
        if let Some(command) = self.journey.cross_lava(level, me) {
            return Some(Step::Move(command));
        }
        let any = !is_hemmed_in && self.memory.retry_everything(level, &mut self.journey);
        any.then(|| Step::Move(UserCmd::default()))
    }

    /// The player has no way on, and knows where that was (NAV-6.12). It is not trapped yet while
    /// it has a way into what trapped it before (NAV-6.23).
    fn give_up(&mut self, frame: &Frame<'_>, here: Location) -> Step {
        let &Frame { level, goal, .. } = frame;
        let risk = match self.route_trap_policy(goal) {
            TrapPolicy::Avoid if self.has_way_into_a_trap(frame, here) => return Step::NoRoute,
            TrapPolicy::Avoid => Risk::NoReturn,
            TrapPolicy::Enter => Risk::Trap,
        };
        let scene = level.scene(self.journey.entities());
        let seen = |place| self.memory.seen.has_seen(place);
        let left = self.journey.planner.lengths(&scene, here, risk, seen);
        self.journey.planner.note_dead_end(left.into_keys());
        Step::NoRoute
    }

    /// The command of a player with no way on that is where an entity that moves comes to: it goes
    /// where none does, as from under a lift that would not come down on it, on the floor that it
    /// is on or else on another (NAV-6.18). `None` when it is there, or has no way there.
    fn move_out_of_the_way(&mut self, Frame { level, me, .. }: &Frame<'_>) -> Option<UserCmd> {
        let scene = level.scene(self.journey.entities());
        let is_clear = |at: Vec3| !scene.is_in_entity_path(at);
        let far = |at: &Vec3| (*at - me.position).length();
        let here = scene
            .place_at(me.position)
            .filter(|_| !is_clear(me.position));
        let clear = here.and_then(|here| {
            let points = scene.points_over(here).into_iter();
            points
                .filter(|&at| is_clear(at))
                .min_by(|a, b| far(a).total_cmp(&far(b)))
        });
        if let Some(Step::Move(command)) =
            clear.map(|at| self.journey.run_over_floor(level, me, at))
        {
            return Some(command);
        }
        let choose = |planner: &Planner, scene: &Scene<'_>, here: Location| {
            if !scene.is_in_entity_path(here.point) {
                return Choice::Arrived;
            }
            let is_clear = |there: Location| {
                let middle = scene.middle_of(there.place);
                there.place != here.place && middle.is_some_and(|at| !scene.is_in_entity_path(at))
            };
            // Into a trap when there is nowhere else, but not where it knows no way back from.
            let is_clear_trap = |there: Location| {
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
    fn route_may_open(&mut self, now: f64) -> bool {
        self.journey.has_temporarily_avoided(now)
            || (self
                .memory
                .activations
                .any_started_since(now - OPENING_WAIT)
                && !self.memory.retries.is_out_of_time(now))
    }

    /// The player looks about, when it is time to (NAV-5.2, NAV-6.1).
    fn look_about(&mut self, level: &Level<'_>, me: &Player) {
        self.journey.look(level, me);
        let place = level.scene(self.journey.entities()).place_at(me.position);
        if let Some(place) = place {
            self.journey.planner.note_position(place);
        }
        let new = self.memory.look(level, self.journey.entities(), me);
        self.journey.planner.goals.note_new_at(&new);
    }
}
