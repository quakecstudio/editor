// SPDX-License-Identifier: GPL-3.0-or-later

//! How a player gets round a level, for bots, agents and the player alike (ADR-0036).
//! `docs/design/navigation.md` explains how the crate works and is the place to begin;
//! `docs/spec/navigation.md` has what it does, statement by statement. The design is Quake III's: a
//! level is cut into areas and their floors ([`Areas`]), and moves lead from one floor to another
//! ([`Areas::moves`]). A move is kept once it was made in a copy of the game ([`Move::tried`]).
//!
//! The crate has six parts. Each uses only those before it:
//!
//! 1. `areas`: where a player can be;
//! 2. `moving`: where the lifts and doors are now;
//! 3. `moves`: what might lead from one place to another;
//! 4. `motion`: how a player makes one move, and whether it can;
//! 5. `route`: which moves lead to a place, and what to do when one fails;
//! 6. `explore`: where a player goes in a level that it does not know.

mod areas;
mod explore;
mod motion;
mod moves;
mod moving;
mod route;

pub use areas::floor::Floor;
pub use areas::water::Harm;
pub use areas::{AreaId, Areas, NavError, PlaceId};
pub use explore::navigator::{Goal, IntoTraps, Navigator};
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
