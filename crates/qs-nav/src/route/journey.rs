// SPDX-License-Identifier: GPL-3.0-or-later

//! The way from one floor to another (NAV-4). A route is planned over moves that no one has tried,
//! and each is tried from where the player is, in a copy of the game as it is then, just before it
//! is made. So what a door or a lift does at that moment is in the prediction, and nothing is tried
//! that no one goes to make. Quake III keeps a player off a move that failed it for a while
//! (`BotAddToAvoidReach`).
//!
//! Implements NAV-4.

use std::sync::Arc;

use qs_sim::{EdictNumber, Motion, UserCmd, World};
use qs_units::Vec3;

use crate::areas::{Location, PlaceId};
use crate::motion::level::Level;
use crate::motion::player::{AirSteering, Player};
use crate::motion::prediction::{MovePrediction, PredictionResult};
use crate::motion::travel::TravelState;
use crate::moving::rests::MovingEntities;
use crate::moving::scene::Scene;
use crate::reachability::Reachability;
use crate::route::Step;
use crate::route::floor_run::FloorRun;
use crate::route::goals::Pursuit;
use crate::route::known_reachabilities::ReachabilityId;
use crate::route::planner::{Choice, Planner, Risk};
use crate::route::platform::{Platform, RideDecision};
use crate::route::recent::RecentTravels;

pub(crate) mod finding;

/// The most frames of predictions in a frame of the player's: past them it stands, and goes on with
/// the prediction in its next (NAV-4.4).
const PREDICTION_FRAMES: u8 = 24;
/// How much longer than its prediction a move may take before it has failed.
const TRAVEL_TIME_MARGIN: f64 = 1.0;
/// How often, in seconds, a player looks about, and where the entities that move are.
pub(crate) const LOOK_INTERVAL: f64 = 0.1;

/// A move being made, and when it has taken too long.
#[derive(Clone)]
struct CurrentTravel {
    /// The move's number, `None` for one that is not among the moves that the player knows: a move
    /// back to a place (NAV-4.6), or one off an entity that is on its way.
    id: Option<ReachabilityId>,
    travel: TravelState,
    deadline: f64,
    /// The game as the prediction of the move left it, from which the next is planned, but while
    /// that is being done.
    predicted_world: Option<Box<World>>,
}

/// The move that the player makes next, while it is tried in a copy of the game.
#[derive(Clone)]
struct NextTravel {
    /// The move's number, as [`CurrentTravel::id`] has it.
    id: Option<ReachabilityId>,
    prediction: Box<MovePrediction>,
}

/// What gives the way on from a place that a player comes to.
pub(crate) type Choose<'a> = &'a dyn Fn(&Planner, &Scene<'_>, Location) -> Choice;

/// Whether a player makes a move that ends the level (NAV-6.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExitPolicy {
    Allowed,
    Forbidden,
}

/// One player's way round a level (NAV-4): the moves of the level, those that have failed the
/// player lately, and the one it is making.
#[derive(Clone)]
pub struct Journey {
    pub(crate) planner: Planner,
    recent: RecentTravels,
    current: Option<CurrentTravel>,
    next: Option<NextTravel>,
    /// How many ways back to a place have failed since the player was last at one.
    failed_recoveries: usize,
    platform: Platform,
    /// What it does in the air with no move under way.
    air_steering: AirSteering,
    exit_policy: ExitPolicy,
    floor_run: FloorRun,
    /// How many frames of predictions it has left this frame.
    prediction_frames_left: u8,
    /// The entities that move, as the player has seen them, and when it looks again.
    entities: MovingEntities,
    next_look_time: f64,
}

