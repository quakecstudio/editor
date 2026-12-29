// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! What the server says of the client's own player.

use qs_units::Vec3;

use super::{CLIENT_DEFAULT_VIEWHEIGHT, CLIENT_MAX_STATS, ITEM_TIMES};
use crate::view::{AXES, Footing};

/// The client's own player, `client_state_t`'s fields of it.
#[derive(Clone, Debug)]
pub(super) struct Player {
    /// `cl.mvelocity` and `cl.velocity` (CLIENT-3.1, CLIENT-5.3).
    pub(super) mvelocity: [Vec3; 2],
    pub(super) velocity: Vec3,
    /// `cl.viewangles`.
    pub(super) viewangles: [f32; AXES],
    pub(super) viewheight: f32,
    pub(super) idealpitch: f32,
    pub(super) punchangle: [f32; AXES],
    pub(super) items: i32,
    pub(super) item_gettime: [f32; ITEM_TIMES],
    pub(super) onground: Footing,
    pub(super) inwater: bool,
    pub(super) stats: [i32; CLIENT_MAX_STATS],
    /// The command's `forwardmove`, for the pitch drift (VIEW-2.2).
    pub(super) forwardmove: f32,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            mvelocity: [Vec3::from([0.0; AXES]); 2],
            velocity: Vec3::from([0.0; AXES]),
            viewangles: [0.0; AXES],
            viewheight: CLIENT_DEFAULT_VIEWHEIGHT,
            idealpitch: 0.0,
            punchangle: [0.0; AXES],
            items: 0,
            item_gettime: [0.0; ITEM_TIMES],
            onground: Footing::InAir,
            inwater: false,
            stats: [0; CLIENT_MAX_STATS],
            forwardmove: 0.0,
        }
    }
}
