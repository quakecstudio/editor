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
