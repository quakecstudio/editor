// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The level the server plays, as its messages tell it.

use qs_bsp::BSP_CONTENTS_SOLID;
use qs_sim::collision::{Collision, LeafTree};
use qs_units::Vec3;

use super::{CLIENT_MAX_LIGHTSTYLES, Score};
use crate::models::ModelInfo;

/// The level being played, `client_state_t`'s fields of it.
#[derive(Clone, Debug)]
pub(super) struct Level {
    pub(super) maxclients: usize,
    pub(super) gametype: i32,
    /// `cl.levelname`.
    pub(super) name: Vec<u8>,
    pub(super) models: Vec<Option<ModelInfo>>,
    pub(super) model_names: Vec<String>,
    pub(super) viewentity: usize,
    pub(super) lightstyles: Vec<Vec<u8>>,
    pub(super) scores: Vec<Score>,
    pub(super) cdtrack: (i32, i32),
    pub(super) paused: bool,
    pub(super) intermission: i32,
    pub(super) completed_time: f32,
    /// The world's tree and brush models, which a Quake client's static entities take their
    /// efrags in (VIEW-7.12); a QuakeWorld client's are its own.
    pub(super) world: Option<Collision>,
    /// The leaves of the world, `cl.worldmodel`, which Hexen II's particles and effects ask of
    /// (H2-19.6): there from the serverinfo on, as `CL_ParseServerInfo` sets it.
    pub(super) leafs: Option<LeafTree>,
    /// The efrags the static entities take, `cl.num_efrags`, found again once a static entity
    /// or the world changes (VIEW-7.12).
    pub(super) efrags: Option<i32>,
}

impl Default for Level {
    fn default() -> Self {
        Self {
            maxclients: 0,
            gametype: 0,
            name: Vec::new(),
            models: Vec::new(),
            model_names: vec![String::new()],
            viewentity: 0,
            lightstyles: vec![Vec::new(); CLIENT_MAX_LIGHTSTYLES],
            scores: Vec::new(),
            cdtrack: (0, 0),
            paused: false,
            intermission: 0,
            completed_time: 0.0,
            world: None,
            leafs: None,
            efrags: None,
        }
    }
}

impl Level {
    /// The `contents` of the leaf `Mod_PointInLeaf` finds in `cl.worldmodel`; a point the walk cannot place is solid
    /// (H2-19.6).
    pub(super) fn leaf_contents(&self, p: Vec3) -> i32 {
        self.leafs
            .as_ref()
            .and_then(|leafs| leafs.contents(p))
            .unwrap_or(BSP_CONTENTS_SOLID)
    }
}
