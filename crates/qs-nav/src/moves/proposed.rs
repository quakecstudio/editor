// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves proposed so far, the few best of each kind (NAV-2.5).
//!
//! Implements NAV-2.5.

use std::collections::BTreeMap;

use crate::areas::PlaceId;
use crate::moves::{Move, Travel};

/// The most moves of one kind one way between two floors.
const WAYS: usize = 3;
/// How far apart, at least, the starts of two of them are.
const APART: f32 = 16.0;

/// The way of the compass that a move leads, the nearest of four.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Heading {
    East,
    North,
    West,
    South,
}

impl Move {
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
