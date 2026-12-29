// SPDX-License-Identifier: GPL-3.0-or-later

//! A player that finds its way through a level that it does not know (NAV-6). It knows only the
//! places and entities that it has seen. It goes to the nearest thing that is new, until it sees a
//! way to its goal.
//!
//! Implements NAV-6.

use std::cell::Cell;
use std::collections::BTreeMap;

use qs_sim::UserCmd;
use qs_units::{Bounds, Vec3};

use crate::areas::water::Harm;
use crate::areas::{Location, PlaceId};
use crate::explore::Goal;
use crate::explore::activations::OPENING_WAIT;
use crate::explore::known_entity::WeaponRange;
use crate::explore::memory::Memory;
use crate::explore::navigator::activity::Activity;
use crate::motion::level::Level;
use crate::motion::player::Player;
use crate::motion::travel::DEEP_EDGE;
use crate::moving::ground::TOUCH_BELOW;
use crate::moving::rests::LEAVE_DELAY;
use crate::moving::scene::{Scene, points_along};
use crate::reachability::level_map::LevelMap;
use crate::route::Step;
use crate::route::journey::{ExitPolicy, Journey};
use crate::route::planner::{Choice, Planner, Risk, TravelFlags};

mod activity;

/// What a player decides by in one frame.
struct Frame<'a> {
    level: &'a Level<'a>,
    me: &'a Player,
    goal: Goal,
    /// The time since the last frame, in seconds.
    elapsed: f64,
}

/// A player that finds its way through a level that it does not know (NAV-6). [`Navigator::step`]
/// gives what it does in each frame to get to its [`Goal`].
#[derive(Clone)]
pub struct Navigator {
    journey: Journey,
    memory: Memory,
    activity: Option<Activity>,
    /// When [`Navigator::step`] was last called.
    last_step_time: f64,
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
    /// A player that has just come into the level of `map`. `me` is how the game moves it.
    #[must_use]
    pub fn new(map: &LevelMap, me: &Player) -> Self {
        Self {
            journey: Journey::new(map.reachabilities_for(&me.motion)),
            memory: Memory::default(),
            activity: None,
            last_step_time: 0.0,
        }
    }

    /// Sets how far the player's weapon reaches, from now on.
    pub const fn set_weapon_range(&mut self, range: WeaponRange) {
        self.memory.entities.weapon_range = range;
    }

    /// Notes that the player has died (NAV-6.12). It drops what it was doing, and wants the items
    /// again that it had. It still knows the level.
    pub fn note_death(&mut self) {
        self.journey.note_death();
        self.activity = None;
        self.memory.note_death(&mut self.journey.planner);
    }

    /// Notes that the level has begun again after the player died, with each entity where it was at
    /// first. The player uses again what moved something (NAV-6.36).
    pub fn note_restart(&mut self) {
        self.memory.note_restart();
    }

    /// Has the player stop where it stands, so that it can fight there. It drops the move that it was
    /// making, which has not failed. Gives the command that brakes, or `None` when the player cannot
    /// stop (NAV-4.15, NAV-4.26).
    pub fn stop(&mut self, level: Level<'_>) -> Option<UserCmd> {
        let me = level.player()?;
        let areas = &level.map.areas;
        let can_stop = me.on_ground
            && !me.is_swimming
            && me.platform.is_none()
            && areas.harm_at(me.position) == Harm::None
            && !me.slides_off(&level.scene(self.journey.entities()), DEEP_EDGE)
            && self.activity.is_none();
        can_stop.then(|| {
            self.journey.stop();
            me.brake_command(areas)
        })
    }

    /// Has the player look round without going anywhere (NAV-6.1). [`Navigator::step`] does this
    /// too.
    pub fn look(&mut self, level: Level<'_>) {
        if let Some(me) = level.player() {
            self.look_about(&level, &me);
        }
    }

    /// Whether nothing new is left that the player knows a way to, so that it goes to what it has seen
    /// already (NAV-6.31).
    #[must_use]
    pub fn only_goes_to_seen(&self) -> bool {
        self.journey.only_goes_to_seen()
    }

    /// Has the player try again what did nothing before, as if it had just found out that something
    /// works (NAV-6.5).
    pub const fn retry_failed(&mut self) {
        self.memory.retries.note_news();
        self.memory.look_now();
        self.journey.look_now();
    }

