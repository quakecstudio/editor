// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! What the server says of the client's own player.

use qs_units::Vec3;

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

/// `DEFAULT_VIEWHEIGHT` (CLIENT-3.1).
pub const CLIENT_DEFAULT_VIEWHEIGHT: f32 = 22.0;
/// `MAX_CL_STATS` (CLIENT-1.4).
pub const CLIENT_MAX_STATS: usize = 32;

/// The items whose pickup time is kept, `client.h`'s "`float item_gettime[32];`".
pub(super) const ITEM_TIMES: usize = 32;

/// `STAT_HEALTH` to `STAT_MONSTERS`: the indices into the stats (CLIENT-3).
pub mod stat {
    /// `STAT_HEALTH`.
    pub const HEALTH: usize = 0;
    /// `STAT_FRAGS`.
    pub const FRAGS: usize = 1;
    /// `STAT_WEAPON`.
    pub const WEAPON: usize = 2;
    /// `STAT_AMMO`.
    pub const AMMO: usize = 3;
    /// `STAT_ARMOR`.
    pub const ARMOR: usize = 4;
    /// `STAT_WEAPONFRAME`.
    pub const WEAPONFRAME: usize = 5;
    /// `STAT_SHELLS`.
    pub const SHELLS: usize = 6;
    /// `STAT_NAILS`.
    pub const NAILS: usize = 7;
    /// `STAT_ROCKETS`.
    pub const ROCKETS: usize = 8;
    /// `STAT_CELLS`.
    pub const CELLS: usize = 9;
    /// `STAT_ACTIVEWEAPON`.
    pub const ACTIVEWEAPON: usize = 10;
    /// `STAT_TOTALSECRETS`.
    pub const TOTALSECRETS: usize = 11;
    /// `STAT_TOTALMONSTERS`.
    pub const TOTALMONSTERS: usize = 12;
    /// `STAT_SECRETS`.
    pub const SECRETS: usize = 13;
    /// `STAT_MONSTERS`.
    pub const MONSTERS: usize = 14;
}
