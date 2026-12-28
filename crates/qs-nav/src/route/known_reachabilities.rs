// SPDX-License-Identifier: GPL-3.0-or-later

//! The moves that a player knows (NAV-4.1): those of the level, and those that it has found out.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::areas::PlaceId;
use crate::reachability::Reachability;
use crate::reachability::links::Links;

/// The number of a move among those that a player knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ReachabilityId(usize);

#[cfg(test)]
impl ReachabilityId {
    /// The move numbered `number`.
    pub(crate) const fn numbered(number: usize) -> Self {
        Self(number)
    }
}

/// The moves that a player knows. The level's moves come first and are shared by all players. The
/// moves that this player has found out follow.
#[derive(Clone, Debug)]
pub(crate) struct KnownReachabilities {
    /// Sorted by the place that each starts from.
    level: Arc<[Reachability]>,
    found: Vec<Reachability>,
    /// The numbers of the found moves, by the place that each starts from.
    found_from: BTreeMap<PlaceId, Vec<ReachabilityId>>,
    /// For each place, the places that a move leads from to it.
    sources: Links,
}

impl KnownReachabilities {
    /// The moves of a level, sorted by the place that each starts from.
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

    /// The move with the number `id`.
    pub(crate) fn get(&self, id: ReachabilityId) -> Option<&Reachability> {
        match id.0.checked_sub(self.level.len()) {
            Some(id) => self.found.get(id),
            None => self.level.get(id.0),
        }
    }

    /// All the moves, each with its number.
    pub(crate) fn numbered(&self) -> impl Iterator<Item = (ReachabilityId, &Reachability)> {
        self.level
            .iter()
            .chain(&self.found)
            .enumerate()
            .map(|(n, reach)| (ReachabilityId(n), reach))
    }

    /// The places from which `to` can be reached by one move after another, `to` itself too.
    pub(crate) fn sources_of(&self, to: PlaceId) -> BTreeSet<PlaceId> {
        self.sources.reachable_from(BTreeSet::from([to]))
    }

    /// The numbers of the moves that start from `place`.
    pub(crate) fn from(&self, place: PlaceId) -> impl Iterator<Item = ReachabilityId> {
        let first = self.level.partition_point(|reach| reach.from < place);
        let end = self.level.partition_point(|reach| reach.from <= place);
        let found = self.found_from.get(&place).into_iter().flatten().copied();
        (first..end).map(ReachabilityId).chain(found)
    }

    /// Adds the move `reach`, and gives its number.
    pub(crate) fn add(&mut self, reach: Reachability) -> ReachabilityId {
        let id = ReachabilityId(self.len());
        self.found_from.entry(reach.from).or_default().push(id);
        self.sources.add(reach.to, reach.from);
        self.found.push(reach);
        id
    }
}
