// SPDX-License-Identifier: GPL-3.0-or-later

//! The way from where a player is to where it is to go (NAV-4): which moves to make, one after
//! another, and what to do when one fails.
//!
//! Implements NAV-4.

pub(crate) mod avoided;
pub(crate) mod floor_run;
pub(crate) mod goals;
pub(crate) mod journey;
pub(crate) mod known_reachabilities;
pub(crate) mod planner;
pub(crate) mod platform;
pub(crate) mod recent;

use qs_sim::UserCmd;

/// What a player does next on its way (NAV-4.1).
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// The player sends this command.
    Move(UserCmd),
    /// The player is where it was to go.
    Arrived,
    /// The player knows no route there, or each one has failed lately.
    NoRoute,
}
