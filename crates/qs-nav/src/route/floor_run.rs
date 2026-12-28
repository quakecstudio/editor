// SPDX-License-Identifier: GPL-3.0-or-later

//! A run over the floor that a player is on already, to a point on it, which needs no route
//! (NAV-3.10, NAV-4.13).
//!
//! Implements NAV-4.13.

use qs_sim::{STEP_HEIGHT, UserCmd};
use qs_units::Vec3;

use crate::motion::level::Level;
use crate::motion::player::Player;
use crate::motion::sidestep::Sidestep;
use crate::motion::travel::{DEEP_EDGE, RUN_COMMAND_SPEED};
use crate::moving::rests::MovingEntities;
use crate::reachability::{Landing, Reachability, TravelType};
use crate::route::planner::Planner;

/// How long a player runs over a floor and comes no nearer before the run has failed, in seconds,
/// and how much nearer counts. One that it has not gone on with for `LEFT_OFF` seconds it has left
/// off.
const PROGRESS_TIMEOUT: f64 = 2.0;

const PROGRESS_DISTANCE: f32 = 8.0;

const RUN_EXPIRY: f64 = 0.2;

/// How near the place it goes to a player is there, across.
const ARRIVAL_DISTANCE: f32 = 24.0;

/// What a player does next on its way (NAV-4.1).
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// It sends this command.
    Move(UserCmd),
    /// It has come to where it goes.
    Arrived,
    /// No route is left that it has not failed on lately.
    NoRoute,
}

/// A run over the floor that the player is on.
#[derive(Clone, Copy, Debug)]
struct Run {
    target: Vec3,
    /// How near to there it has come, and since when it has come no nearer.
    nearest_distance: f32,
    progress_time: f64,
    /// When it went on with it last.
    last_time: f64,
    /// Where an entity stopped it last.
    stopped_at: Vec3,
    /// How it goes round what holds it up (NAV-3.10).
    sidestep: Sidestep,
}

/// A player's run over a floor, while it makes one.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FloorRun {
    current: Option<Run>,
}

impl FloorRun {
    /// Runs over the floor that the player and the place are both on.
    pub(crate) fn step(
        &mut self,
        (planner, entities): (&mut Planner, &MovingEntities),
        level: &Level<'_>,
        me: &Player,
        to: Vec3,
    ) -> Step {
        let way = (to - me.position).with_z(0.0);
        // One that swims comes to its height too.
        let up = to.z() - me.position.z();
        let is_level = !me.is_swimming || up.abs() <= STEP_HEIGHT;
        let is_over = way.length() < ARRIVAL_DISTANCE;
        if is_over && is_level {
            self.current = None;
            return Step::Arrived;
        }
        if self.is_blocked((planner, entities), level, me, to) {
            return Step::NoRoute;
        }
        let mut sidestep = self.current.map_or(Sidestep::NEW, |run| run.sidestep);
        // One that slides the other way, as after a jump, stops first, and so does one that would
        // slide over an edge. One that goes round an entity may go away from its goal for that.
        let scene = level.scene(entities);
        let slides_off =
            me.on_ground && scene.is_over_a_drop(me.position, me.stopping_position(), DEEP_EDGE);
        let slides_back = me.velocity.dot(way) < 0.0 && !sidestep.is_held_up();
        if (slides_back || slides_off) && !me.is_at_rest() {
            return Step::Move(me.brake_command(&level.map.areas));
        }
        let is_let_by = || scene.has_motion_near(me.position);
        let across = if is_over {
            UserCmd::default()
        } else {
            sidestep.command(me, way, is_let_by)
        };
        if let Some(run) = &mut self.current {
            run.sidestep = sidestep;
        }
        let up = if is_level {
            0.0
        } else {
            RUN_COMMAND_SPEED.copysign(up)
        };
        Step::Move(UserCmd { up, ..across })
    }

    /// Whether the player, on its way over the floor to `to`, has come no nearer for long, as a
    /// shut door stands across. The run is then a move that has failed it (NAV-4.13).
    fn is_blocked(
        &mut self,
        (planner, entities): (&mut Planner, &MovingEntities),
        level: &Level<'_>,
        me: &Player,
        to: Vec3,
    ) -> bool {
        let now = level.world.time();
        let away = (to - me.position).length();
        let scene = level.scene(entities);
        // One that it left off to do something else begins anew.
        let going_on = self.current.filter(|run| now - run.last_time < RUN_EXPIRY);
        // What it goes round is still in its way to somewhere else ahead, as to one that walks on.
        let is_ahead =
            |run: &Run| (run.target - me.position).with_z(0.0).dot(to - me.position) > 0.0;
        let ahead = going_on.filter(is_ahead);
        let sidestep = ahead.map_or(Sidestep::NEW, |run| run.sidestep);
        let mut run = going_on.filter(|run| run.target == to).unwrap_or(Run {
            target: to,
            last_time: now,
            nearest_distance: f32::INFINITY,
            progress_time: now,
            stopped_at: me.position,
            sidestep,
        });
        run.last_time = now;
        if away < run.nearest_distance - PROGRESS_DISTANCE {
            run.nearest_distance = away;
            run.progress_time = now;
        }
        if !scene.entities_touching(me.position).is_empty() {
            run.stopped_at = me.position;
        }
        let place = scene.place_at(me.position);
        if now - run.progress_time < PROGRESS_TIMEOUT {
            self.current = Some(run);
            return false;
        }
        self.current = None;
        let Some(place) = place else {
            return true;
        };
        let way = planner.failed_floor_run(place, to).unwrap_or_else(|| {
            planner.reachabilities.add(Reachability {
                from: place,
                to: place,
                travel_type: TravelType::Walk,
                start: me.position,
                end: to,
                takeoff: 0.0,
                landing: Landing::Destination,
            })
        });
        let scene = level.scene(entities);
        planner
            .avoided
            .note_stopped(&planner.reachabilities, &scene, (way, run.stopped_at), now);
        true
    }
}
