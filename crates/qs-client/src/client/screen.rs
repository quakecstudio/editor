// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! What is drawn over the view: the centre print, the scoreboard and the loading plaque.

use super::Scores;
use crate::hud::CenterPrint;
use crate::screen::{Plaque, ScreenState};

/// The client's screen.
#[derive(Clone, Debug)]
pub(super) struct Screen {
    /// The screen's clock and counts (VIEW-7).
    pub(super) state: ScreenState,
    /// `scr_drawloading` (VIEW-7.7).
    pub(super) plaque: Plaque,
    /// The centre print (HUD-3).
    pub(super) center: CenterPrint,
    /// `+showscores` (HUD-1.1).
    pub(super) showscores: Scores,
    /// QuakeWorld's `+showteamscores` (QW-16.8).
    pub(super) showteamscores: Scores,
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            state: ScreenState::default(),
            plaque: Plaque::Hidden,
            center: CenterPrint::default(),
            showscores: Scores::Hidden,
            showteamscores: Scores::Hidden,
        }
    }
}

impl Screen {
    /// `CL_ClearState`'s: the plaque and the centre print go. `sb_showscores` and
    /// `sb_showteamscores` are `sbar.c`'s, not `cl`'s, so they stay.
    pub(super) fn cleared(&self) -> Self {
        Self {
            state: self.state,
            showscores: self.showscores,
            showteamscores: self.showteamscores,
            ..Self::default()
        }
    }
}
