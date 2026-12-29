// SPDX-License-Identifier: GPL-3.0-or-later

//! The walks over the edges that two floors share (NAV-2.11), as Quake III's
//! `AAS_Reachability_EqualFloorHeight` (`be_aas_reach.c`) proposes them.
//!
//! Implements NAV-2.11.

use qs_sim::STEP_HEIGHT;
use qs_units::{Axis, DBounds, DVec3};

use crate::areas::floor::{Edge, Floor, MIN_EDGE};
use crate::areas::{Areas, EDGE_TOLERANCE, PlaceId};
use crate::moving::ground::Ground;
use crate::reachability::proposed::Proposed;

impl Floor {
    /// The middle of each part of an edge of this floor that `other` has an edge along too, from the
    /// other side and at most a step higher or lower.
    fn edges_shared_with(&self, other: &Self) -> Vec<Edge> {
        let mut shared = Vec::new();
        for side in self.sides() {
            let (way, length) = (side.end - side.start).with(Axis::Z, 0.0).normalize();
            // How far a point is along this side, and how far off its line.
            let along = |at: DVec3| (at - side.start).dot(way);
            let is_on_line =
                |at: DVec3| (at - side.start).dot(side.outward).abs() <= EDGE_TOLERANCE;
            for beside in other.sides() {
                if beside.outward.dot(side.outward) >= 0.0
                    || !is_on_line(beside.start)
                    || !is_on_line(beside.end)
                {
                    continue;
                }
                let (from, to) = (along(beside.start), along(beside.end));
                let part = (from.min(to).max(0.0), from.max(to).min(length));
                if part.1 - part.0 < MIN_EDGE {
                    continue;
                }
                let middle = part.0.midpoint(part.1);
                let point = side.start + (side.end - side.start) * (middle / length);
                let there =
                    beside.start + (beside.end - beside.start) * ((middle - from) / (to - from));
                if (there.z() - point.z()).abs() <= f64::from(STEP_HEIGHT) {
                    shared.push(Edge {
                        point,
                        outward: side.outward,
                    });
                }
            }
        }
        shared
    }
}

impl Areas {
    /// The pairs of floors that may touch: their bounds do.
    fn floors_side_by_side(&self) -> Vec<[(PlaceId, &Floor); 2]> {
        let reach = DVec3::splat(EDGE_TOLERANCE).with(Axis::Z, f64::from(STEP_HEIGHT));
        let mut floors: Vec<_> = self
            .named_floors()
            .filter_map(|(id, floor)| Some((DBounds::around(&floor.corners)?, id, floor)))
            .collect();
        floors.sort_by(|a, b| a.0.mins().x().total_cmp(&b.0.mins().x()));
        let mut pairs = Vec::new();
        for (n, &(bounds, id, floor)) in floors.iter().enumerate() {
            let near = bounds.grown(reach);
            let right = floors.iter().skip(n.saturating_add(1));
            pairs.extend(
                right
                    .take_while(|other| other.0.mins().x() <= near.maxs().x())
                    .filter(|other| near.touches(other.0))
                    .map(|&(_, other_id, other)| [(id, floor), (other_id, other)]),
            );
        }
        pairs
    }
}

impl Ground<'_> {
    /// Proposes the walks over the edges that two floors of the level share, where `found` has no
    /// walk from the one to the other or back (NAV-2.11).
    pub(crate) fn propose_over_shared_edges(&self, found: &mut Proposed) {
        let walked = found.places_joined_by_walks();
        for [(id, floor), (other_id, other)] in self.areas.floors_side_by_side() {
            if walked.contains(&(id, other_id)) && walked.contains(&(other_id, id)) {
                continue;
            }
            for edge in floor.edges_shared_with(other) {
                self.propose_over_edge(id, &edge, found);
            }
        }
    }
}
