// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a player goes in a level that it does not know (NAV-6): what it has seen, what it has tried,
//! and what to do next to come to its goal.
//!
//! Implements NAV-6.

pub(crate) mod memory;
pub(crate) mod navigator;
pub(crate) mod usable;
