// SPDX-License-Identifier: GPL-3.0-or-later

//! How a player gets round a level, for bots, agents and the player alike (ADR-0036), as
//! `docs/spec/navigation.md` describes it. The design is Quake III's: a level is cut into areas
//! and their floors ([`Areas`]), and moves lead from one floor to another ([`proposed`]). A move is
//! kept once it was made in a copy of the game ([`tried`]).

mod areas;
mod making;
mod moves;

pub use areas::{AreaId, Areas, Floor, FloorId, NavError};
pub use making::{Making, Mover, Trial, tried};
pub use moves::{Move, Travel, proposed};
