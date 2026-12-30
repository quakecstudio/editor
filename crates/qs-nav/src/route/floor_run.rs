// SPDX-License-Identifier: GPL-3.0-or-later

//! A run over the floor that the player is on, to a point of that floor. Such a run needs no route
//! (NAV-3.10, NAV-4.13).
//!
//! Implements NAV-4.13 and NAV-4.19.

use qs_sim::{STEP_HEIGHT, UserCmd};
use qs_units::Vec3;

use crate::areas::Location;
use crate::motion::level::Level;
use crate::motion::player::Player;
use crate::motion::sidestep::Sidestep;
use crate::motion::travel::{DEEP_EDGE, RUN_COMMAND_SPEED};
use crate::moving::rests::MovingEntities;
use crate::reachability::{Reachability, TravelType};
use crate::route::Step;
use crate::route::planner::Planner;

/// A run fails when the player comes no nearer for `PROGRESS_TIMEOUT` seconds. Nearer means by
/// `PROGRESS_DISTANCE` at least. A run that the player has not gone on with for `RUN_EXPIRY`
/// seconds is forgotten.
const PROGRESS_TIMEOUT: f64 = 2.0;

const PROGRESS_DISTANCE: f32 = 8.0;

const RUN_EXPIRY: f64 = 0.2;

/// A player this near to its goal, across, has arrived.
const ARRIVAL_DISTANCE: f32 = 24.0;

/// A run over the floor that the player is on.
#[derive(Clone, Copy, Debug)]
struct Run {
    target: Vec3,
    /// The nearest to the target that the player has come, and when it last came nearer.
    nearest_distance: f32,
    progress_time: f64,
    /// When the player last went on with the run.
    last_time: f64,
    /// Where an entity last touched the player.
    stopped_at: Vec3,
    /// How the player goes round what blocks it (NAV-3.10).
    sidestep: Sidestep,
}

/// The run that a player makes over a floor, if it makes one.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FloorRun {
    current: Option<Run>,
}

impl FloorRun {
    /// What the player does this frame to run to `to`, a point of the floor that it is on.
    pub(crate) fn step(
        &mut self,
        planner: &mut Planner,
        entities: &MovingEntities,
        level: &Level<'_>,
        me: &Player,
        to: Vec3,
    ) -> Step {
        let scene = level.scene(entities);
        if me.slides_into_deadly_path(&scene) {
            return Step::Move(me.brake_command(&level.map.areas));
        }
        let way = (to - me.position).with_z(0.0);
        // A swimmer must come to the height of its goal too.
        let up = to.z() - me.position.z();
        let is_level = !me.is_swimming || up.abs() <= STEP_HEIGHT;
        let is_over = way.length() < ARRIVAL_DISTANCE;
        if is_over && is_level {
            self.current = None;
            return Step::Arrived;
        }
        // The crusher is past in a while (NAV-4.19).
        if planner.runs_before_crusher(&scene, me.position, to) {
            return Step::Move(me.brake_command(&level.map.areas));
        }
        if planner.runs_into_deadly_path(&scene, me.position, to)
            || self.is_blocked(planner, entities, level, me, to)
        {
            self.current = None;
            return Step::NoRoute;
        }
        let mut sidestep = self.current.map_or(Sidestep::NEW, |run| run.sidestep);
        // The player stops first when it slides away from its goal, as after a jump, or would slide
        // over an edge. A player that goes round something may move away from its goal for that.
        let slides_off = me.on_ground && me.slides_off(&scene, DEEP_EDGE);
        let slides_back = me.velocity.dot(way) < 0.0 && !sidestep.is_held_up();
        if (slides_back || slides_off) && !me.is_at_rest() {
            return Step::Move(me.brake_command(&level.map.areas));
        }
        let across = if is_over {
            UserCmd::default()
        } else {
            sidestep.command(&scene, me, way)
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

    /// Whether the player has come no nearer to `to` for a while, as when a shut door is in the
    /// way. The run is then noted as a move that failed (NAV-4.13).
    fn is_blocked(
        &mut self,
        planner: &mut Planner,
        entities: &MovingEntities,
        level: &Level<'_>,
        me: &Player,
        to: Vec3,
    ) -> bool {
        let now = level.world.time();
        let away = (to - me.position).length();
        let scene = level.scene(entities);
        // A run that the player left for something else begins anew.
        let going_on = self.current.filter(|run| now - run.last_time < RUN_EXPIRY);
        // When the target moves, as one that walks on, what the player goes round is still in its
        // way.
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
        let id = planner.failed_floor_run(place, to).unwrap_or_else(|| {
            let here = Location {
                place,
                point: me.position,
            };
            let there = Location { place, point: to };
            planner
                .reachabilities
                .add(Reachability::new(TravelType::Walk, here, there))
        });
        let scene = level.scene(entities);
        planner
            .avoided
            .note_stopped(&planner.reachabilities, &scene, id, run.stopped_at, &scene);
        true
    }
}
