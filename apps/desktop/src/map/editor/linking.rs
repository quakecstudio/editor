// SPDX-License-Identifier: GPL-3.0-or-later

//! Linking one entity to another: the eyedropper, and a drag with Alt held.

use qs_map_edit::EntityIndex;

use super::MapEditor;

/// The links being made in the view.
#[derive(Debug, Default)]
pub(super) struct Linking {
    /// The keys the code fires entities by (MAP-8.8).
    pub(super) targeting: Vec<String>,
    /// The key the eyedropper sets on the next entity clicked.
    pub(super) picking: Option<String>,
    /// The key the eyedropper last set, which an Alt-drag sets too.
    pub(super) last_key: Option<String>,
    /// The entity an Alt-drag links from.
    pub(super) from: Option<EntityIndex>,
}

impl MapEditor {
    /// Takes the keys the code fires entities by (MAP-8.8).
    pub fn set_targeting(&mut self, targeting: Vec<String>) {
        self.linking.targeting = targeting;
        self.drawn.forget();
    }

    /// The key an Alt-drag sets: the eyedropper's last, else the shortest the code fires by,
    /// the plain one (`target` in id's QuakeC).
    pub(super) fn link_key(&self) -> Option<String> {
        self.linking.last_key.clone().or_else(|| {
            self.linking
                .targeting
                .iter()
                .min_by_key(|key| (key.len(), (*key).clone()))
                .cloned()
        })
    }
}
