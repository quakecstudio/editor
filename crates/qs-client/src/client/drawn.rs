// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! What the last frame worked out for the renderer.

use qs_units::Vec3;

use crate::entity::Entity;
use crate::scene::SceneEntity;
use crate::view::Refdef;

/// What the client's last frame draws.
#[derive(Clone, Debug)]
pub(super) struct Drawn {
    /// `cl_visedicts`: the frame's visible entities and the temporary entities (CLIENT-5.6,
    /// CLIENT-6.4).
    pub(super) entities: Vec<SceneEntity>,
    /// The weapon's lerp state (CLIENT-7.3).
    pub(super) weapon: Entity,
    /// `r_refdef` as the view last built it, which stands while paused (VIEW-3.9).
    pub(super) view: Refdef,
    /// `cl.viewent`'s origin as the last scene placed it, before the dead, invisible or
    /// spectating view hid its model; `None` with no view model (H2-17.8).
    pub(super) view_model_origin: Option<Vec3>,
    /// Hexen II's `cl.light_level`: the light at the view model, which each move sends
    /// (H2-17.6, H2-17.8).
    pub(super) light_level: u8,
}

impl Default for Drawn {
    fn default() -> Self {
        Self {
            entities: Vec::new(),
            weapon: Entity::new(),
            view: Refdef::default(),
            view_model_origin: None,
            light_level: 0,
        }
    }
}
