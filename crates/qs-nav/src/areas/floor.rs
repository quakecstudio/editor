// SPDX-License-Identifier: GPL-3.0-or-later

//! The floors that a player stands on (NAV-1.3), and the points along their edges where moves begin
//! (NAV-2.2).
//!
//! Implements NAV-1.3 and NAV-2.2.

#[cfg(test)]
mod tests;

use qs_units::{Axis, DVec3};

use crate::areas::{AreaId, Areas, EDGE_TOLERANCE, PLANE_TOLERANCE};

/// How far apart the points of an edge are.
const EDGE_POINT_SPACING: f64 = 48.0;
/// The most points along one edge.
const MAX_EDGE_POINTS: u32 = 8;
/// An edge of an entity's top is looked at in parts, to find where a player fits beside it. This is
/// the length of a part, and then the most parts of one edge.
const EDGE_PART_LENGTH: f64 = 4.0;
const MAX_EDGE_PARTS: u32 = 256;
/// How far back from an edge a move may start. The first that is over the same floor is used.
pub(crate) const EDGE_SETBACKS: [f64; 3] = [12.0, 4.0, 1.0];
/// The middle of a part of an edge.
const HALF: f64 = 0.5;
/// No move is proposed over an edge shorter than this.
pub(crate) const MIN_EDGE: f64 = 1.0;
/// A leap to a corner of a floor lands this share of the way from the corner to the middle.
const CORNER_INSET: f64 = 0.3;
/// How far in from an edge a leap over that edge lands, toward the middle of the floor.
const LANDING_INSET: f64 = 16.0;

/// A floor of an area. It lies where the origin of a player that stands on it is, not where the
/// feet are (NAV-1.3).
#[derive(Clone, Debug, PartialEq)]
pub struct Floor {
    /// The area over the floor.
    pub area: AreaId,
    /// The corners, in order round the floor.
    pub corners: Vec<DVec3>,
}

impl Floor {
    /// How far `at` is from the floor: 0 or less inside its edges. A point further than
    /// [`EDGE_TOLERANCE`] from the floor's plane is at least that far off.
    pub(crate) fn distance_outside(&self, at: DVec3) -> f64 {
        let (Some(&a), Some(&b), Some(&c)) = (
            self.corners.first(),
            self.corners.get(1),
            self.corners.get(2),
        ) else {
            return f64::INFINITY;
        };
        let (normal, _) = (b - a).cross(c - a).normalize();
        let turn = if normal.z() < 0.0 { -1.0 } else { 1.0 };
        let next = self.corners.iter().cycle().skip(1);
        let outside = self
            .corners
            .iter()
            .zip(next)
            .filter_map(|(&from, &to)| {
                let way = (to - from).with(Axis::Z, 0.0);
                let length = way.length();
                let past = at - from;
                (length > PLANE_TOLERANCE)
                    .then(|| turn * (way.y() * past.x() - way.x() * past.y()) / length)
            })
            .fold(f64::NEG_INFINITY, f64::max);
        let height = normal.dot(at - a).abs();
        if height > EDGE_TOLERANCE {
            outside.max(height)
        } else {
            outside
        }
    }

    /// The edges of the floor, without those too short to go over.
    pub(crate) fn sides(&self) -> Vec<Side> {
        let middle = self.middle();
        let next = self.corners.iter().cycle().skip(1);
        let mut sides = Vec::new();
        for (&start, &end) in self.corners.iter().zip(next) {
            let (way, length) = (end - start).with(Axis::Z, 0.0).normalize();
            if length < MIN_EDGE {
                continue;
            }
            let right = DVec3::new(way.y(), -way.x(), 0.0);
            let outward = if right.dot(middle - start) > 0.0 {
                -right
            } else {
                right
            };
            sides.push(Side {
                start,
                end,
                outward,
            });
        }
        sides
    }

    /// The points along the edges of the floor.
    pub(crate) fn edges(&self) -> Vec<Edge> {
        self.edges_along(|_, _| vec![(0.0, 1.0)])
    }

