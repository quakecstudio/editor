// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves that may lead from one floor to another (NAV-2), proposed out over the edges of each
//! floor, as Quake III links its areas by the edges of their ground faces
//! (`AAS_Reachability_Step_Barrier_WaterJump_WalkOffLedge`, `AAS_Reachability_Jump`). A move
//! proposed is no more than a guess: the game says whether it can be made (NAV-3).
//!
//! Implements NAV-2.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use qs_sim::{Motion, STEP_HEIGHT};
use qs_units::{Axis, Bounds, DVec3, Vec3};

use crate::areas::{Areas, PlaceId};
use crate::floor::{Edge, Floor};
use crate::ground::Ground;
use crate::journey::{RIDE_COST, RUNS};

/// How high a ledge a player jumps onto: what [`JUMP_SPEED`] under id's gravity rises, 45.6, less
/// what the game's frames take off it.
pub(crate) const JUMP_RISE: f32 = 45.0;
/// The length of the parts of an edge of a thing that are looked at for whether a player fits
/// there, and the most of them.
const PART: f64 = 4.0;
const MOST_PARTS: u32 = 256;
/// How far back from an edge a move starts, the farthest first that is over the same floor.
pub(crate) const BACK: [f64; 3] = [12.0, 4.0, 1.0];
/// The most moves of one kind one way between two floors.
const WAYS: usize = 3;
/// How far apart, at least, the starts of two of them are.
const APART: f32 = 16.0;
/// What a move is taken to cost, in milliseconds besides its length, by how likely it is to fail.
const STEP_COST: u32 = 20;
const JUMP_COST: u32 = 300;
const LEAP_COST: u32 = 900;
/// Milliseconds in a second.
const MILLIS: f32 = 1000.0;

/// How a player makes a move (NAV-2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Travel {
    /// It runs there, up or down a step at most.
    Walk,
    /// It jumps onto a ledge.
    Jump,
    /// It runs off an edge.
    Fall,
    /// It jumps across a gap at a run.
    Leap,
    /// It swims.
    Swim,
    /// It climbs out of a liquid over a rim.
    ClimbOut,
    /// It stands on a thing that takes it there.
    Ride,
}

impl Travel {
    /// How a player gets over an edge to a floor that is up by `rise`, `None` past a jump's reach
    /// (NAV-2.1).
    pub(crate) fn over_edge(rise: f32) -> Option<Self> {
        if rise > JUMP_RISE {
            None
        } else if rise > STEP_HEIGHT {
            Some(Self::Jump)
        } else if rise < -STEP_HEIGHT {
            Some(Self::Fall)
        } else {
            Some(Self::Walk)
        }
    }
}

/// Where a player that makes a move comes to rest (NAV-4.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lands {
    /// At the move's end.
    AtEnd,
    /// Where something took it that it met on the way, a lift or a teleporter.
    Elsewhere,
}

/// A move from one floor to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    /// The floor it starts on.
    pub from: PlaceId,
    /// The floor it goes to.
    pub to: PlaceId,
    /// How it is made.
    pub travel: Travel,
    /// Where the player's origin is as it starts.
    pub start: Vec3,
    /// Where it is once the move is made.
    pub end: Vec3,
    /// How far along the way from the start a leap leaves the ground.
    pub edge: f32,
    /// Where the player comes to rest.
    pub lands: Lands,
}

impl Move {
    /// How far it goes across.
    #[must_use]
    pub fn across(&self) -> f32 {
        (self.end - self.start).with_z(0.0).length()
    }

    fn heading(&self) -> Heading {
        let way = self.end - self.start;
        match (
            way.x().abs() >= way.y().abs(),
            way.x() >= 0.0,
            way.y() >= 0.0,
        ) {
            (true, true, _) => Heading::East,
            (true, false, _) => Heading::West,
            (false, _, true) => Heading::North,
            (false, _, false) => Heading::South,
        }
    }

    /// Whether the player's middle goes through `bounds` on the way, when it walks or swims
    /// straight to the end (NAV-4.10). Its box may touch them at a place from which it goes away
    /// from them.
    pub(crate) fn is_through(&self, bounds: Bounds) -> bool {
        if !matches!(self.travel, Travel::Walk | Travel::Swim) {
            return false;
        }
        let low = (bounds.mins() - self.start).get();
        let high = (bounds.maxs() - self.start).get();
        let way = (self.end - self.start).get();
        // The part of the way in which it is between the sides along each axis.
        let mut part = [0.0_f32, 1.0];
        for ((low, high), way) in low.into_iter().zip(high).zip(way) {
            if way.abs() < f32::EPSILON {
                if low >= 0.0 || high <= 0.0 {
                    return false;
                }
                continue;
            }
            let [one, other] = [low / way, high / way];
            part = [part[0].max(one.min(other)), part[1].min(one.max(other))];
        }
        part[0] < part[1]
    }

