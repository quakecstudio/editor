// SPDX-License-Identifier: GPL-3.0-or-later

//! The running jumps from an edge to the floors that they may land on (NAV-2.4).
//!
//! Implements NAV-2.4.

use std::collections::{BTreeSet, HashMap};

use qs_sim::{JUMP_SPEED, Motion, STEP_HEIGHT};
use qs_units::{Axis, DVec3};

use crate::areas::{Areas, PlaceId};
use crate::floor::{Edge, Floor};
use crate::ground::{Ground, OUT, OVER};
use crate::moves::{Lands, Move, Proposed, Travel};

/// How deep the floor drops at an edge that a player leaps from: more than a step, and what a player
/// stands off its floor.
pub(crate) const DROP: f32 = STEP_HEIGHT + 1.0;
/// How far back from an edge a leap starts, to jump at the edge at a run.
const RUN: [f64; 4] = [40.0, 24.0, 10.0, 3.0];
/// How wide a square of the index of the places a leap may land on is.
const SQUARE: f64 = 128.0;
/// How many squares off a leap may land.
const SQUARES: i32 = 3;
/// The shortest leap: a shorter one is a step or a fall.
const LEAP_LEAST: f64 = 24.0;
/// The most leaps proposed from one point of an edge, the shortest first.
const LEAPS: usize = 14;
/// How far to a side of straight out from an edge a leap may go: half its length.
const LEAP_ASIDE: f64 = 0.5;
/// The points of a leap's flight at which it is looked whether the player fits there.
const FLIGHT_POINTS: u16 = 10;

/// The places a leap may land on, by the square of the level they are in.
#[derive(Clone, Debug, Default)]
pub(crate) struct Landings {
    squares: HashMap<[i32; 2], Vec<(PlaceId, DVec3)>>,
}

impl Landings {
    /// The points of each floor that a leap may land on, but those under water, where a
    /// player swims and does not land.
    pub(crate) fn of<'f>(
        areas: &Areas,
        floors: impl Iterator<Item = (PlaceId, &'f Floor)>,
    ) -> Self {
        let mut squares: HashMap<[i32; 2], Vec<(PlaceId, DVec3)>> = HashMap::new();
        for (id, floor) in floors {
            for point in floor.landings() {
                if areas.swims(point.to_f32()) {
                    continue;
                }
                let square = squares.entry(square(point)).or_default();
                square.push((id, point));
            }
        }
        Self { squares }
    }

    /// Proposes the leaps from `edge`, when there is a drop past it (NAV-2.4).
    pub(crate) fn leaps(
        &self,
        ground: &Ground<'_>,
        floor: PlaceId,
        edge: &Edge,
        motion: &Motion,
        found: &mut Proposed,
    ) {
        let past = (edge.at + edge.out * OUT.last().copied().unwrap_or(0.0)).to_f32();
        let over = past.with_z(past.z() + 1.0);
        let drops = ground.fits(over) && ground.floor_under(over, DROP + 1.0).is_none();
        if !drops {
            return;
        }
        let room = ground.room_over(edge.at, motion);
        let mut leaps: Vec<(f64, PlaceId, Flight)> = Vec::new();
        let [x, y] = square(edge.at);
        for east in -SQUARES..=SQUARES {
            for north in -SQUARES..=SQUARES {
                let near = [x.saturating_add(east), y.saturating_add(north)];
                for &(landing, point) in self.squares.get(&near).into_iter().flatten() {
                    let way = (point - edge.at).with(Axis::Z, 0.0);
                    let length = way.length();
                    if landing == floor
                        || length < LEAP_LEAST
                        || way.dot(edge.out) < length * LEAP_ASIDE
                    {
                        continue;
                    }
                    if let Some(flight) = Flight::of(edge.at, point, room, motion) {
                        leaps.push((length, landing, flight));
                    }
                }
            }
        }
        leaps.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut reached = BTreeSet::new();
        leaps.retain(|&(_, landing, _)| reached.insert(landing));
        for (length, to, flight) in leaps.into_iter().take(LEAPS) {
            if !flight.is_clear(ground) {
                continue;
            }
            let way = (flight.to - edge.at).with(Axis::Z, 0.0) * (1.0 / length);
            let run = RUN
                .iter()
                .find_map(|&run| Some((run, ground.stands_by(floor, edge, run, way)?)));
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

fn square(point: DVec3) -> [i32; 2] {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a map's coordinates are far inside i32's range"
    )]
    let square = |part: f64| (part / SQUARE).floor() as i32;
    [square(point.x()), square(point.y())]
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
