// SPDX-License-Identifier: GPL-3.0-or-later

//! The leaps from an edge to the floors that they may land on (NAV-2.4). A leap is a running jump.
//!
//! Implements NAV-2.4.

use std::collections::BTreeSet;

use qs_sim::{JUMP_SPEED, Motion, STEP_HEIGHT};
use qs_units::{Axis, DVec3};

use crate::areas::floor::Edge;
use crate::areas::landings::{LandingPoint, Landings};
use crate::areas::{ABOVE_FLOOR, Location, PlaceId};
use crate::moving::ground::Ground;
use crate::reachability::proposed::Proposed;
use crate::reachability::steps::EDGE_OFFSETS;
use crate::reachability::{Reachability, TravelType};

/// A player leaps from an edge only where the floor drops by more than this, or where lava is past
/// the edge. It is a step, and a unit for how far a player stands off its floor.
pub(crate) const MIN_LEAP_DROP: f32 = STEP_HEIGHT + 1.0;
/// How far back from an edge the run for a leap may start.
const RUN_UPS: [f64; 4] = [40.0, 24.0, 10.0, 3.0];
/// The shortest leap. Anything shorter is a step or a fall.
const MIN_LEAP: f64 = 24.0;
/// The most leaps proposed from one point of an edge. The shortest are taken.
const MAX_LEAPS: usize = 14;
/// A leap goes at least this share of its length straight out from the edge.
const MAX_LEAP_SLOPE: f64 = 0.5;
/// How many points of a leap's flight are looked at, to see whether the player fits.
const FLIGHT_POINTS: u16 = 10;

impl Ground<'_> {
    /// Proposes the leaps from `edge` to `landings`, when there is a drop past the edge (NAV-2.4).
    pub(crate) fn leaps(
        &self,
        landings: &Landings,
        floor: PlaceId,
        edge: &Edge,
        motion: &Motion,
        found: &mut Proposed,
    ) {
        let past =
            (edge.point + edge.outward * EDGE_OFFSETS.last().copied().unwrap_or(0.0)).to_f32();
        let over = past.with_z(past.z() + 1.0);
        if !self.fits(over) || !self.is_over_a_drop(edge.point.to_f32(), over, MIN_LEAP_DROP + 1.0)
        {
            return;
        }
        let room = self.headroom(edge.point, motion);
        let mut leaps: Vec<(f64, PlaceId, Flight)> = Vec::new();
        for LandingPoint { place, position } in landings.near(edge.point) {
            let way = (position - edge.point).with(Axis::Z, 0.0);
            let length = way.length();
            if place == floor
                || length < MIN_LEAP
                || way.dot(edge.outward) < length * MAX_LEAP_SLOPE
            {
                continue;
            }
            if let Some(flight) = Flight::of(edge.point, position, room, motion) {
                leaps.push((length, place, flight));
            }
        }
        leaps.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut reached = BTreeSet::new();
        leaps.retain(|&(_, place, _)| reached.insert(place));
        for (length, to, flight) in leaps.into_iter().take(MAX_LEAPS) {
            if !flight.is_clear(self) {
                continue;
            }
            let way = (flight.to - edge.point).with(Axis::Z, 0.0) * (1.0 / length);
            let run = RUN_UPS
                .iter()
                .find_map(|&run| Some((run, self.stand_point_near_edge(floor, edge, run, way)?)));
            let Some((run, start)) = run else { continue };
            let from = Location {
                place: floor,
                point: start,
            };
            let to = Location {
                place: to,
                point: flight.to.to_f32(),
            };
            found.add(Reachability {
                takeoff: DVec3::splat(run).to_f32().x(),
                ..Reachability::new(TravelType::Leap, from, to)
            });
        }
    }
}

/// The path through the air of a running jump from one point to another.
struct Flight {
    from: DVec3,
    to: DVec3,
    /// How long the player is in the air, in seconds.
    duration: f64,
    gravity: f64,
    /// The most the player rises over the start, and then the time at which it is that high.
    max_height: f64,
    max_height_time: f64,
}

impl Flight {
    /// The flight from `from` to `to`. `None` when a player at top speed does not get there. The
    /// player can rise at most `room` before it strikes a ceiling.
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
            duration: time,
            gravity,
            max_height: highest,
            max_height_time: turns,
        })
    }

    /// How high the player is over the start after `time`.
    fn height(&self, time: f64) -> f64 {
        if time < self.max_height_time {
            f64::from(JUMP_SPEED) * time - self.gravity * time * time / 2.0
        } else {
            let falls = time - self.max_height_time;
            self.max_height - self.gravity * falls * falls / 2.0
        }
    }

    /// Whether the player fits all along the flight.
    fn is_clear(&self, ground: &Ground<'_>) -> bool {
        (1..FLIGHT_POINTS).all(|n| {
            let share = f64::from(n) / f64::from(FLIGHT_POINTS);
            let up = self.height(self.duration * share);
            let along = self.from + (self.to - self.from) * share;
            let at = along.with(Axis::Z, self.from.z() + up + f64::from(ABOVE_FLOOR));
            ground.fits(at.to_f32())
        })
    }
}
