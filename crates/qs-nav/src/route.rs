// SPDX-License-Identifier: GPL-3.0-or-later

//! The way from where a player is to where it is to go (NAV-4): which moves to make, one after
//! another, and what to do when one fails.
//!
//! Implements NAV-4.

pub(crate) mod carrier;
pub(crate) mod failures;
pub(crate) mod floor_run;
pub(crate) mod goals;
pub(crate) mod journey;
pub(crate) mod known_moves;
pub(crate) mod made;
pub(crate) mod planner;
