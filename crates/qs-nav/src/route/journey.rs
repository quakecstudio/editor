// SPDX-License-Identifier: GPL-3.0-or-later

//! A player on its way from one place to another (NAV-4).
//!
//! The planner finds a route from guesses that nobody has tried. The player tries each move in a
//! copy of the game just before it makes the move, from where it is then. So the prediction has
//! what a door or a lift does at that moment, and no move is tried that the player does not come
//! to.
//!
//! Implements NAV-4 and NAV-5.16.

use std::sync::Arc;

use qs_sim::{EdictNumber, Motion, UserCmd, World};
use qs_units::Vec3;

use crate::areas::{Location, PlaceId};
use crate::motion::level::Level;
use crate::motion::player::{AirSteering, MAX_FALL_TIME, Player};
use crate::motion::prediction::{MovePrediction, PredictionResult};
use crate::motion::travel::{TravelState, jumping};
use crate::moving::rests::MovingEntities;
use crate::moving::scene::Scene;
use crate::reachability::Reachability;
use crate::route::Step;
use crate::route::floor_run::FloorRun;
use crate::route::goals::Pursuit;
use crate::route::known_reachabilities::ReachabilityId;
use crate::route::planner::{Choice, Lead, Planner, Risk};
use crate::route::platform::{Platform, RideDecision};
use crate::route::recent::RecentTravels;

pub(crate) mod finding;

/// The most frames of predictions in one frame of the game (NAV-4.4). When they are used up, the
/// player stands and the prediction goes on in the next frame.
const PREDICTION_FRAMES: u8 = 24;
/// A move has failed when it takes this much longer than its prediction, in seconds.
const TRAVEL_TIME_MARGIN: f64 = 1.0;
/// How often a player looks round, in seconds.
pub(crate) const LOOK_INTERVAL: f64 = 0.1;

/// The move that the player is making.
#[derive(Clone)]
struct CurrentTravel {
    /// The number of the move. `None` for a move that is not among those the player knows: one back
    /// to a place (NAV-4.6), or one off an entity that is on its way.
    id: Option<ReachabilityId>,
    travel: TravelState,
    deadline: f64,
    /// The game at the end of the move's prediction. The next move is tried from there. `None`
    /// while that is being done.
    predicted_world: Option<Box<World>>,
}

impl CurrentTravel {
    /// Whether the move has taken `me` too long at the time of `scene`. A player in the air, or one
    /// that can no longer stop before lava, has longer, as it can do nothing better than go on
    /// (NAV-4.29).
    fn is_late(&self, scene: &Scene<'_>, me: &Player) -> bool {
        let now = scene.world.time();
        if now <= self.deadline {
            return false;
        }
        let extra = if me.is_in_the_air() || me.slides_into_lava(scene) {
            MAX_FALL_TIME
        } else {
            0.0
        };
        now > self.deadline + extra
    }
}

/// The move that the player will make next, while it is tried in a copy of the game.
#[derive(Clone)]
struct NextTravel {
    /// The number of the move, `None` as in [`CurrentTravel::id`].
    id: Option<ReachabilityId>,
    prediction: Box<MovePrediction>,
}

/// Gives what a player does next from the place it is at.
pub(crate) type Choose<'a> = &'a dyn Fn(&Planner, &Scene<'_>, Location) -> Choice;

/// Whether a player may make a move that ends the level (NAV-6.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExitPolicy {
    Allowed,
    Forbidden,
}

/// A player on its way round a level (NAV-4): the moves that it knows, those that failed it lately,
/// and the one that it is making.
#[derive(Clone)]
pub struct Journey {
    pub(crate) planner: Planner,
    /// What the player went to when it last chose.
    lead: Lead,
    recent: RecentTravels,
    current: Option<CurrentTravel>,
    next: Option<NextTravel>,
    /// How many moves back to a place have failed since the player was last at a place.
    failed_recoveries: usize,
    platform: Platform,
    /// What the player does in the air when it makes no move.
    air_steering: AirSteering,
    exit_policy: ExitPolicy,
    floor_run: FloorRun,
    /// How many more frames of predictions may run in this frame of the game.
    prediction_frames_left: u8,
    /// The moving entities that the player knows of, and when it looks for them again.
    entities: MovingEntities,
    next_look_time: f64,
}

