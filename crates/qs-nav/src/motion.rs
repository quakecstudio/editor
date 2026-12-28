// SPDX-License-Identifier: GPL-3.0-or-later

//! How a player makes one move, and whether the player can (NAV-3): what it presses each frame, and
//! the prediction of the move in a copy of the game.
//!
//! Implements NAV-3.

pub(crate) mod level;
pub(crate) mod player;
pub(crate) mod prediction;
pub(crate) mod sidestep;
pub(crate) mod travel;
