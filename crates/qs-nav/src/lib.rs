// SPDX-License-Identifier: GPL-3.0-or-later

//! How a player gets round a level, for bots, agents and the player alike (ADR-0036), as
//! `docs/spec/navigation.md` describes it. The design is Quake III's: a level is cut into areas and
//! their floors ([`Areas`]), and moves lead from one floor to another ([`Areas::moves`]). A move is
//! kept once it was made in a copy of the game ([`Move::tried`]).

mod areas;
mod attempt;
mod edicts;
mod failures;
mod floor;
mod goals;
mod ground;
mod journey;
mod known_moves;
mod leaps;
mod level;
mod links;
mod memory;
mod moves;
mod navigator;
mod player;
mod scene;
mod sidestep;
mod stops;
mod things;
mod trial;
mod water;

pub use areas::{AreaId, Areas, NavError, PlaceId};
pub use attempt::Attempt;
pub use floor::Floor;
pub use journey::{Journey, Step};
pub use level::Level;
pub use links::Links;
pub use moves::{Lands, Move, Travel};
pub use navigator::{Goal, Navigator};
pub use player::Player;
pub use scene::Scene;
pub use stops::MovingThings;
pub use things::Reach;
pub use trial::{Outcome, has_left_level};
pub use water::Harm;
