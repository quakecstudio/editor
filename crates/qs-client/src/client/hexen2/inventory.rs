// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! What `svc_update_inv` sends of the player's edict, `cl.v` (H2-18.10).

use super::{PUZZLE_PIECES, SC1_FIELDS, SC2_FIELDS};

/// `cl.v`, and the puzzle pieces and objectives beside it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Inventory {
    /// `cl.v`'s fields `svc_update_inv` sends, by [`SC1_FIELDS`] and [`SC2_FIELDS`].
    pub(super) sc1: [f32; SC1_FIELDS.len()],
    pub(super) sc2: [f32; SC2_FIELDS.len()],
    /// `cl.puzzle_pieces`.
    pub(super) puzzle_pieces: [Vec<u8>; PUZZLE_PIECES],
    /// `cl.info_mask` and `cl.info_mask2`, the mission pack's objectives.
    pub(super) info_masks: [u32; 2],
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            sc1: [0.0; SC1_FIELDS.len()],
            sc2: [0.0; SC2_FIELDS.len()],
            puzzle_pieces: Default::default(),
            info_masks: [0; 2],
        }
    }
}
