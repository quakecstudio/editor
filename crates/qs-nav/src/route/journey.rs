// SPDX-License-Identifier: GPL-3.0-or-later

//! The way from one floor to another (NAV-4). A route is planned over moves that no one has tried,
//! and each is tried from where the player is, in a copy of the game as it is then, just before it
//! is made. So what a door or a lift does at that moment is in the prediction, and nothing is tried
//! that no one goes to make. Quake III keeps a player off a move that failed it for a while
//! (`BotAddToAvoidReach`).
//!
//! Implements NAV-4.

use std::collections::BTreeMap;
use std::sync::Arc;

use qs_sim::{EdictNumber, Motion, UserCmd, World};
use qs_units::Vec3;

use crate::areas::PlaceId;
use crate::areas::water::Harm;
use crate::motion::level::Level;
use crate::motion::player::{AirSteering, Player};
use crate::motion::prediction::{MovePrediction, PredictionResult};
use crate::motion::travel::TravelState;
use crate::moving::rests::MovingEntities;
use crate::moving::scene::Scene;
use crate::reachability::Reachability;
use crate::route::avoided::Blockage;
use crate::route::floor_run::{FloorRun, Step};
use crate::route::goals::Pursuit;
use crate::route::known_reachabilities::ReachabilityId;
use crate::route::planner::{Choice, Location, Planner, Risk, Route};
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
    /// The move's place among those the player goes by, `None` for one back to a place (NAV-4.6).
    reachability: Option<ReachabilityId>,
    travel: TravelState,
    deadline: f64,
    /// The game as the prediction of the move left it, from which the next is planned, but while
    /// that is being done.
    predicted_world: Option<Box<World>>,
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
    /// Where it set out for from the last place that does it no harm, until it is at such a place
    /// again.
    last_destination: Option<PlaceId>,
    /// The prediction of the move that it makes next, by that move's place in `reachabilities` as
    /// [`CurrentTravel`] has it.
    prediction: Option<(Option<ReachabilityId>, Box<MovePrediction>)>,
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
            last_destination: None,
            prediction: None,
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
        self.current = None;
        self.last_destination = None;
        self.recent.last = None;
        self.prediction = None;
        self.failed_recoveries = 0;
        self.platform.note_left();
        self.air_steering = AirSteering::NEW;
        self.floor_run = FloorRun::default();
    }

    /// The level has killed the player at `at` in `level` (NAV-6.23): on a floor by what is there, and in a
    /// liquid or in the air on its way to where it last set out for. What it did in lava was to get
    /// out.
    pub(crate) fn note_killed_by_level(&mut self, level: &Level<'_>, at: Option<Vec3>) {
        let scene = level.scene(&self.entities);
        // A floor may be only partly in a liquid.
        let stood = at.and_then(|point| {
            let place = scene.place_at(point)?;
            Some((Location { place, point }, scene.areas.harm_at(point)))
        });
        match stood {
            Some((there, Harm::None)) => self.planner.note_deadly_place(there.place),
            Some((there, Harm::Hurts)) => {
                self.planner.note_deadly_pool(&scene, there);
                self.note_deadly_destination();
            }
            Some((_, Harm::Kills)) | None => self.note_deadly_destination(),
        }
    }

    /// The player has come to where it set out for, or to another place, when it stands or swims
    /// where nothing harms it, on the world or on an entity that carries it.
    fn note_safe_arrival(&mut self, level: &Level<'_>, me: &Player) {
        let scene = level.scene(&self.entities);
        let is_safe = (me.on_ground || me.is_swimming)
            && scene.areas.harm_at(me.position) == Harm::None
            && scene.place_at(me.position).is_some();
        self.last_destination.take_if(|_| is_safe);
    }

    /// The player is no more on its way to where it last set out for.
    pub(crate) const fn forget_destination(&mut self) {
        self.last_destination = None;
    }

    /// The level killed the player before it came to where it had set out for.
    fn note_deadly_destination(&mut self) {
        if let Some(place) = self.last_destination {
            self.planner.note_deadly_place(place);
        }
    }

    /// Has the moves that it gave up in its routes again (NAV-4.3); false when it gave none up.
    pub(crate) fn retry_given_up(&mut self) -> bool {
        self.planner.avoided.retry_given_up()
    }

    /// Whether a move that is kept out of its routes at `now` comes back into them by itself
    /// (NAV-4.3).
    pub(crate) fn has_temporarily_avoided(&mut self, now: f64) -> bool {
        self.planner.avoided.has_temporarily_avoided(now)
    }

    /// The entities that stopped the player in the moves that it means to make again, by their
    /// edicts, with the last time that each did (NAV-6.13).
    pub(crate) fn stopped_by(&self, now: f64) -> BTreeMap<EdictNumber, Blockage> {
        self.planner.avoided.stopped_by(now)
    }

    /// Has the moves that `entity` stopped, and that are not given up, in its routes again, as that
    /// set off at `opened`.
    pub(crate) fn note_entity_started(&mut self, entity: EdictNumber, opened: f64) {
        self.planner.avoided.note_entity_started(entity, opened);
    }

    /// Has the moves that `entity` stopped in its routes again, given up or not, as the player has
    /// set it off at `opened` by what it used.
    pub(crate) fn note_entity_activated(&mut self, entity: EdictNumber, opened: f64) {
        self.planner.avoided.note_entity_activated(entity, opened);
    }

    /// Has all the moves that `entity` stopped in its routes again, given up or not, as the player
    /// has found out that it moves.
    pub(crate) fn note_movable(&mut self, entity: EdictNumber) {
        self.planner.avoided.note_movable(entity);
    }

    /// Looks where the entities of `level` are, and adds the moves that come of what is new to
    /// those it goes by; false when nothing is new (NAV-5.2, NAV-5.4).
    fn note_new_rests(&mut self, level: &Level<'_>, motion: &Motion) -> bool {
        let areas = &level.map.areas;
        let Some(news) = self.entities.look(areas, level.world, level.progs) else {
            return false;
        };
        for reach in self.entities.reachabilities_of_news(areas, motion, &news) {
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
            Choice::of(planner.route(scene, here, Risk::Trap, is_goal, |_| true))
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
    pub(crate) const fn set_target(&mut self, stands: Option<(PlaceId, Vec3)>) {
        self.planner.target = stands;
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
        self.note_safe_arrival(level, me);
        let ride = self.platform.note(me, level.world.time());
        if ride == RideDecision::GiveUp {
            return None;
        }
        // What it tried while it made the last move it makes at once, though what it is on sets
        // off.
        let goes_on = |(_, prediction): &(Option<ReachabilityId>, Box<MovePrediction>)| {
            matches!(prediction.result, Some(PredictionResult::Reached(_)))
                && prediction.holds_for(me)
        };
        if me.platform.is_some()
            && self.prediction.as_ref().is_some_and(goes_on)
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
            self.prediction
                .take_if(|(_, prediction)| !prediction.began_in_water());
            self.continue_prediction(level);
            self.note_failed_prediction(level);
            return Some(self.brake_or_ride(level, me));
        }
        // At the top of its way up it hardly moves, and is in the air still.
        if me.on_ground || me.is_swimming {
            self.air_steering = AirSteering::NEW;
        }
        self.prediction
            .take_if(|(_, prediction)| !prediction.holds_for(me));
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
        self.prediction
            .take_if(|(way, prediction)| way.is_some() || !prediction.holds_for(me));
        if self.prediction.is_none() {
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
            self.prediction = way
                .and_then(|way| ways.get(way).copied())
                .and_then(|reach| {
                    MovePrediction::new(
                        TravelState::new(reach),
                        &scene,
                        level.world.copy_to_try(),
                        level.id,
                    )
                })
                .map(|prediction| (None, Box::new(prediction)));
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
            .step((&mut self.planner, &self.entities), level, me, to)
    }

    /// The command that goes on with the move being made, `None` when there is none, or it is made
    /// or has failed.
    fn continue_travel(&mut self, level: &Level<'_>, me: &Player) -> Option<UserCmd> {
        let now = level.world.time();
        let current = self.current.as_mut()?;
        let scene = level.scene(&self.entities);
        if current.travel.is_made(&scene, me) {
            self.recent.last = current.reachability;
            self.planner
                .avoided
                .failures_by_place
                .remove(&current.travel.planned().to);
        } else if now > current.deadline {
            match current.reachability {
                Some(way) => self.planner.avoided.note_stopped(
                    &self.planner.reachabilities,
                    &scene,
                    (way, me.position),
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

    /// Tries the moves that `choose` gives from the player's place in `level` until one can be made
    /// or this frame's share is used up; false when `choose` gives none.
    fn predict_next(&mut self, level: &Level<'_>, choose: Choose<'_>) -> bool {
        loop {
            if self.prediction.is_none() {
                let scene = level.scene(&self.entities);
                let Some(me) = Player::of(level.world, level.progs, level.id) else {
                    return false;
                };
                let place = scene.place_at(me.position);
                if let Some(here) = place {
                    self.planner.note_return_places(here);
                }
                let choice = place.map(|place| {
                    choose(
                        &self.planner,
                        &scene,
                        Location {
                            place,
                            point: me.position,
                        },
                    )
                });
                let is_cut_off = || {
                    place
                        .is_some_and(|here| self.planner.reachabilities.from(here).next().is_none())
                };
                let (way, attempt) = match choice {
                    Some(Choice::Follow(Route {
                        first: way,
                        goal_place: sets_out_for,
                    })) => {
                        self.failed_recoveries = 0;
                        // It chooses again, with that left alone.
                        let now = level.world.time();
                        if self.planner.goals.pursue(sets_out_for, now) == Pursuit::GiveUp {
                            continue;
                        }
                        let reach = self.planner.reachabilities.get(way).copied();
                        let stand = |reach: &Reachability| {
                            let goal = self.planner.target.filter(|(place, _)| *place == reach.to);
                            goal.map(|(_, at)| at)
                        };
                        let attempt = reach
                            .map(|reach| TravelState::from_floor(reach).to_stand_at(stand(&reach)));
                        (Some(way), attempt)
                    }
                    Some(Choice::NoRoute) if is_cut_off() => {
                        let back =
                            scene.recovery_reachability(me.position, place, self.failed_recoveries);
                        (None, back.map(TravelState::new))
                    }
                    Some(Choice::Arrived | Choice::NoRoute) => {
                        self.failed_recoveries = 0;
                        return false;
                    }
                    None => {
                        let back =
                            scene.recovery_reachability(me.position, None, self.failed_recoveries);
                        (None, back.map(TravelState::new))
                    }
                };
                self.prediction = attempt
                    .and_then(|attempt| {
                        MovePrediction::new(attempt, &scene, level.world.copy_to_try(), level.id)
                    })
                    .map(|prediction| (way, Box::new(prediction)));
            }
            if self.prediction.is_none() {
                self.failed_recoveries = 0;
                return false;
            }
            self.continue_prediction(level);
            let failed = self.note_failed_prediction(level);
            // What it is to do about an entity in its way it knows only in the next frame.
            let is_stopped =
                failed.is_some_and(|way| self.planner.avoided.was_blocked_by_entity(way));
            if is_stopped || self.prediction.is_some() {
                return true;
            }
        }
    }

    /// Notes that the prediction under way has failed, when it has, and what it found (NAV-4.3,
    /// NAV-4.5). Gives the move that failed.
    fn note_failed_prediction(&mut self, level: &Level<'_>) -> Option<ReachabilityId> {
        let level_end = self.exit_policy;
        let failed = self
            .prediction
            .take_if(|(_, prediction)| match prediction.result {
                Some(PredictionResult::LevelEnd) => level_end == ExitPolicy::Forbidden,
                Some(
                    PredictionResult::EndedAt(_)
                    | PredictionResult::GameError
                    | PredictionResult::NotPlaced,
                ) => true,
                Some(PredictionResult::Reached(_)) | None => false,
            });
        let (way, prediction) = failed?;
        let Some(way) = way else {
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
            (way, at),
            level.world.time(),
        );
        self.note_destination(level, way, &prediction, |_| false);
        Some(way)
    }

    /// Goes on with the prediction under way until it is over or this frame's share is used up.
    fn continue_prediction(&mut self, level: &Level<'_>) {
        let scene = level.scene(&self.entities);
        let Some((_, prediction)) = &mut self.prediction else {
            return;
        };
        while prediction.result.is_none() && self.prediction_frames_left > 0 {
            self.prediction_frames_left = self.prediction_frames_left.saturating_sub(1);
            prediction.go_on(&scene);
        }
    }

    /// Begins to make the move whose prediction said that it can be made; `None` while that is not
    /// over.
    fn start_travel(&mut self, level: &Level<'_>, me: &Player) -> Option<UserCmd> {
        self.prediction.as_ref()?.1.result?;
        let (way, prediction) = self.prediction.take()?;
        // One that is no move of the level's was tried from where the player was.
        let reach = *prediction.travel.planned();
        let mut attempt = if way.is_some() {
            TravelState::from_floor(reach).to_stand_at(prediction.travel.stands_at())
        } else {
            TravelState::new(reach)
        };
        let scene = level.scene(&self.entities);
        let command = attempt.command(&scene, me);
        if scene.areas.harm_at(me.position) == Harm::None {
            // No route into a trap goes into lava. A move into a teleporter ends where it starts
            // while it is not known to lead to another place, as one out of the level never is.
            let is_known = reach.to != reach.from && scene.harm(reach.to) != Harm::Kills;
            self.last_destination = is_known.then_some(reach.to);
        }
        if let Some(way) = way {
            let now = level.world.time();
            self.recent
                .note_arrival(&mut self.planner, Some(reach.from), me.position, now);
            self.recent
                .note_set_out(&mut self.planner, way, now, me.position);
        }
        self.current = Some(CurrentTravel {
            reachability: way,
            travel: attempt,
            deadline: level.world.time() + prediction.time() + TRAVEL_TIME_MARGIN,
            predicted_world: Some(Box::new(prediction.into_world())),
        });
        Some(command)
    }
}
