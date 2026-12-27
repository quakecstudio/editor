// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves that a player goes by (NAV-4.1): the level's, and those that it has found.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::areas::PlaceId;
use crate::moves::Move;
use crate::moves::links::Links;

/// A move among those that a player goes by, by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct MoveId(usize);

#[cfg(test)]
impl MoveId {
    /// The move numbered `number`.
    pub(crate) const fn numbered(number: usize) -> Self {
        Self(number)
    }
}

/// The moves that a player goes by: those of the level, which all its players have, and then those
/// that this one has found.
#[derive(Clone, Debug)]
pub(crate) struct KnownMoves {
    /// In the order of the places that they start from.
    level: Arc<[Move]>,
    found: Vec<Move>,
    /// The found ones from each place, by their numbers among all.
    from: BTreeMap<PlaceId, Vec<MoveId>>,
    /// Each place to those that a move leads from to it.
    before: Links,
}

impl KnownMoves {
    /// Those of a level, in the order of the places that they start from.
    pub(crate) fn of(level: Arc<[Move]>) -> Self {
        let mut before = Links::default();
        for mv in level.iter() {
            before.add(mv.to, mv.from);
        }
        Self {
            level,
            found: Vec::new(),
            from: BTreeMap::new(),
            before,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.level.len().saturating_add(self.found.len())
    }

    /// The move numbered `way`.
    pub(crate) fn get(&self, way: MoveId) -> Option<&Move> {
        match way.0.checked_sub(self.level.len()) {
            Some(way) => self.found.get(way),
            None => self.level.get(way.0),
        }
    }

    /// Those that the player has found.
    pub(crate) fn found(&self) -> &[Move] {
        &self.found
    }

    /// All of them, each with its number.
    pub(crate) fn numbered(&self) -> impl Iterator<Item = (MoveId, &Move)> {
        self.level
            .iter()
            .chain(&self.found)
            .enumerate()
            .map(|(n, mv)| (MoveId(n), mv))
    }

    /// The places that lead to `to`, by any of the moves.
    pub(crate) fn leading_to(&self, to: PlaceId) -> BTreeSet<PlaceId> {
        self.before.all_along(BTreeSet::from([to]))
    }

    /// The numbers of the moves from `place`.
    pub(crate) fn from(&self, place: PlaceId) -> impl Iterator<Item = MoveId> {
        let first = self.level.partition_point(|mv| mv.from < place);
        let end = self.level.partition_point(|mv| mv.from <= place);
        let found = self.from.get(&place).into_iter().flatten().copied();
        (first..end).map(MoveId).chain(found)
    }

    /// Adds `mv`, and gives its number.
    pub(crate) fn add(&mut self, mv: Move) -> MoveId {
        let way = MoveId(self.len());
        self.from.entry(mv.from).or_default().push(way);
        self.before.add(mv.to, mv.from);
        self.found.push(mv);
        way
    }
}
