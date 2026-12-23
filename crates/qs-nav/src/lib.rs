// SPDX-License-Identifier: GPL-3.0-or-later

//! How a player gets round a level, for bots, agents and the player alike (ADR-0036), as
//! `docs/spec/navigation.md` describes it. The design is Quake III's: a level is cut into areas
//! ([`Areas`]), and moves lead from one area to another.

mod areas;

pub use areas::{AreaId, Areas, Floor, NavError};
