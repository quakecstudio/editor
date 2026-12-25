// SPDX-License-Identifier: GPL-3.0-or-later

//! The floors that a player stands on (NAV-1.3), and the points of their edges that moves lead out over
//! (NAV-2.2).
//!
//! Implements NAV-1.3 and NAV-2.2.

use qs_units::{Axis, DVec3};

use crate::areas::{AreaId, EDGE, ON_PLANE};

/// How far apart the points of an edge that a move is proposed from are.
const EDGE_STEP: f64 = 48.0;
/// The most points of one edge.
const EDGE_POINTS: u32 = 8;
/// The middle of a part of an edge.
const HALF: f64 = 0.5;
/// The shortest edge that a move is proposed over.
const SHORTEST: f64 = 1.0;
/// How far a corner of a floor is drawn in toward its middle, for a leap to land beside the corner.
const DRAWN_IN: f64 = 0.3;
/// How far in from an edge of a floor, toward its middle, a leap over that edge lands.
const LANDS_IN: f64 = 16.0;

/// A floor of an area, where a player's origin is as it stands on it (NAV-1.3).
#[derive(Clone, Debug, PartialEq)]
pub struct Floor {
    /// The area over it.
    pub area: AreaId,
    /// Its corners, in order round it.
    pub corners: Vec<DVec3>,
}

impl Floor {
    /// How far `at` is outside its edges, across, or how far off its plane when that is more; below 0
    /// inside. A point far under or over it is far off.
    pub(crate) fn off(&self, at: DVec3) -> f64 {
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
                (length > ON_PLANE)
                    .then(|| turn * (way.y() * past.x() - way.x() * past.y()) / length)
            })
            .fold(f64::NEG_INFINITY, f64::max);
        let height = normal.dot(at - a).abs();
        if height > EDGE {
            outside.max(height)
        } else {
            outside
        }
    }

    /// The points of its edges.
    pub(crate) fn edges(&self) -> Vec<Edge> {
        self.edges_along(|_, _| vec![(0.0, 1.0)])
    }

    /// The points of its edges, spread along the parts of each that `parts` gives for the edge from one
    /// corner to another, as shares of its length.
    pub(crate) fn edges_along(&self, parts: impl Fn(DVec3, DVec3) -> Vec<(f64, f64)>) -> Vec<Edge> {
        let middle = self.middle();
        let mut edges = Vec::new();
        for (&a, &b) in self.corners.iter().zip(self.corners.iter().cycle().skip(1)) {
            let along = (b - a).with(Axis::Z, 0.0);
            let (way, length) = along.normalize();
            if length < SHORTEST {
                continue;
            }
            let side = DVec3::new(way.y(), -way.x(), 0.0);
            let out = if side.dot(middle - a) > 0.0 {
                -side
            } else {
                side
            };
            for (from, to) in parts(a, b) {
                let points = points_of(length * (to - from));
                for n in 0..points {
                    let share = from + (to - from) * (f64::from(n) + HALF) / f64::from(points);
                    edges.push(Edge {
                        at: a + (b - a) * share,
                        out,
                    });
                }
            }
        }
        edges
    }

    /// The points of it that a leap may land on: those by its edges, for the nearest edge of a long floor
    /// may be in reach where its middle and its corners are not, and its [`Floor::insides`].
    pub(crate) fn landings(&self) -> Vec<DVec3> {
        let middle = self.middle();
        let by_edges = self.edges().into_iter().map(|edge| {
            let (way, length) = (middle - edge.at).normalize();
            edge.at + way * length.min(LANDS_IN)
        });
        by_edges.chain(self.insides()).collect()
    }

    /// Points well inside it: one beside each corner and the middle.
    pub(crate) fn insides(&self) -> Vec<DVec3> {
        let middle = self.middle();
        let corners = self.corners.iter();
        corners
            .map(|&corner| corner + (middle - corner) * DRAWN_IN)
            .chain([middle])
            .collect()
    }

    /// The mean of its corners.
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

/// A point of a floor's edge, and the way straight out over it.
pub(crate) struct Edge {
    pub(crate) at: DVec3,
    pub(crate) out: DVec3,
}

/// How many points of an edge `length` long moves are proposed from.
fn points_of(length: f64) -> u32 {
    (1..=EDGE_POINTS)
        .rev()
        .find(|&points| f64::from(points) * EDGE_STEP <= length)
        .unwrap_or(1)
}
