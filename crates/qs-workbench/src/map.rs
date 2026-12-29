// SPDX-License-Identifier: GPL-3.0-or-later

//! The open map: compiled, spawned and checked against the project's own QuakeC.
//!
//! Editing the map is `qs-map-edit`'s. What is here needs the project's program or a running
//! game: [`check`] answers what the map editor asks of the project, [`compile`] and [`profile`]
//! make a BSP, `spawn` spawns the map in `qs-sim`, and [`filter`], [`logic`], [`balance`],
//! [`budget`] and [`playable`] read their answers from that world.

pub mod balance;
pub mod budget;
pub mod check;
pub mod compile;
pub mod filter;
pub mod full_build;
pub mod logic;
pub mod playable;
pub mod profile;
pub(crate) mod release;
pub mod starts;
