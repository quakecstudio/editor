// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! What the host sets the client to, which a new level keeps.

use qs_sim::client_program::Scores as ProgramScores;

use crate::client::Client;
use crate::client::hud::Scores;
use crate::entity::LerpSettings;
use crate::hud::{CenterWrap, Layout};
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

/// The eye's offsets, which V_RenderView zeroes in multiplayer (VIEW-6.1).
const OFFSET_SETTINGS: [&str; 3] = ["scr_ofsx", "scr_ofsy", "scr_ofsz"];

impl Client {
    /// Changes the interpolation settings.
    pub const fn set_lerp(&mut self, lerp: LerpSettings) {
        self.settings.lerp = lerp;
    }

    /// Changes how the next centre print is kept, as `scr_usekfont` says (RRE-5.2).
    pub const fn set_center_wrap(&mut self, wrap: CenterWrap) {
        self.screen.center.set_wrap(wrap);
    }

    /// Changes the view settings (VIEW-6.2): bounded as `SCR_CalcRefdef` bounds them, and in
    /// Quake with more than one client the eye's offsets zeroed, "`// don't allow cheats in
    /// multiplayer`" (VIEW-6.1). Each setting moved is returned with its value, for the host to
    /// set as `Cvar_Set` does.
    #[must_use]
    pub fn set_view_settings(&mut self, mut settings: ViewSettings) -> Vec<(&'static str, f32)> {
        let mut moved = settings.bound(self.state.refdef_bounds());
        if self.state.holds_eye_offsets() && self.level.maxclients > 1 {
            for (name, offset) in OFFSET_SETTINGS.into_iter().zip(&mut settings.offsets) {
                if *offset != 0.0 {
                    *offset = 0.0;
                    moved.push((name, 0.0));
                }
            }
        }
        self.settings.view = settings;
        moved
    }

    /// The view settings.
    #[must_use]
    pub const fn view_settings(&self) -> &ViewSettings {
        &self.settings.view
    }

    /// `sv_gravity`, which the particles fall by (PART-3.1).
    pub const fn set_gravity(&mut self, gravity: f32) {
        self.settings.gravity = gravity;
    }

    /// The command's forward move, for the pitch drift (VIEW-2.2).
    pub const fn set_forwardmove(&mut self, forwardmove: f32) {
        self.player.forwardmove = forwardmove;
    }

    /// `+showscores` and `-showscores` (HUD-1.1).
    pub const fn set_showscores(&mut self, scores: Scores) {
        self.screen.showscores = scores;
    }

    /// QuakeWorld's `+showteamscores` and `-showteamscores`, `Sbar_ShowTeamScores` and
    /// `Sbar_DontShowTeamScores` (QW-16.8).
    pub const fn set_showteamscores(&mut self, scores: Scores) {
        self.screen.showteamscores = scores;
    }

    /// The scoreboards that the player asks for, as a client's program is told of them.
    #[must_use]
    pub const fn shown_scores(&self) -> ProgramScores {
        match (self.screen.showscores, self.screen.showteamscores) {
            (Scores::Hidden, Scores::Hidden) => ProgramScores::Hidden,
            (Scores::Shown, Scores::Hidden) => ProgramScores::Players,
            (Scores::Hidden, Scores::Shown) => ProgramScores::Teams,
            (Scores::Shown, Scores::Shown) => ProgramScores::Both,
        }
    }

    /// The server's `teamplay` setting, which id's status bar reads from the server's
    /// variable: Rogue draws its team colours in teams 4 to 6 (HUD-5.4).
    pub const fn set_teamplay(&mut self, teamplay: f32) {
        self.settings.teamplay = teamplay;
    }

    /// The 2D layout the host draws the screen in, its look's (REND-13.10).
    pub const fn set_layout(&mut self, layout: Layout) {
        self.settings.layout = layout;
    }

    /// The `screen.c` and `console.c` settings as the host reads them each frame (VIEW-7.1).
    pub const fn set_screen_settings(&mut self, settings: ScreenSettings) {
        self.settings.screen = settings;
    }

    /// The `screen.c` and `console.c` settings the client last read (VIEW-7.1).
    #[must_use]
    pub const fn screen_settings(&self) -> ScreenSettings {
        self.settings.screen
    }

    /// The host's clock, `realtime`, for this frame.
    pub const fn set_realtime(&mut self, realtime: f64) {
        self.clock.realtime = realtime;
    }
}
