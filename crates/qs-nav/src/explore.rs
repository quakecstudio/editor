// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a player goes in a level that it does not know (NAV-6): what it has seen there, what it
//! has tried, and what it goes to next.
//!
//! Implements NAV-6.

pub(crate) mod causes;
pub(crate) mod choose;
pub(crate) mod memory;
pub(crate) mod navigator;
pub(crate) mod retries;
pub(crate) mod seen;
pub(crate) mod usable;
pub(crate) mod usables;
