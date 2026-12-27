// SPDX-License-Identifier: GPL-3.0-or-later

//! The entities of a level that move, and the level with them in it (NAV-5): where each was seen at
//! rest, whether it is there now, and what stands in a player's way.
//!
//! Implements NAV-5.1 to NAV-5.3, NAV-5.5 and NAV-5.14.

pub(crate) mod edicts;
pub(crate) mod ground;
pub(crate) mod rests;
pub(crate) mod scene;
