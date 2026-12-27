// SPDX-License-Identifier: GPL-3.0-or-later

//! A run over the floor that a player is on already, to a point on it, which needs no route
//! (NAV-3.10, NAV-4.13).
//!
//! Implements NAV-4.13.

use qs_sim::{STEP_HEIGHT, UserCmd};
use qs_units::Vec3;

use crate::motion::attempt::{RUN, SLIDES_OFF};
use crate::motion::level::Level;
use crate::motion::player::Player;
use crate::motion::sidestep::Sidestep;
use crate::moves::{Lands, Move, Travel};
use crate::moving::rests::MovingThings;
use crate::route::planner::Planner;

/// How long a player runs over a floor and comes no nearer before the run has failed, in seconds,
/// and how much nearer counts. One that it has not gone on with for `LEFT_OFF` seconds it has left
/// off.
const HELD_OFF: f64 = 2.0;

const NEARER: f32 = 8.0;

const LEFT_OFF: f64 = 0.2;

/// How near the place it goes to a player is there, across.
const THERE: f32 = 24.0;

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

/// A run over the floor that the player is on.
#[derive(Clone, Copy, Debug)]
struct Run {
    to: Vec3,
    /// How near to there it has come, and since when it has come no nearer.
    nearest: f32,
    since: f64,
    /// When it went on with it last.
    last: f64,
    /// Where a thing stopped it last.
    stopped: Vec3,
    /// How it goes round what holds it up (NAV-3.10).
    sidestep: Sidestep,
}

/// A player's run over a floor, while it makes one.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FloorRun {
    now: Option<Run>,
}

impl FloorRun {
    /// Runs over the floor that the player and the place are both on.
    pub(crate) fn step(
        &mut self,
        (planner, things): (&mut Planner, &MovingThings),
        level: &Level<'_>,
        me: &Player,
        to: Vec3,
    ) -> Step {
        let way = (to - me.at).with_z(0.0);
        // One that swims comes to its height too.
        let up = to.z() - me.at.z();
        let is_level = !me.swims || up.abs() <= STEP_HEIGHT;
        let is_over = way.length() < THERE;
        if is_over && is_level {
            self.now = None;
            return Step::Arrived;
        }
        if self.is_held_off((planner, things), level, me, to) {
            return Step::NoWay;
        }
        let mut sidestep = self.now.map_or(Sidestep::NEW, |run| run.sidestep);
        // One that slides the other way, as after a jump, stops first, and so does one that would
        // slide over an edge. One that goes round a thing may go away from its goal for that.
        let scene = level.scene(things);
        let slides_off = me.on_ground && scene.is_over_a_drop(me.at, me.slides_to(), SLIDES_OFF);
        let slides_back = me.velocity.dot(way) < 0.0 && !sidestep.is_held_up();
        if (slides_back || slides_off) && !me.is_at_rest() {
            return Step::Go(me.stops(&level.map.areas));
        }
        let is_let_by = || scene.moves_beside(me.at);
        let across = if is_over {
            UserCmd::default()
        } else {
            sidestep.command(me, way, is_let_by)
        };
        if let Some(run) = &mut self.now {
            run.sidestep = sidestep;
        }
        let up = if is_level { 0.0 } else { RUN.copysign(up) };
        Step::Go(UserCmd { up, ..across })
    }

    /// Whether the player, on its way over the floor to `to`, has come no nearer for long, as a
    /// shut door stands across. The run is then a move that has failed it (NAV-4.13).
    fn is_held_off(
        &mut self,
        (planner, things): (&mut Planner, &MovingThings),
        level: &Level<'_>,
        me: &Player,
        to: Vec3,
    ) -> bool {
        let now = level.world.time();
        let away = (to - me.at).length();
        let scene = level.scene(things);
        // One that it left off to do something else begins anew.
        let going_on = self.now.filter(|run| now - run.last < LEFT_OFF);
        // What it goes round is still in its way to somewhere else ahead, as to one that walks on.
        let is_ahead = |run: &Run| (run.to - me.at).with_z(0.0).dot(to - me.at) > 0.0;
        let ahead = going_on.filter(is_ahead);
        let sidestep = ahead.map_or(Sidestep::NEW, |run| run.sidestep);
        let mut run = going_on.filter(|run| run.to == to).unwrap_or(Run {
            to,
            last: now,
            nearest: f32::INFINITY,
            since: now,
            stopped: me.at,
            sidestep,
        });
        run.last = now;
        if away < run.nearest - NEARER {
            run.nearest = away;
            run.since = now;
        }
        if !scene.against(me.at).is_empty() {
            run.stopped = me.at;
        }
        let place = scene.place_at(me.at);
        if now - run.since < HELD_OFF {
            self.now = Some(run);
            return false;
        }
        self.now = None;
        let Some(place) = place else {
            return true;
        };
        let way = planner.run_over(place, to).unwrap_or_else(|| {
            planner.moves.add(Move {
                from: place,
                to: place,
                travel: Travel::Walk,
                start: me.at,
                end: to,
                edge: 0.0,
                lands: Lands::AtEnd,
            })
        });
        let scene = level.scene(things);
        planner
            .failed
            .note_stopped(&planner.moves, &scene, (way, run.stopped), now);
        true
    }
}
