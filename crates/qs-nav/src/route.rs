// SPDX-License-Identifier: GPL-3.0-or-later

//! Which moves lead a player to a place (NAV-4): the search for a route, making one move after
//! another, and what to do when a move fails.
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

/// What a player does next to get to a place (NAV-4.1).
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// The player gives this command.
    Move(UserCmd),
    /// The player is there.
    Arrived,
    /// The player knows no route there, or every route has a move that failed lately.
    NoRoute,
}