    /// The points along the edges of the floor, only on the parts of each edge that `parts` gives.
    /// `parts` takes the two corners of an edge, and each part it gives is a start and an end from
    /// 0 to 1.
    pub(crate) fn edges_along(&self, parts: impl Fn(DVec3, DVec3) -> Vec<(f64, f64)>) -> Vec<Edge> {
        let mut edges = Vec::new();
        for side in self.sides() {
            let (a, b) = (side.start, side.end);
            let length = (b - a).with(Axis::Z, 0.0).length();
            for (from, to) in parts(a, b) {
                let points = point_count(length * (to - from));
                for n in 0..points {
                    let share = from + (to - from) * (f64::from(n) + HALF) / f64::from(points);
                    edges.push(Edge {
                        point: a + (b - a) * share,
                        outward: side.outward,
                    });
                }
            }
        }
        edges
    }

    /// The points of the floor that a leap may land on: one in from each point of its edges, and
    /// its [`Floor::insides`]. On a long floor the nearest edge may be in reach when the middle and
    /// the corners are not.
    pub(crate) fn landings(&self) -> Vec<DVec3> {
        let middle = self.middle();
        let by_edges = self.edges().into_iter().map(|edge| {
            let (way, length) = (middle - edge.point).normalize();
            edge.point + way * length.min(LANDING_INSET)
        });
        by_edges.chain(self.insides()).collect()
    }

    /// Points well inside the floor: one beside each corner, and the middle.
    pub(crate) fn insides(&self) -> Vec<DVec3> {
        let middle = self.middle();
        let corners = self.corners.iter();
        corners
            .map(|&corner| corner + (middle - corner) * CORNER_INSET)
            .chain([middle])
            .collect()
    }

    /// The mean of the corners.
    pub(crate) fn middle(&self) -> DVec3 {
        let mut sum = DVec3::splat(0.0);
        let mut count = 0.0;
        for &corner in &self.corners {
            sum += corner;
            count += 1.0;
        }
        if count > 0.0 {
            sum * (1.0 / count)
        } else {
            sum
        }
    }
}

/// An edge of a floor, from corner to corner, and the direction straight out over it.
pub(crate) struct Side {
    pub(crate) start: DVec3,
    pub(crate) end: DVec3,
    pub(crate) outward: DVec3,
}

/// A point on a floor's edge, and the direction straight out over the edge.
pub(crate) struct Edge {
    pub(crate) point: DVec3,
    pub(crate) outward: DVec3,
}

/// How many points an edge of `length` has.
fn point_count(length: f64) -> u32 {
    (1..=MAX_EDGE_POINTS)
        .rev()
        .find(|&points| f64::from(points) * EDGE_POINT_SPACING <= length)
        .unwrap_or(1)
}

/// How many parts no longer than `part` an edge of `length` has, at most [`MAX_EDGE_PARTS`].
fn part_count(length: f64, part: f64) -> u32 {
    (1..MAX_EDGE_PARTS)
        .find(|&parts| f64::from(parts) * part >= length)
        .unwrap_or(MAX_EDGE_PARTS)
}

impl Areas {
    /// The points along the edges of `floor`, the top of an entity, where a player fits. An entity
    /// may be in an opening narrower than itself (NAV-5.4).
    pub(crate) fn edges_of(&self, floor: &Floor) -> Vec<Edge> {
        let middle = floor.middle();
        floor.edges_along(|a, b| {
            let (_, length) = (b - a).normalize();
            let count = part_count(length, EDGE_PART_LENGTH);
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

    /// The point of `floor`, the top of an entity, that is nearest to its middle and where a player
    /// fits. `None` when a player fits nowhere on the floor (NAV-5.2).
    pub(crate) fn stand_point_on(&self, floor: &Floor) -> Option<DVec3> {
        let middle = floor.middle();
        let edges = self.edges_of(floor).into_iter();
        let by_edges =
            edges.flat_map(|edge| EDGE_SETBACKS.map(|back| edge.point - edge.outward * back));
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
}
