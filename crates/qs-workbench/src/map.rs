// SPDX-License-Identifier: GPL-3.0-or-later

//! The open map: compiled, spawned and checked against the project's own QuakeC.
//!
//! Editing the map is `qs-map-edit`'s. What is here needs the project's program or a running
//! game: [`check`] answers what the map editor asks of the project, [`compile`] and [`profile`]
//! make a BSP, [`spawn`] spawns the map in `qs-sim`, and [`filter`], [`logic`], [`balance`],
//! [`budget`] and [`playable`] read their answers from that world.

pub mod balance;
pub mod budget;
pub mod check;
pub mod compile;
pub mod filter;
pub mod full_build;
pub mod logic;
pub mod play_from_here;
pub mod playable;
pub mod profile;
pub(crate) mod release;
pub(crate) mod spawn;
pub mod starts;

/// What was compiled of the open map and what was found out about it, kept so that
/// `map.issues` lists it and nothing is worked out twice.
#[derive(Debug, Default)]
pub(crate) struct MapWork {
    /// The compile profile chosen, which `map.run_profile` runs when given none (P6-20).
    pub(crate) profile: Option<String>,
    /// The whole open map as it was last compiled, which `map.playability` reads again.
    pub(crate) last_compile: Option<playable::LastCompile>,
    /// The world the open `.map` was last compiled to for spawning (FIRE-5.4).
    pub(crate) spawn_world: spawn::SpawnWorld,
    /// The issues `map.logic_issues` last found, which `map.issues` lists (FIRE-5.3).
    pub(crate) logic: logic::LogicFound,
    /// What `map.playability` last found, for `map.issues` (L-77).
    pub(crate) playable: playable::PlayFound,
    /// A `map.playability` search running on its own thread (L-77).
    pub(crate) play_run: Option<playable::PlayRun>,
    /// The issues `map.budget` last found, which `map.issues` lists (BUDGET-3.3).
    pub(crate) budget: budget::BudgetFound,
    /// A budget being made on its own thread (BUDGET-1).
    pub(crate) budget_run: Option<budget::BudgetRun>,
    /// What the release checklist last read of the open map's released BSP (RELEASE-1.1).
    pub(crate) released: release::ReleasedRead,
}
