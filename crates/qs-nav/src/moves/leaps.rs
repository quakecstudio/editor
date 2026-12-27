// SPDX-License-Identifier: GPL-3.0-or-later

//! The running jumps from an edge to the floors that they may land on (NAV-2.4).
//!
//! Implements NAV-2.4.

use std::collections::BTreeSet;

use qs_sim::{JUMP_SPEED, Motion, STEP_HEIGHT};
use qs_units::{Axis, DVec3};

use crate::areas::floor::Edge;
use crate::areas::landings::Landings;
use crate::areas::{OVER, PlaceId};
use crate::moves::proposed::Proposed;
use crate::moves::steps::OUT;
use crate::moves::{Lands, Move, Travel};
use crate::moving::ground::Ground;

/// How deep the floor drops at an edge that a player leaps from, unless there is lava past it: more
/// than a step, and what a player stands off its floor.
pub(crate) const DROP: f32 = STEP_HEIGHT + 1.0;
/// How far back from an edge a leap starts, to jump at the edge at a run.
const RUN: [f64; 4] = [40.0, 24.0, 10.0, 3.0];
/// The shortest leap: a shorter one is a step or a fall.
const LEAP_LEAST: f64 = 24.0;
/// The most leaps proposed from one point of an edge, the shortest first.
const LEAPS: usize = 14;
/// How far to a side of straight out from an edge a leap may go: half its length.
const LEAP_ASIDE: f64 = 0.5;
/// The points of a leap's flight at which it is looked whether the player fits there.
const FLIGHT_POINTS: u16 = 10;

impl Ground<'_> {
    /// Proposes the leaps from `edge` to `landings`, when there is a drop past it (NAV-2.4).
    pub(crate) fn leaps(
        &self,
        landings: &Landings,
        floor: PlaceId,
        edge: &Edge,
        motion: &Motion,
        found: &mut Proposed,
    ) {
        let past = (edge.at + edge.out * OUT.last().copied().unwrap_or(0.0)).to_f32();
        let over = past.with_z(past.z() + 1.0);
        if !self.fits(over) || !self.is_over_a_drop(edge.at.to_f32(), over, DROP + 1.0) {
            return;
        }
        let room = self.room_over(edge.at, motion);
        let mut leaps: Vec<(f64, PlaceId, Flight)> = Vec::new();
        for (landing, point) in landings.near(edge.at) {
            let way = (point - edge.at).with(Axis::Z, 0.0);
            let length = way.length();
            if landing == floor || length < LEAP_LEAST || way.dot(edge.out) < length * LEAP_ASIDE {
                continue;
            }
            if let Some(flight) = Flight::of(edge.at, point, room, motion) {
                leaps.push((length, landing, flight));
            }
        }
        leaps.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut reached = BTreeSet::new();
        leaps.retain(|&(_, landing, _)| reached.insert(landing));
        for (length, to, flight) in leaps.into_iter().take(LEAPS) {
            if !flight.is_clear(self) {
                continue;
            }
            let way = (flight.to - edge.at).with(Axis::Z, 0.0) * (1.0 / length);
            let run = RUN
                .iter()
                .find_map(|&run| Some((run, self.stands_by(floor, edge, run, way)?)));
            let Some((run, start)) = run else { continue };
            found.add(Move {
                from: floor,
                to,
                travel: Travel::Leap,
                start,
                end: flight.to.to_f32(),
                edge: DVec3::splat(run).to_f32().x(),
                lands: Lands::AtEnd,
            });
        }
    }
}

/// The flight of a running jump from one point to another.
struct Flight {
    from: DVec3,
    to: DVec3,
    /// How long it is in the air, in seconds.
    time: f64,
    gravity: f64,
    /// How high over the start it goes, and when it is there.
    highest: f64,
    turns: f64,
}

impl Flight {
    /// The flight with `room` over the start, `None` when a player at its top speed does not get
    /// there.
    fn of(from: DVec3, to: DVec3, room: f64, motion: &Motion) -> Option<Self> {
        let gravity = f64::from(motion.gravity);
        let up = f64::from(JUMP_SPEED);
        if gravity <= 0.0 {
            return None;
        }
        // A player that strikes the ceiling falls from there.
        let highest = (up * up / (2.0 * gravity)).min(room);
        let rise = to.z() - from.z();
        if highest < rise {
            return None;
        }
        let turns = (up - (up * up - 2.0 * gravity * highest).max(0.0).sqrt()) / gravity;
        let time = turns + (2.0 * (highest - rise) / gravity).sqrt();
        let across = (to - from).with(Axis::Z, 0.0).length();
        (across <= f64::from(motion.max_speed) * time).then_some(Self {
            from,
            to,
            time,
            gravity,
            highest,
            turns,
        })
    }

    /// How high it is over the start after `time`.
    fn height(&self, time: f64) -> f64 {
        if time < self.turns {
            f64::from(JUMP_SPEED) * time - self.gravity * time * time / 2.0
        } else {
            let falls = time - self.turns;
            self.highest - self.gravity * falls * falls / 2.0
        }
    }

    /// Whether the player fits all the way along it.
    fn is_clear(&self, ground: &Ground<'_>) -> bool {
        (1..FLIGHT_POINTS).all(|n| {
            let share = f64::from(n) / f64::from(FLIGHT_POINTS);
            let up = self.height(self.time * share);
            let along = self.from + (self.to - self.from) * share;
            let at = along.with(Axis::Z, self.from.z() + up + f64::from(OVER));
            ground.fits(at.to_f32())
        })
    }
}
