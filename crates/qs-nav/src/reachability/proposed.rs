// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves proposed so far, only the best few of each kind (NAV-2.5).
//!
//! Implements NAV-2.5.

use std::collections::{BTreeMap, BTreeSet};

use crate::areas::PlaceId;
use crate::reachability::{Reachability, TravelType};

/// The most moves kept for one [`TravelType`] and one [`Heading`] between the same two places.
const MAX_PER_HEADING: usize = 3;
/// The starts of two such moves are at least this far apart.
const START_SPACING: f32 = 16.0;

/// The direction of a move, as the nearest of the four points of the compass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Heading {
    East,
    North,
    West,
    South,
}

impl Reachability {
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
}

/// The moves proposed so far. For each travel type and heading between two places, the shortest few
/// are kept that start apart from one another (NAV-2.5).
///
/// More than one is kept because one may fail where another does not. The heading counts because
/// one floor may lie on both sides of another.
#[derive(Default)]
pub(crate) struct Proposed(BTreeMap<(PlaceId, PlaceId, TravelType, Heading), Vec<Reachability>>);

impl Proposed {
    pub(crate) fn add(&mut self, proposed: Reachability) {
        let kind = (
            proposed.from,
            proposed.to,
            proposed.travel_type,
            proposed.heading(),
        );
        let kept = self.0.entry(kind).or_default();
        if let Some(near) = kept
            .iter_mut()
            .find(|kept| (kept.start - proposed.start).length() < START_SPACING)
        {
            if proposed.across() < near.across() {
                *near = proposed;
            }
            return;
        }
        kept.push(proposed);
        kept.sort_by(|a, b| a.across().total_cmp(&b.across()));
        kept.truncate(MAX_PER_HEADING);
    }

    /// The pairs of places that a walk leads from the first of to the second of.
    pub(crate) fn places_joined_by_walks(&self) -> BTreeSet<(PlaceId, PlaceId)> {
        let kinds = self.0.keys();
        kinds
            .filter(|(_, _, travel_type, _)| *travel_type == TravelType::Walk)
            .map(|&(from, to, ..)| (from, to))
            .collect()
    }

    pub(crate) fn into_reachabilities(self) -> Vec<Reachability> {
        self.0.into_values().flatten().collect()
    }
}
