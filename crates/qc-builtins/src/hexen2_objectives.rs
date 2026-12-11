// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 1997-1998 Raven Software Corp.
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from sezero/uhexen2@cdf6788628638b30fc5be9f739df5e547b381a03: engine/h2shared/pr_cmds.c, PF_updateInfoPlaque

//! The mission pack's objectives, `info_mask` and `info_mask2` (H2-4.24).

use crate::error::RuntimeError;

/// The objectives one mask holds.
const OBJECTIVES_PER_MASK: u32 = u32::BITS;
/// `mode & 1`, `FORCE_ON`: leave an objective already shown.
const FORCE_ON: u32 = 1;
/// `mode & 2`, `FORCE_OFF`: leave an objective already hidden.
const FORCE_OFF: u32 = 2;

/// Which objectives of `infolist.txt` the plaque shows, 0 to 31 in the first mask and 32 to
/// 63 in the second (H2-4.24).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Objectives {
    masks: [u32; 2],
}

impl Objectives {
    /// The masks, `info_mask` and `info_mask2`.
    #[must_use]
    pub const fn masks(self) -> [u32; 2] {
        self.masks
    }

    /// Sets the masks, as a new map's `map` command does (H2-4.24).
    pub const fn set_masks(&mut self, masks: [u32; 2]) {
        self.masks = masks;
    }

    /// `updateInfoPlaque(index, mode)`, `PF_updateInfoPlaque` (H2-4.24): the objective
    /// `argument`, the builtin's first argument as an `unsigned int`, shown or hidden in turn,
    /// unless `mode` has `FORCE_ON` and it is shown or `FORCE_OFF` and it is hidden.
    ///
    /// # Errors
    ///
    /// [`RuntimeError::Hexen2BadObjective`] for an index of 64 or more.
    pub fn update(&mut self, argument: u32, mode: u32) -> Result<(), RuntimeError> {
        let (mask, bit) = (
            argument.checked_div(OBJECTIVES_PER_MASK),
            argument.checked_rem(OBJECTIVES_PER_MASK),
        );
        let (Some(use_mask), Some(bit)) = (
            mask.and_then(|m| usize::try_from(m).ok())
                .and_then(|m| self.masks.get_mut(m)),
            bit,
        ) else {
            return Err(RuntimeError::Hexen2BadObjective { index: argument });
        };
        let check = 1_u32.checked_shl(bit).unwrap_or(0);
        let shown = *use_mask & check != 0;
        let forced = (mode & FORCE_ON != 0 && shown) || (mode & FORCE_OFF != 0 && !shown);
        if !forced {
            *use_mask ^= check;
        }
        Ok(())
    }
}
