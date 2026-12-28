// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a player goes in a level that it does not know (NAV-6): what it has seen there, what it
//! has tried, and what it goes to next.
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

/// Where a player goes (NAV-6.8). A player that knows no way to its goal looks for one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Goal {
    /// Out of the level.
    Exit,
    /// To this point on a floor.
    Place(Vec3),
    /// To what the player has not seen or used yet, but not out of the level.
    Explore,
    /// As [`Goal::Explore`], and also where the player knows no way back from, as a pit.
    ExploreEverything,
}
