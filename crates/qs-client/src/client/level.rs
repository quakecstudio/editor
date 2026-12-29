// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The level the server plays, as its messages tell it.

use qs_sim::collision::Collision;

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
            efrags: None,
        }
    }
}
