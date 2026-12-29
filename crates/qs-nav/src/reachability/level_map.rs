// SPDX-License-Identifier: GPL-3.0-or-later

//! A level's areas with the moves between them, worked out once.
//!
//! Implements NAV-2.

use std::sync::{Arc, OnceLock};

use qs_bsp::Bsp;
use qs_sim::Motion;

use crate::areas::{Areas, NavError};
use crate::moving::ground::Ground;
use crate::reachability::Reachability;
use crate::reachability::proposed::Proposed;

/// A level as every player in it shares it: its areas, and the moves that may lead from one place
/// to another.
#[derive(Clone, Debug)]
pub struct LevelMap {
    /// The areas of the level.
    pub areas: Areas,
    /// The moves for the first player that asked. The players of one level mostly move alike.
    reachabilities: OnceLock<(Motion, Arc<[Reachability]>)>,
}

impl LevelMap {
    /// Works out the map of the level `bsp`.
    ///
    /// # Errors
    ///
    /// The [`NavError`] that says why the level has no areas.
    pub fn of(bsp: &Bsp<'_>) -> Result<Self, NavError> {
        Areas::of(bsp).map(Self::from)
    }

    /// The moves of [`Areas::reachabilities`] for a player that moves by `motion`. They are worked
    /// out once for all players that move alike, and are in the order of the places they start
    /// from.
    #[must_use]
    pub fn reachabilities_for(&self, motion: &Motion) -> Arc<[Reachability]> {
        let of = || Arc::from(self.areas.reachabilities(motion));
        let (known, reachabilities) = self.reachabilities.get_or_init(|| (*motion, of()));
        if known == motion {
            Arc::clone(reachabilities)
        } else {
            of()
        }
    }
}

impl From<Areas> for LevelMap {
    fn from(areas: Areas) -> Self {
        Self {
            areas,
            reachabilities: OnceLock::new(),
        }
    }
}

impl Areas {
    /// The moves that may lead from one place to another, for a player that moves by `motion`
    /// (NAV-2). They are in the order of the places they start from.
    #[must_use]
    pub fn reachabilities(&self, motion: &Motion) -> Vec<Reachability> {
        let mut found = Proposed::default();
        let ground = Ground::new(self, Vec::new());
        for (id, floor) in self.named_floors() {
            for edge in floor.edges() {
                ground.propose_over_edge(id, &edge, &mut found);
                ground.leaps(self.landings(), id, &edge, motion, &mut found);
            }
        }
        ground.propose_over_shared_edges(&mut found);
        self.propose_swims(&mut found);
        found.into_reachabilities()
    }
}