    /// The places from which a player touches something in `bounds`, with a point in each
    /// (NAV-6.3). These are on the world's floors, and on moving entities where they are now.
    #[must_use]
    pub fn touch_points(&self, level: Level<'_>, bounds: Bounds) -> BTreeMap<PlaceId, Vec3> {
        let scene = level.scene(self.journey.entities());
        scene.ground().touch_points(bounds, TOUCH_BELOW)
    }

    /// Whether a player can stand or swim at `point`, now or when a moving entity that it has seen
    /// is back there (NAV-6.19).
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

    /// The middles of the places on moving entities that are there now (NAV-5.3).
    pub fn places_on_moving_entities<'a>(
        &'a self,
        level: Level<'a>,
    ) -> impl Iterator<Item = Vec3> + 'a {
        let scene = level.scene(self.journey.entities());
        let places = self.journey.entities().places();
        places.filter_map(move |(place, _)| scene.middle_of(place))
    }

    /// How many places the player has seen, and how many cubes of the level it has been in.
    #[must_use]
    pub fn known(&self) -> (usize, usize) {
        (
            self.memory.seen.places().len(),
            self.memory.seen.visited_cell_count(),
        )
    }

    /// The middle of the place that is number `n` of those the player has seen (NAV-6.11). `None`
    /// when it has seen fewer, or when the place is not there now.
    #[must_use]
    pub fn place_seen(&self, level: Level<'_>, n: usize) -> Option<Vec3> {
        let &place = self.memory.seen.places().iter().nth(n)?;
        level.scene(self.journey.entities()).middle_of(place)
    }

    /// How far the player has to go to each of `points`, by the routes that it knows (NAV-6.9).
    /// This is the distance that it would run in the time. `None` for a point that it knows no way
    /// to that `flags` allow. The player looks round first.
    pub fn route_lengths(
        &mut self,
        level: Level<'_>,
        points: &[Vec3],
        flags: TravelFlags,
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
        let lengths = self.journey.planner.lengths(&scene, here, flags, |place| {
            self.memory.seen.has_seen(place)
        });
        let to = |&point: &Vec3| {
            let &(length, at) = lengths.get(&scene.place_at_any_rest(point)?)?;
            Some(length + (point - at).with_z(0.0).length())
        };
        points.iter().map(to).collect()
    }

    /// What the player does this frame to get to `goal` (NAV-6.2). [`Step::NoRoute`] when it has
    /// been everywhere that it can and has tried everything.
    ///
    /// The player goes on with what it is doing, or on its way. When neither gives a command, it
    /// does the first thing in the list at the end of this function that it can do where it is. A
    /// new kind of thing to do is a new method at its place in that list.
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
        if let Some(command) = self.get_out_from_under(&frame) {
            return Step::Move(command);
        }
        let command = self.continue_activity(&frame);
        // What the player has just set off counts when it chooses where to go (NAV-6.13).
        self.memory.note_activations(&level, &mut self.journey, &me);
        if let Some(command) = command.or_else(|| self.follow_route(&frame)) {
            return Step::Move(command);
        }
        // The player has nowhere to go from here, so it does something here.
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
            // The player may stand where the lift that it needs has to come down.
            .or_else(|| self.move_out_of_the_way(&frame).map(Step::Move))
            .or_else(|| self.wait_for_crusher(&frame, here))
            .or_else(|| self.wait_for_route(&frame))
            .or_else(|| self.retry_everything(&frame, here))
            .or_else(|| self.wait_for_motion(&frame))
            .unwrap_or_else(|| self.give_up(&frame, here))
    }

    /// Looks round, and takes in the goal.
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
        let target = match goal {
            Goal::Place(at) => {
                let place = level.scene(self.journey.entities()).place_at_any_rest(at);
                place.map(|place| Location { place, point: at })
            }
            Goal::Exit | Goal::Explore | Goal::ExploreEverything => None,
        };
        self.journey.set_target(target);
    }

    /// The command that takes the player toward what it goes to next. `None` when the player is
    /// there, or when there is nothing to go to.
    fn follow_route(
        &mut self,
        &Frame {
            level, me, goal, ..
        }: &Frame<'_>,
    ) -> Option<UserCmd> {
        let memory = &self.memory;
        let last_choice = Cell::new(None);
        let choose = |planner: &Planner, scene: &Scene<'_>, here| {
            let choice = memory.choose(planner, scene, here, goal);
            last_choice.set(Some(choice));
            choice
        };
        let command = self.journey.advance(level, me, &choose).or_else(|| {
            let waits = last_choice.get() == Some(Choice::Wait);
            waits.then(|| me.brake_command(&level.map.areas))
        })?;
        if let Some(reach) = self.journey.teleporting_reachability() {
            self.memory.entities.note_entered(reach);
        }
        Some(command)
    }

    /// Runs to the goal, when the goal is a point on the floor that the player is on.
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
            // In the next frame the player looks for what lets it by.
            Step::NoRoute => Step::Move(me.brake_command(&level.map.areas)),
            step => step,
        })
    }

    /// Tries again what did nothing before, or a teleporter that the player has not gone into
    /// (NAV-6.5, NAV-6.7).
    fn retry_after_news(&mut self, frame: &Frame<'_>) -> Option<Step> {
        let any = self.memory.retry_after_news(&mut self.journey, frame.goal);
        any.then(|| Step::Move(UserCmd::default()))
    }

    /// A player that could go on but for a crusher waits here until the crusher is past (NAV-6.37).
    fn wait_for_crusher(&mut self, frame: &Frame<'_>, here: Location) -> Option<Step> {
        let scene = frame.level.scene(self.journey.entities());
        let planner = &self.journey.planner;
        planner
            .is_held_up_by_crusher(&scene, here)
            .then(|| Step::Move(frame.me.brake_command(&frame.level.map.areas)))
    }

    /// A player that was sent to a place waits here while a way may open. When none may, it gives
    /// up, and so does a player that only explores.
    fn wait_for_route(&mut self, frame: &Frame<'_>) -> Option<Step> {
        match frame.goal {
            Goal::Exit | Goal::ExploreEverything => None,
            // The player has seen all there is, and may only have to wait for a door or a lift.
            Goal::Place(_) if self.route_may_open(frame.level.world.time()) => {
                Some(Step::Move(frame.me.brake_command(&frame.level.map.areas)))
            }
            Goal::Place(_) | Goal::Explore => Some(Step::NoRoute),
        }
    }

    /// A player that has tried everything waits here while a way may open (NAV-6.25).
    fn wait_for_motion(&mut self, frame: &Frame<'_>) -> Option<Step> {
        let now = frame.level.world.time();
        let activations = &self.memory.activations;
        let may_open = self.journey.planner.avoided.has_temporarily_avoided(now)
            || (activations.any_started_once_since(now - OPENING_WAIT)
                && !self.memory.retries.is_out_of_time(now));
        may_open.then(|| Step::Move(frame.me.brake_command(&frame.level.map.areas)))
    }

    /// Goes through lava when that is the only way, or tries everything once more (NAV-4.7,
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
            // It may die there, and is not to come back here soon after that
            // (NAV-6.29).
            if level.scene(self.journey.entities()).harm(here.place) != Harm::Kills {
                self.note_trapped(level, here);
            }
            return Some(Step::Move(command));
        }
        let any = !is_hemmed_in && self.memory.retry_everything(level, &mut self.journey);
        any.then(|| Step::Move(UserCmd::default()))
    }

    /// Gives up, and notes where the player was trapped (NAV-6.12).
    fn give_up(&mut self, &Frame { level, .. }: &Frame<'_>, here: Location) -> Step {
        self.note_trapped(level, here);
        Step::NoRoute
    }

    /// Notes that the player has no way on from the places that it can still get to from `here`
    /// (NAV-6.35).
    fn note_trapped(&mut self, level: &Level<'_>, here: Location) {
        let scene = level.scene(self.journey.entities());
        let seen = |place| self.memory.seen.has_seen(place);
        let left = self
            .journey
            .planner
            .lengths(&scene, here, TravelFlags::Slime, seen);
        self.memory.note_trapped_in(left.into_keys());
    }

    /// The command of a player that stands where a moving entity passes, as under a lift that
    /// cannot come down on it (NAV-6.18).
    fn move_out_of_the_way(&mut self, frame: &Frame<'_>) -> Option<UserCmd> {
        let from = frame.me.position;
        self.go_to_clear_point(frame, from, Risk::Return, |_, scene, at| {
            !scene.is_in_entity_path(at)
        })
    }

    /// The command of a player that has to get out of the way of an entity that moves now (NAV-4.19,
    /// NAV-4.30). The player leaves off what it does.
    fn get_out_from_under(&mut self, frame: &Frame<'_>) -> Option<UserCmd> {
        let me = frame.me;
        let is_clear = |planner: &Planner, scene: &Scene<'_>, at| {
            !planner.is_about_to_be_crushed(scene, at)
                && !planner.is_behind_crusher(scene, me.position, at)
        };
        let scene = frame.level.scene(self.journey.entities());
        if !self.journey.planner.has_to_leave(&scene, me.position) {
            return None;
        }
        // Turning round takes time too. So a player that is near the far side goes on.
        let run_on = me.velocity.with_z(0.0) * LEAVE_DELAY;
        let from = points_along(run_on)
            .map(|gone| me.position + gone)
            .take_while(|&at| !is_clear(&self.journey.planner, &scene, at))
            .last()
            .unwrap_or(me.position);
        let command = self.go_to_clear_point(frame, from, Risk::Slime, is_clear)?;
        self.activity = None;
        Some(command)
    }

    /// The command that takes the player to the point nearest `from` for which `is_clear` is true, on
    /// the same floor or on the next. `None` when it is at one, or knows no way.
    fn go_to_clear_point(
        &mut self,
        Frame { level, me, .. }: &Frame<'_>,
        from: Vec3,
        risk: Risk,
        is_clear_in: impl Fn(&Planner, &Scene<'_>, Vec3) -> bool,
    ) -> Option<UserCmd> {
        let scene = level.scene(self.journey.entities());
        let is_clear = |at: Vec3| is_clear_in(&self.journey.planner, &scene, at);
        let far = |at: &Vec3| (*at - from).length();
        let here = scene
            .place_at(me.position)
            .filter(|_| !is_clear(me.position));
        let clear = here.and_then(|here| {
            let points = scene.points_over(here).into_iter();
            let nearest = points
                .filter(|&at| is_clear(at))
                .min_by(|a, b| far(a).total_cmp(&far(b)))?;
            let known = &self.journey.planner.reachabilities;
            let mut moves = known.from(here).filter_map(|id| known.get(id));
            let is_nearer_off = moves.any(|reach| {
                reach.to != here && far(&reach.end) < far(&nearest) && is_clear(reach.end)
            });
            (!is_nearer_off).then_some(nearest)
        });
        if let Some(Step::Move(command)) =
            clear.map(|at| self.journey.run_over_floor(level, me, at))
        {
            return Some(command);
        }
        let choose = |planner: &Planner, scene: &Scene<'_>, here: Location| {
            if is_clear_in(planner, scene, here.point) {
                return Choice::Arrived;
            }
            let is_clear = |there: Location| {
                let middle = scene.middle_of(there.place);
                there.place != here.place
                    && middle.is_some_and(|at| is_clear_in(planner, scene, at))
            };
            let start = Location {
                point: here.point + (from - me.position),
                ..here
            };
            Choice::of(planner.route(scene, start, risk, is_clear, |_| true))
        };
        self.journey.advance(level, me, &choose)
    }

    /// Whether a way may open soon without help (NAV-6.18). It may when a move is kept out of
    /// routes only for a while, or when an entity set off a short time ago, as a lift that comes
    /// back.
    fn route_may_open(&mut self, now: f64) -> bool {
        self.journey.planner.avoided.has_temporarily_avoided(now)
            || (self
                .memory
                .activations
                .any_started_since(now - OPENING_WAIT)
                && !self.memory.retries.is_out_of_time(now))
    }

    /// Has the player look round, when it is time to (NAV-5.2, NAV-6.1).
    fn look_about(&mut self, level: &Level<'_>, me: &Player) {
        self.journey.look(level, me);
        let new = self.memory.look(level, self.journey.entities(), me);
        self.journey.planner.goals.note_new_at(&new);
    }
}
