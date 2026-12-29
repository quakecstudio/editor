// SPDX-License-Identifier: GPL-3.0-or-later

//! The map editor, in the centre's Map tab: the open map drawn in one or more panes, its entities
//! and brushes picked and edited with TrenchBroom's mouse and keys, and what the checks and the
//! compile found.
//!
//! `editor` draws and returns what was asked for as actions. `feature` runs each action as a
//! `map.*` command, so that it can be undone, and reads again what the change made stale.
//! `view` is the other thing the tab shows: a compiled map, drawn by `qs-render`.

pub(crate) mod balance;
pub(crate) mod browser;
pub(crate) mod budget;
pub mod editor;
pub(crate) mod feature;
pub(crate) mod fields;
pub(crate) mod groups;
pub(crate) mod issues;
pub(crate) mod leaks;
pub(crate) mod logic;
pub(crate) mod outline;
pub(crate) mod panes;
pub(crate) mod playable;
pub(crate) mod prefabs;
pub(crate) mod profiles;
pub(crate) mod review;
pub(crate) mod scene;
pub(crate) mod select;
pub(crate) mod shading;
pub(crate) mod texture_browser;
pub(crate) mod texture_import;
pub(crate) mod tools;
pub(crate) mod uv;
pub mod view;
