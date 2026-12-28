// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a player goes in a level that it does not know (NAV-6): what it has seen, what it has
//! tried, and what it goes to next.
//!
//! Implements NAV-6.

pub(crate) mod activations;
pub(crate) mod choose;
pub(crate) mod explored;
pub(crate) mod known_entities;
pub(crate) mod known_entity;
pub(crate) mod memory;
pub(crate) mod navigator;
pub(crate) mod retries;

use qs_units::Vec3;

/// Where a player is to go (NAV-6.8). While the player knows no way there, it looks for one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    /// Out of the level.
    Exit,
    /// To this point.
    Place(Vec3),
    /// To everything that the player has not seen or used yet. The player stays in the level, and
    /// out of places that it knows no way back from.
    Explore,
    /// As [`Goal::Explore`], but also to places that the player knows no way back from, such as a
    /// pit.
    ExploreEverything,
}
