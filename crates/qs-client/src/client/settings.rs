// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! What the host sets the client to, which a new level keeps.

use super::LerpSettings;
use crate::hud::Layout;
use crate::particles::PART_GRAVITY;
use crate::screen::ScreenSettings;
use crate::view::ViewSettings;

/// The client's settings.
#[derive(Clone, Copy, Debug)]
pub(super) struct Settings {
    pub(super) lerp: LerpSettings,
    pub(super) view: ViewSettings,
    /// The `screen.c` and `console.c` settings (VIEW-7.1).
    pub(super) screen: ScreenSettings,
    /// The 2D layout the host draws in (REND-13.10).
    pub(super) layout: Layout,
    /// `sv_gravity` for the particles (PART-3.1).
    pub(super) gravity: f32,
    /// The server's `teamplay`, which Rogue's face reads (HUD-5.4).
    pub(super) teamplay: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            lerp: LerpSettings::default(),
            view: ViewSettings::default(),
            screen: ScreenSettings::default(),
            layout: Layout::GlQuake,
            gravity: PART_GRAVITY,
            teamplay: 0.0,
        }
    }
}