impl Journey {
    /// A journey in a level that has `moves`, in the order of the places that they start from, as
    /// [`LevelMap::reachabilities_for`](crate::LevelMap::reachabilities_for) gives them.
    #[must_use]
    pub fn new(reachabilities: Arc<[Reachability]>) -> Self {
        Self {
            planner: Planner::new(reachabilities),
            recent: RecentTravels::default(),
            current: None,
            next: None,
            failed_recoveries: 0,
            platform: Platform::default(),
            air_steering: AirSteering::NEW,
            exit_policy: ExitPolicy::Forbidden,
            floor_run: FloorRun::default(),
            prediction_frames_left: 0,
            entities: MovingEntities::default(),
            next_look_time: 0.0,
        }
    }

    /// The player has died, and is about to be somewhere else: it leaves off what it was doing.
    pub(crate) fn note_death(&mut self) {
        self.planner.goals.note_death();
        self.current = None;
        self.recent.last = None;
        self.next = None;
        self.failed_recoveries = 0;
        self.platform.note_left();
        self.air_steering = AirSteering::NEW;
        self.floor_run = FloorRun::default();
    }

    /// Looks where the entities of `level` are, and adds the moves that come of what is new to
    /// those it goes by; false when nothing is new (NAV-5.2, NAV-5.4).
    fn note_new_rests(&mut self, level: &Level<'_>, motion: &Motion) -> bool {
        let areas = &level.map.areas;
        let Some(news) = self.entities.look(areas, level.world, level.progs) else {
            return false;
        };
        for reach in self.entities.new_reachabilities(areas, motion, &news) {
            self.planner.reachabilities.add(reach);
        }
        true
    }

