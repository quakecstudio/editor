// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves that a player goes by (NAV-4.1): the level's, and those that it has found.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::areas::PlaceId;
use crate::reachability::Reachability;
use crate::reachability::links::Links;

/// The number of a move among those that a player goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ReachabilityId(usize);

#[cfg(test)]
impl ReachabilityId {
    /// The move numbered `number`.
    pub(crate) const fn numbered(number: usize) -> Self {
        Self(number)
    }
}

/// The moves that a player goes by: those of the level, which all its players have, and then those
/// that this one has found.
#[derive(Clone, Debug)]
pub(crate) struct KnownReachabilities {
    /// In the order of the places that they start from.
    level: Arc<[Reachability]>,
    found: Vec<Reachability>,
    /// The found ones from each place, by their numbers among all.
    found_from: BTreeMap<PlaceId, Vec<ReachabilityId>>,
    /// Each place to those that a move leads from to it.
    sources: Links,
}

impl KnownReachabilities {
    /// Those of a level, in the order of the places that they start from.
    pub(crate) fn of(level: Arc<[Reachability]>) -> Self {
        let mut sources = Links::default();
        for reach in level.iter() {
            sources.add(reach.to, reach.from);
        }
        Self {
            level,
            found: Vec::new(),
            found_from: BTreeMap::new(),
            sources,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.level.len().saturating_add(self.found.len())
    }

    /// The move numbered `way`.
    pub(crate) fn get(&self, way: ReachabilityId) -> Option<&Reachability> {
        match way.0.checked_sub(self.level.len()) {
            Some(way) => self.found.get(way),
            None => self.level.get(way.0),
        }
    }

    /// Those that the player has found.
    pub(crate) fn found(&self) -> &[Reachability] {
        &self.found
    }

    /// All of them, each with its number.
    pub(crate) fn numbered(&self) -> impl Iterator<Item = (ReachabilityId, &Reachability)> {
        self.level
            .iter()
            .chain(&self.found)
            .enumerate()
            .map(|(n, reach)| (ReachabilityId(n), reach))
    }

    /// The places that lead to `to`, by any of the moves.
    pub(crate) fn sources_of(&self, to: PlaceId) -> BTreeSet<PlaceId> {
        self.sources.all_along(BTreeSet::from([to]))
    }

    /// The numbers of the moves from `place`.
    pub(crate) fn from(&self, place: PlaceId) -> impl Iterator<Item = ReachabilityId> {
        let first = self.level.partition_point(|reach| reach.from < place);
        let end = self.level.partition_point(|reach| reach.from <= place);
        let found = self.found_from.get(&place).into_iter().flatten().copied();
        (first..end).map(ReachabilityId).chain(found)
    }

    /// Adds `reach`, and gives its number.
    pub(crate) fn add(&mut self, reach: Reachability) -> ReachabilityId {
        let way = ReachabilityId(self.len());
        self.found_from.entry(reach.from).or_default().push(way);
        self.sources.add(reach.to, reach.from);
        self.found.push(reach);
        way
    }
}
