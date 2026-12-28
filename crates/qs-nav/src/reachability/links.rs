// SPDX-License-Identifier: GPL-3.0-or-later

//! Which places lead to which, as the moves between them say (NAV-2).

use std::collections::BTreeSet;

use crate::areas::PlaceId;

/// Which places lead to which.
#[derive(Clone, Debug, Default)]
pub struct Links {
    /// The places that each place leads to, by its number.
    from: Vec<Vec<PlaceId>>,
}

impl Links {
    /// Adds a link from `from` to `to`.
    pub fn add(&mut self, from: PlaceId, to: PlaceId) {
        let place = from.index();
        if self.from.len() <= place {
            self.from.resize_with(place.saturating_add(1), Vec::new);
        }
        if let Some(leads) = self.from.get_mut(place) {
            leads.push(to);
        }
    }

    /// `places`, and every place that the links lead to from them.
    #[must_use]
    pub fn reachable_from(&self, places: BTreeSet<PlaceId>) -> BTreeSet<PlaceId> {
        let mut left: Vec<PlaceId> = places.iter().copied().collect();
        let mut found = places;
        while let Some(place) = left.pop() {
            for &next in self.from.get(place.index()).into_iter().flatten() {
                if found.insert(next) {
                    left.push(next);
                }
            }
        }
        found
    }
}