    /// What the player of `level` does this frame to come to `to`, a place on one of its floors
    /// (NAV-4.1).
    pub fn step(&mut self, level: Level<'_>, to: Vec3) -> Step {
        let Some(me) = level.player() else {
            return Step::NoRoute;
        };
        self.look(&level, &me);
        let scene = level.scene(&self.entities);
        let goal = scene.place_at(to);
        let is_there = goal.is_some() && scene.place_at(me.position) == goal;
        if self.current.is_none() && is_there {
            return self.run_over_floor(&level, &me, to);
        }
        let choose = |planner: &Planner, scene: &Scene<'_>, here: Location| {
            if Some(here.place) == goal {
                return Choice::Arrived;
            }
            let is_goal = |there: Location| Some(there.place) == goal;
            Choice::of(planner.route(scene, here, Risk::NoReturn, is_goal, |_| true))
        };
        match self.advance(&level, &me, &choose) {
            Some(command) => Step::Move(command),
            // The move that it was making has just brought it there.
            None if is_there => self.run_over_floor(&level, &me, to),
            None => Step::NoRoute,
        }
    }

    /// Looks where the entities of the level are, a few times a second (NAV-5.2), and has its
    /// frame's share of predictions again.
    pub(crate) fn look(&mut self, level: &Level<'_>, me: &Player) {
        self.prediction_frames_left = PREDICTION_FRAMES;
        if level.world.time() >= self.next_look_time {
            // It looks again in the next frame while it finds something.
            if !self.note_new_rests(level, &me.motion) {
                self.next_look_time = level.world.time() + LOOK_INTERVAL;
            }
        }
    }

    /// Has the player make a move that ends the level from now on, or keep out of it.
    pub(crate) const fn set_exit_policy(&mut self, level_end: ExitPolicy) {
        self.exit_policy = level_end;
    }

    /// Has the player go to `stands`, a point and the place of that, from now on.
    pub(crate) const fn set_target(&mut self, target: Option<Location>) {
        self.planner.target = target;
    }

    /// Has the player look where the entities that move are at its next step, and not when it is
    /// time to.
    pub(crate) const fn look_now(&mut self) {
        self.next_look_time = 0.0;
    }

    /// The entities that move, as the player has seen them.
    pub(crate) const fn entities(&self) -> &MovingEntities {
        &self.entities
    }

    /// The command of a player that makes the moves that `choose` gives from each place it comes
    /// to, `None` when that gives it none from where it is (NAV-4.1). While it makes one it tries
    /// the next, from the game as the prediction of the one left it (NAV-4.4).
    pub(crate) fn advance(
        &mut self,
        level: &Level<'_>,
        me: &Player,
        choose: Choose<'_>,
    ) -> Option<UserCmd> {
        if let Some(command) = self.continue_travel(level, me) {
            self.platform.note_move();
            self.air_steering = AirSteering::NEW;
            let ahead = self
                .current
                .as_mut()
                .and_then(|current| current.predicted_world.take());
            if let Some(ahead) = ahead {
                let from = Level {
                    world: &ahead,
                    ..*level
                };
                self.predict_next(&from, choose);
                if let Some(current) = &mut self.current {
                    current.predicted_world = Some(ahead);
                }
            }
            return Some(command);
        }
        let ride = self.platform.note(me, level.world.time());
        if ride == RideDecision::GiveUp {
            return None;
        }
        // What it tried while it made the last move it makes at once, though what it is on sets
        // off.
        let can_be_made = |next: &NextTravel| {
            matches!(next.prediction.result, Some(PredictionResult::Reached(_)))
                && next.prediction.holds_for(me)
        };
        if me.platform.is_some()
            && self.next.as_ref().is_some_and(can_be_made)
            && let Some(command) = self.start_travel(level, me)
        {
            return Some(command);
        }
        if let Some(edict) = me.platform.filter(|_| ride == RideDecision::GetOff) {
            return Some(self.leave_platform(level, me, edict, choose));
        }
        // It plans from where it lands, or where it is taken. What it was trying in water goes on:
        // by a wall the game throws it up there and it falls back, again and again.
        if me.platform.is_some() || me.is_in_the_air() {
            self.next.take_if(|next| !next.prediction.began_in_water());
            self.continue_prediction(level);
            self.note_failed_prediction(level);
            return Some(self.brake_or_ride(level, me));
        }
        // At the top of its way up it hardly moves, and is in the air still.
        if me.on_ground || me.is_swimming {
            self.air_steering = AirSteering::NEW;
        }
        self.next.take_if(|next| !next.prediction.holds_for(me));
        if me.has_stopped() {
            let place = level.scene(&self.entities).place_at(me.position);
            self.recent
                .note_arrival(&mut self.planner, place, me.position, level.world.time());
        }
        if !self.predict_next(level, choose) {
            return None;
        }
        Some(
            self.start_travel(level, me)
                .unwrap_or_else(|| me.brake_command(&level.map.areas)),
        )
    }

    /// The command of a player in the air, or on an entity that moves. One that has been in the air
    /// for longer than a fall takes is held up there, as by a wind: it steers one way after another
    /// (NAV-4.11).
    fn brake_or_ride(&mut self, level: &Level<'_>, me: &Player) -> UserCmd {
        if me.platform.is_some() {
            self.air_steering = AirSteering::NEW;
            return me.wait_command();
        }
        let steers = self.air_steering.steer_command(level.world.time());
        steers.unwrap_or_else(|| me.brake_command(&level.map.areas))
    }

    /// The command of a player that the entity `edict` carries, and has set off with again before
    /// the player could leave it: it tries the moves off the entity from where that is now, and
    /// makes the first that can be made and has a way on (NAV-5.8).
    fn leave_platform(
        &mut self,
        level: &Level<'_>,
        me: &Player,
        edict: EdictNumber,
        choose: Choose<'_>,
    ) -> UserCmd {
        self.next
            .take_if(|next| next.id.is_some() || !next.prediction.holds_for(me));
        if self.next.is_none() {
            let scene = level.scene(&self.entities);
            let mut ways = scene.departures_now(edict, &me.motion);
            ways.retain(|reach| {
                let there = Location {
                    place: reach.to,
                    point: reach.end,
                };
                choose(&self.planner, &scene, there) != Choice::NoRoute
            });
            let way = self.failed_recoveries.checked_rem(ways.len());
            if let Some(&reach) = way.and_then(|way| ways.get(way)) {
                self.begin_prediction(level, None, TravelState::new(reach));
            }
        }
        self.continue_prediction(level);
        self.note_failed_prediction(level);
        self.start_travel(level, me)
            .unwrap_or_else(|| me.wait_command())
    }

    /// The command of a player that no route leads on for from where it is but through lava: it
    /// goes that way (NAV-4.7). `None` when another does, or none does.
    pub(crate) fn cross_lava(&mut self, level: &Level<'_>, me: &Player) -> Option<UserCmd> {
        self.advance(level, me, &Planner::route_through_lava)
    }

    /// Runs over the floor that the player and `to` are both on.
    pub(crate) fn run_over_floor(&mut self, level: &Level<'_>, me: &Player, to: Vec3) -> Step {
        self.floor_run
            .step(&mut self.planner, &self.entities, level, me, to)
    }

    /// The command that goes on with the move being made, `None` when there is none, or it is made
    /// or has failed.
    fn continue_travel(&mut self, level: &Level<'_>, me: &Player) -> Option<UserCmd> {
        let now = level.world.time();
        let current = self.current.as_mut()?;
        let scene = level.scene(&self.entities);
        if current.travel.is_made(&scene, me) {
            self.recent.last = current.id;
            self.planner
                .avoided
                .failures_by_place
                .remove(&current.travel.planned().to);
        } else if now > current.deadline {
            match current.id {
                Some(id) => self.planner.avoided.note_stopped(
                    &self.planner.reachabilities,
                    &scene,
                    id,
                    me.position,
                    now,
                ),
                None => self.failed_recoveries = self.failed_recoveries.saturating_add(1),
            }
        } else {
            return Some(current.travel.command(&scene, me));
        }
        self.current = None;
        None
    }

    /// Tries the moves that `choose` gives from the player's place in `level`, one after another,
    /// until one can be made or this frame's share of predictions is used up. False when `choose`
    /// gives none.
    fn predict_next(&mut self, level: &Level<'_>, choose: Choose<'_>) -> bool {
        loop {
            if self.next.is_none() && !self.begin_next(level, choose) {
                return false;
            }
            self.continue_prediction(level);
            let failed = self.note_failed_prediction(level);
            // What the player is to do about an entity in its way it knows only in the next frame.
            let is_stopped =
                failed.is_some_and(|id| self.planner.avoided.was_blocked_by_entity(id));
            if is_stopped || self.next.is_some() {
                return true;
            }
        }
    }

    /// Begins to try the first move of the route that `choose` gives from the player's place in
    /// `level`. A player that is at no place, or at one that no move leads from, tries a move back
    /// to a place (NAV-4.6). False when there is no move to try.
    fn begin_next(&mut self, level: &Level<'_>, choose: Choose<'_>) -> bool {
        let Some(me) = level.player() else {
            return false;
        };
        let Some(place) = level.scene(&self.entities).place_at(me.position) else {
            return self.begin_recovery(level, &me, None);
        };
        let here = Location {
            place,
            point: me.position,
        };
        self.planner.note_return_places(place);
        let route = loop {
            match choose(&self.planner, &level.scene(&self.entities), here) {
                Choice::Follow(route) => {
                    self.failed_recoveries = 0;
                    let now = level.world.time();
                    if self.planner.goals.pursue(route.goal_place, now) == Pursuit::Continue {
                        break route;
                    }
                    // The player leaves that goal alone from now on, and chooses again.
                }
                Choice::NoRoute if self.planner.reachabilities.from(place).next().is_none() => {
                    return self.begin_recovery(level, &me, Some(place));
                }
                Choice::Arrived | Choice::NoRoute => {
                    self.failed_recoveries = 0;
                    return false;
                }
            }
        };
        let Some(&reach) = self.planner.reachabilities.get(route.first) else {
            return false;
        };
        let target = self
            .planner
            .target
            .filter(|target| target.place == reach.to);
        let travel = TravelState::from_floor(reach).to_stand_at(target.map(|target| target.point));
        self.begin_prediction(level, Some(route.first), travel);
        self.next.is_some()
    }

    /// Begins to try a move back to a place, for a player at no place or at `here` that no move
    /// leads from. False when no place is near, and the player then begins again with the nearest.
    fn begin_recovery(&mut self, level: &Level<'_>, me: &Player, here: Option<PlaceId>) -> bool {
        let scene = level.scene(&self.entities);
        let back = scene.recovery_reachability(me.position, here, self.failed_recoveries);
        if let Some(reach) = back {
            self.begin_prediction(level, None, TravelState::new(reach));
        }
        if self.next.is_none() {
            self.failed_recoveries = 0;
        }
        self.next.is_some()
    }

    /// Begins to try `travel`, the move `id`, in a copy of the game of `level`.
    fn begin_prediction(
        &mut self,
        level: &Level<'_>,
        id: Option<ReachabilityId>,
        travel: TravelState,
    ) {
        let scene = level.scene(&self.entities);
        self.next = MovePrediction::new(travel, &scene, level.world.copy_to_try(), level.id).map(
            |prediction| NextTravel {
                id,
                prediction: Box::new(prediction),
            },
        );
    }

    /// Notes that the prediction under way has failed, when it has, and what it found (NAV-4.3,
    /// NAV-4.5). Gives the move that failed.
    fn note_failed_prediction(&mut self, level: &Level<'_>) -> Option<ReachabilityId> {
        let level_end = self.exit_policy;
        let failed = self.next.take_if(|next| match next.prediction.result {
            Some(PredictionResult::LevelEnd) => level_end == ExitPolicy::Forbidden,
            Some(
                PredictionResult::EndedAt(_)
                | PredictionResult::GameError
                | PredictionResult::NotPlaced,
            ) => true,
            Some(PredictionResult::Reached(_)) | None => false,
        });
        let NextTravel { id, prediction } = failed?;
        let Some(id) = id else {
            self.failed_recoveries = self.failed_recoveries.saturating_add(1);
            return None;
        };
        let after = Level {
            world: prediction.world(),
            ..*level
        };
        let at = prediction.at();
        let scene = after.scene(&self.entities);
        self.planner.avoided.note_stopped(
            &self.planner.reachabilities,
            &scene,
            id,
            at,
            level.world.time(),
        );
        self.note_destination(level, id, &prediction, |_| false);
        Some(id)
    }

    /// Goes on with the prediction under way until it is over or this frame's share is used up.
    fn continue_prediction(&mut self, level: &Level<'_>) {
        let scene = level.scene(&self.entities);
        let Some(NextTravel { prediction, .. }) = &mut self.next else {
            return;
        };
        while prediction.result.is_none() && self.prediction_frames_left > 0 {
            self.prediction_frames_left = self.prediction_frames_left.saturating_sub(1);
            prediction.run_frame(&scene);
        }
    }

    /// Begins to make the move whose prediction said that it can be made; `None` while that is not
    /// over.
    fn start_travel(&mut self, level: &Level<'_>, me: &Player) -> Option<UserCmd> {
        self.next.as_ref()?.prediction.result?;
        let NextTravel { id, prediction } = self.next.take()?;
        // One that is no move of the level's was tried from where the player was.
        let reach = *prediction.travel.planned();
        let mut attempt = if id.is_some() {
            TravelState::from_floor(reach).to_stand_at(prediction.travel.stand_point())
        } else {
            TravelState::new(reach)
        };
        let command = attempt.command(&level.scene(&self.entities), me);
        if let Some(id) = id {
            let now = level.world.time();
            self.recent
                .note_arrival(&mut self.planner, Some(reach.from), me.position, now);
            self.recent
                .note_set_out(&mut self.planner, id, now, me.position);
        }
        self.current = Some(CurrentTravel {
            id,
            travel: attempt,
            deadline: level.world.time() + prediction.time() + TRAVEL_TIME_MARGIN,
            predicted_world: Some(Box::new(prediction.into_world())),
        });
        Some(command)
    }
}
