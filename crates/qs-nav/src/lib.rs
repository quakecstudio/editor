// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding the way round a level, for bots, agents and the player that checks a level (ADR-0036).
//! The crate's README is the place to begin. It has the idea, one frame from start to end, and where
//! to add things.
//!
//! The crate has six parts. Each uses only those before it:
//!
//! 1. `areas`: where a player can be;
//! 2. `moving`: where the lifts and doors are now, and what is in the way;
//! 3. `reachability`: what might lead from one place to another;
//! 4. `motion`: what a player presses to make one move, and whether the move works;
//! 5. `route`: which moves lead to a place, and what to do when one fails;
//! 6. `explore`: what a player goes to next in a level that it does not know.

mod areas;
mod explore;
mod motion;
mod moving;
mod reachability;
mod route;

pub use areas::floor::Floor;
pub use areas::water::Harm;
pub use areas::{AreaId, Areas, NavError, PlaceId};
pub use explore::Goal;
pub use explore::known_entity::WeaponRange;
pub use explore::navigator::Navigator;
pub use motion::level::Level;
pub use motion::player::Player;
pub use motion::prediction::{PredictionResult, has_left_level};
pub use motion::travel::TravelState;
pub use moving::rests::MovingEntities;
pub use moving::scene::Scene;
pub use reachability::level_map::LevelMap;
pub use reachability::links::Links;
pub use reachability::{Landing, Reachability, TravelType};
pub use route::Step;
pub use route::journey::Journey;
pub use route::planner::TravelFlags;