impl Journey {
    /// A player that has just come into a level. `reachabilities` are the level's moves in the
    /// order of the places they start from, as
    /// [`LevelMap::reachabilities_for`](crate::LevelMap::reachabilities_for) gives them.
    #[must_use]
    pub fn new(reachabilities: Arc<[Reachability]>) -> Self {
        Self {
            planner: Planner::new(reachabilities),
            lead: Lead::New,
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

    /// Notes that the player has died and will be somewhere else. It forgets what it was doing.
    pub(crate) fn note_death(&mut self) {
        self.planner.goals.note_death();
        self.lead = Lead::New;
        self.current = None;
        self.recent.last = None;
        self.next = None;
        self.failed_recoveries = 0;
        self.platform.note_left();
        self.air_steering = AirSteering::NEW;
        self.floor_run = FloorRun::default();
    }

    /// Whether the player goes to what it has seen already, as nothing new is left.
    pub(crate) fn only_goes_to_seen(&self) -> bool {
        self.lead == Lead::Seen
    }

    /// Drops the move that the player is making. It has not failed (NAV-4.15).
    pub(crate) fn stop(&mut self) {
        self.current = None;
        self.next = None;
    }

    /// Looks where the entities of `level` are. When one is at a rest that is new to the player,
    /// this adds the moves to and from that rest. False when nothing is new (NAV-5.2, NAV-5.4).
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

    /// What the player of `level` does this frame to get to the point `to` (NAV-4.1).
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
            Choice::of(planner.route(scene, here, Risk::Slime, is_goal, |_| true))
        };
        match self.advance(&level, &me, &choose) {
            Some(command) => Step::Move(command),
            // The move that the player was making has just ended there.
            None if is_there => self.run_over_floor(&level, &me, to),
            None => Step::NoRoute,
        }
    }

    /// Begins a frame: lets predictions run again, and looks where the entities are when it is time
    /// to (NAV-5.2).
    pub(crate) fn look(&mut self, level: &Level<'_>, me: &Player) {
        self.prediction_frames_left = PREDICTION_FRAMES;
        let now = level.world.time();
        if now >= self.next_look_time {
            let scene = level.scene(&self.entities);
            let is_there =
                |at| scene.has_someone_near(at, Some(EdictNumber::new(level.id.edict())));
            self.planner.avoided.note_someone_left(now, is_there);
            // While there is something new, the player looks again in the next frame.
            if !self.note_new_rests(level, &me.motion) {
                self.next_look_time = now + LOOK_INTERVAL;
            }
        }
    }

    /// Sets whether the player may make a move that ends the level, from now on.
    pub(crate) const fn set_exit_policy(&mut self, level_end: ExitPolicy) {
        self.exit_policy = level_end;
    }

    /// Sets the point that the player is to stand at in the end, and the place of that point.
    pub(crate) const fn set_target(&mut self, target: Option<Location>) {
        self.planner.target = target;
    }

    /// Has the player look where the moving entities are in its next frame, without waiting for the
    /// time to.
    pub(crate) const fn look_now(&mut self) {
        self.next_look_time = 0.0;
    }

    /// The moving entities that the player knows of.
    pub(crate) const fn entities(&self) -> &MovingEntities {
        &self.entities
    }

    /// The command for this frame, of a player that asks `choose` for its next move at each place
    /// it comes to. `None` when `choose` gives none here (NAV-4.1).
    ///
    /// While the player makes one move, the next is tried from where the prediction of this one
    /// ended (NAV-4.4).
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
        // What the player tried as it swam does not take it off the thing that has picked it up
        // (NAV-5.16). A move without a number was tried to get off that thing (NAV-5.8).
        if me.platform.is_some() {
            self.next
                .take_if(|next| next.id.is_some() && next.prediction.began_in_water());
        }
        let ride = self.platform.note(me, level.world.time());
        if ride == RideDecision::GiveUp {
            return None;
        }
        // The next move was tried while the player made the last one. When that worked, the player
        // makes it at once, even when the entity under it sets off.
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
        // A player in the air plans again when it lands, and a player on an entity when it is
        // carried there. A move that was tried in the water goes on. At a wall in water the game
        // throws the player up and it falls back, again and again.
        if me.platform.is_some() || me.is_in_the_air() {
            self.next.take_if(|next| !next.prediction.began_in_water());
            self.continue_prediction(level);
            self.note_failed_prediction(level);
            let command = self.brake_or_ride(level, me);
            return Some(match ride {
                RideDecision::Jump => jumping(command),
                RideDecision::Stay | RideDecision::GetOff | RideDecision::GiveUp => command,
            });
        }
        // A player that is at the top of a jump hardly moves either, but is still in the air.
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

