// SPDX-License-Identifier: GPL-3.0-or-later

//! How a player gets round a level, for bots, agents and the player alike (ADR-0036), as
//! `docs/spec/navigation.md` describes it. The design is Quake III's: a level is cut into areas and
//! their floors ([`Areas`]), and moves lead from one floor to another ([`Areas::moves`]). A move is
//! kept once it was made in a copy of the game ([`Move::tried`]).

mod areas;
mod explore;
mod motion;
mod moves;
mod moving;
mod route;

pub use areas::floor::Floor;
pub use areas::water::Harm;
pub use areas::{AreaId, Areas, NavError, PlaceId};
pub use explore::navigator::{Goal, Navigator};
pub use explore::usable::Reach;
pub use motion::attempt::Attempt;
pub use motion::level::Level;
pub use motion::player::Player;
pub use motion::trial::{Outcome, has_left_level};
pub use moves::level_map::LevelMap;
pub use moves::links::Links;
pub use moves::{Lands, Move, Travel};
pub use moving::rests::MovingThings;
pub use moving::scene::Scene;
pub use route::floor_run::Step;
pub use route::journey::Journey;