    /// How long it is taken to take, in milliseconds, with what it may cost to fail (NAV-4.2).
    pub(crate) fn cost(&self) -> u32 {
        let runs = running(self.across());
        let taken = match self.lands {
            Lands::AtEnd => 0,
            Lands::Elsewhere => RIDE_COST,
        };
        runs.saturating_add(taken)
            .saturating_add(match self.travel {
                Travel::Walk | Travel::Fall | Travel::Swim => STEP_COST,
                Travel::Jump | Travel::ClimbOut => JUMP_COST,
                Travel::Leap => LEAP_COST,
                Travel::Ride => RIDE_COST,
            })
    }
}

/// How many parts no longer than `part` an edge `length` long has, at most [`MOST_PARTS`].
fn points_every(length: f64, part: f64) -> u32 {
    (1..MOST_PARTS)
        .find(|&parts| f64::from(parts) * part >= length)
        .unwrap_or(MOST_PARTS)
}

/// The way of the compass that a move leads, the nearest of four.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Heading {
    East,
    North,
    West,
    South,
}

/// The moves proposed so far: of each kind between two floors the shortest few each way, apart from
/// one another, as one may fail where another does not, and as one floor may lie on both sides of
/// another (NAV-2.5).
#[derive(Default)]
pub(crate) struct Proposed(BTreeMap<(PlaceId, PlaceId, Travel, Heading), Vec<Move>>);

impl Proposed {
    pub(crate) fn add(&mut self, proposed: Move) {
        let kind = (
            proposed.from,
            proposed.to,
            proposed.travel,
            proposed.heading(),
        );
        let kept = self.0.entry(kind).or_default();
        if let Some(near) = kept
            .iter_mut()
            .find(|kept| (kept.start - proposed.start).length() < APART)
        {
            if proposed.across() < near.across() {
                *near = proposed;
            }
            return;
        }
        kept.push(proposed);
        kept.sort_by(|a, b| a.across().total_cmp(&b.across()));
        kept.truncate(WAYS);
    }

    pub(crate) fn into_moves(self) -> Vec<Move> {
        self.0.into_values().flatten().collect()
    }
}

/// How long a player takes to run `length` units, in milliseconds.
pub(crate) fn running(length: f32) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a length is not below 0, and a map's is far inside u32's range"
    )]
    let taken = (length / RUNS * MILLIS) as u32;
    taken
}

impl Areas {
    /// The points of the edges of `floor`, the top of a thing, along the parts where a player fits:
    /// a thing may be in an opening narrower than itself (NAV-5.4).
    pub(crate) fn edges_of(&self, floor: &Floor) -> Vec<Edge> {
        let middle = floor.middle();
        floor.edges_along(|a, b| {
            let (_, length) = (b - a).normalize();
            let count = points_every(length, PART);
            let share = |n: u32| f64::from(n) / f64::from(count);
            let mut parts: Vec<(f64, f64)> = Vec::new();
            for n in 0..count {
                let (from, to) = (share(n), share(n.saturating_add(1)));
                let edge = a + (b - a) * from.midpoint(to);
                let (inward, _) = (middle - edge).with(Axis::Z, 0.0).normalize();
                let over = edge + inward + DVec3::new(0.0, 0.0, 1.0);
                if self.at(over.to_f32()).is_none() {
                    continue;
                }
                match parts.last_mut() {
                    Some(last) if last.1 >= from => last.1 = to,
                    Some(_) | None => parts.push((from, to)),
                }
            }
            parts
        })
    }

    /// The point of `floor`, the top of a thing, nearest its middle where a player fits, `None`
    /// when it fits nowhere on it (NAV-5.2).
    pub(crate) fn stands_on(&self, floor: &Floor) -> Option<DVec3> {
        let middle = floor.middle();
        let edges = self.edges_of(floor).into_iter();
        let by_edges = edges.flat_map(|edge| BACK.map(|back| edge.at - edge.out * back));
        floor
            .insides()
            .into_iter()
            .chain(by_edges)
            .filter(|point| {
                self.at((*point + DVec3::new(0.0, 0.0, 1.0)).to_f32())
                    .is_some()
            })
            .min_by(|a, b| (*a - middle).length().total_cmp(&(*b - middle).length()))
    }

    /// The moves that may lead from each floor to another, for a player that the level moves by
    /// `motion` (NAV-2), in the order of the places they start from.
    #[must_use]
    pub fn moves(&self, motion: &Motion) -> Vec<Move> {
        let mut found = Proposed::default();
        let ground = Ground::new(self, Vec::new());
        for (id, floor) in self.named_floors() {
            for edge in floor.edges() {
                ground.step_out(id, &edge, &mut found);
                self.landings()
                    .leaps(&ground, id, &edge, motion, &mut found);
            }
        }
        self.swim_out(&mut found);
        found.into_moves()
    }
}