    /// The command of a player in the air or on a moving entity. A player that has been in the air
    /// for longer than a fall takes is held up, as by a wind. It then steers one way after another
    /// (NAV-4.11).
    fn brake_or_ride(&mut self, level: &Level<'_>, me: &Player) -> UserCmd {
        if me.platform.is_some() {
            self.air_steering = AirSteering::NEW;
            return me.wait_command();
        }
        let steers = self.air_steering.steer_command(level.world.time());
        steers.unwrap_or_else(|| me.brake_command(&level.map.areas))
    }

    /// The command of a player that the entity `edict` has carried off again before the player
    /// could get off (NAV-5.8). The player tries the moves off the entity from where it is now, and
    /// makes the first that works and leads on.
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

    /// The command of a player that can go on only through lava: it goes that way (NAV-4.7). `None`
    /// when there is another way, or none at all.
    pub(crate) fn cross_lava(&mut self, level: &Level<'_>, me: &Player) -> Option<UserCmd> {
        self.advance(level, me, &Planner::route_through_lava)
    }

    /// What the player does this frame to run to `to`, a point of the floor that it is on.
    pub(crate) fn run_over_floor(&mut self, level: &Level<'_>, me: &Player, to: Vec3) -> Step {
        self.floor_run
            .step(&mut self.planner, &self.entities, level, me, to)
    }

    /// The command that goes on with the move that the player is making. `None` when there is none,
    /// or when it has just been made or has failed.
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
        } else if current.is_late(&scene, me) || current.travel.has_left_floor(&scene, me) {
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

    /// Tries the moves that `choose` gives from where the player is in `level`, one after another.
    /// It stops when one works, or when no more frames of predictions may run. False when `choose`
    /// gives no move.
    fn predict_next(&mut self, level: &Level<'_>, choose: Choose<'_>) -> bool {
        loop {
            if self.next.is_none() && !self.begin_next(level, choose) {
                return false;
            }
            self.continue_prediction(level);
            let failed = self.note_failed_prediction(level);
            // Only in the next frame does the player know what to do about the entity in its way.
            let is_stopped =
                failed.is_some_and(|id| self.planner.avoided.was_blocked_by_entity(id));
            if is_stopped || self.next.is_some() {
                return true;
            }
        }
    }

    /// Begins to try the first move of the route that `choose` gives from where the player is in
    /// `level`. A player that is at no place, or at a place that no move leads from, tries a move
    /// back to a place (NAV-4.6). False when there is no move to try.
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
        self.planner.vitals = Some(me.vitals);
        let route = loop {
            match choose(&self.planner, &level.scene(&self.entities), here) {
                Choice::Follow(route) => {
                    self.failed_recoveries = 0;
                    let now = level.world.time();
                    if self.planner.goals.pursue(route.goal_place, now) == Pursuit::Continue {
                        self.lead = route.lead;
                        break route;
                    }
                    // The player has gone for that goal for too long. It leaves the goal alone now,
                    // and chooses again.
                }
                Choice::NoRoute if self.planner.reachabilities.from(place).next().is_none() => {
                    return self.begin_recovery(level, &me, Some(place));
                }
                Choice::Wait | Choice::Arrived | Choice::NoRoute => {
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

    /// Begins to try a move back to a place. `here` is where the player is, when no move leads from
    /// there. False when none is left to try. The next call begins with the nearest again.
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

    /// Begins to try `travel` in a copy of the game of `level`. `id` is the number of its move.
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

    /// When the prediction has failed, notes that and what it found out (NAV-4.3, NAV-4.5), and
    /// drops it. Gives the number of the move that failed.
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

    /// Runs the prediction until it ends, or until no more frames may run in this frame of the
    /// game.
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

    /// Begins to make the move whose prediction worked. `None` while the prediction still runs.
    fn start_travel(&mut self, level: &Level<'_>, me: &Player) -> Option<UserCmd> {
        self.next.as_ref()?.prediction.result?;
        let NextTravel { id, prediction } = self.next.take()?;
        // A move that is not among those the player knows was tried from where the player was.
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
