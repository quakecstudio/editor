// SPDX-License-Identifier: GPL-3.0-or-later

//! How a player gets round a level, for bots, agents and the player alike (ADR-0036).
//! `docs/design/navigation.md` explains how the crate works and is the place to begin;
//! `docs/spec/navigation.md` has what it does, statement by statement. The design is Quake III's: a
//! level is cut into areas and their floors ([`Areas`]), and moves lead from one floor to another
//! ([`Areas::reachabilities`]). A move is kept once it was made in a copy of the game
//! ([`Reachability::predict`]).
//!
//! The crate has six parts. Each uses only those before it:
//!
//! 1. `areas`: where a player can be;
//! 2. `moving`: where the lifts and doors are now;
//! 3. `reachability`: what might lead from one place to another;
//! 4. `motion`: how a player makes one move, and whether it can;
//! 5. `route`: which moves lead to a place, and what to do when one fails;
//! 6. `explore`: where a player goes in a level that it does not know.

mod areas;
mod explore;
mod motion;
mod moving;
mod reachability;
mod route;

pub use areas::floor::Floor;
pub use areas::water::Harm;
pub use areas::{AreaId, Areas, NavError, PlaceId};
pub use explore::known_entity::WeaponRange;
pub use explore::navigator::{Goal, Navigator, TrapPolicy};
pub use motion::level::Level;
pub use motion::player::Player;
pub use motion::prediction::{PredictionResult, has_left_level};
pub use motion::travel::TravelState;
pub use moving::rests::MovingEntities;
pub use moving::scene::Scene;
pub use reachability::level_map::LevelMap;
pub use reachability::links::Links;
pub use reachability::{Landing, Reachability, TravelType};
pub use route::floor_run::Step;
pub use route::journey::Journey;
