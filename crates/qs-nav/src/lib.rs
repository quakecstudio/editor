// SPDX-License-Identifier: GPL-3.0-or-later

//! How a player gets round a level, for bots, agents and the player alike (ADR-0036), as
//! `docs/spec/navigation.md` describes it. The design is Quake III's: a level is cut into areas
//! and their floors ([`Areas`]), and moves lead from one floor to another ([`Areas::moves`]). A move is
//! kept once it was made in a copy of the game ([`Move::tried`]).

mod areas;
mod explore;
mod journey;
mod making;
mod movers;
mod moves;
mod round;
mod water;

pub use areas::{AreaId, Areas, Floor, NavError, PlaceId};
pub use explore::{Goal, Hits, Navigator};
pub use journey::{Journey, Level, Step};
pub use making::{Making, Mover, Trial, has_left_level};
pub use movers::{Rests, Scene};
pub use moves::{Lands, Move, Travel};
pub use water::Harm;
