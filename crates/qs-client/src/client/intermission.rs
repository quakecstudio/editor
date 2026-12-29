// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 QuakeC Studio contributors

//! The intermission, the finale and the cutscene, and the keys and menus they hold back.

use crate::client::{Client, hexen2};
use qc_vm::convert::double_to_float;
use qs_sim::keys::K_ESCAPE;

use crate::client::game_state::GameState;
use crate::client::hexen2::Hexen2;

/// Which intermission `cl.intermission` shows (AGPLAY-2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntermissionKind {
    /// A level's end: Quake's `svc_intermission`, and Hexen II's screens but its finales.
    LevelEnd,
    /// The game's end: Quake's `svc_finale` and `svc_cutscene`, and Hexen II's intermissions
    /// 6 to 10, its end screens, the bundle's finale and the mission pack's end.
    Finale,
}

/// `cl.intermission` for `svc_intermission`, the level's end.
pub(super) const INTERMISSION_LEVEL_END: i32 = 1;
/// `cl.intermission` for `svc_finale` (CLIENT-1.4).
pub(super) const INTERMISSION_FINALE: i32 = 2;

/// `cl.intermission` for `svc_cutscene`.
pub(super) const INTERMISSION_CUTSCENE: i32 = 3;

impl Client {
    /// `cl.intermission`: 0, or 1 to 3 (CLIENT-1.4).
    #[must_use]
    pub const fn intermission(&self) -> i32 {
        self.level.intermission
    }

    /// Which intermission shows, `None` while the level plays (AGPLAY-2.3).
    #[must_use]
    pub fn intermission_kind(&self) -> Option<IntermissionKind> {
        match (&self.state, self.level.intermission) {
            (_, 0) => None,
            (GameState::Hexen2(_), number) if hexen2::FINALES.contains(&number) => {
                Some(IntermissionKind::Finale)
            }
            (GameState::Hexen2(_), _) | (_, INTERMISSION_LEVEL_END) => {
                Some(IntermissionKind::LevelEnd)
            }
            (GameState::Quake | GameState::QuakeWorld(_), _) => Some(IntermissionKind::Finale),
        }
    }

    /// `cl.completed_time`.
    #[must_use]
    pub const fn completed_time(&self) -> f32 {
        self.level.completed_time
    }

    /// Hexen II's `M_NewMissionPackGame`'s `CL_SetupIntermission (12)` (H2-27.6): the
    /// screen before the mission pack's first map, with no server, its time counted from
    /// "`cl.completed_time = realtime;`". `false` for another game's client.
    pub fn start_menu_intermission(&mut self) -> bool {
        let Some(hexen2) = (match &mut self.state {
            GameState::Hexen2(state) => Some(&mut **state),
            GameState::Quake | GameState::QuakeWorld(_) => None,
        }) else {
            return false;
        };
        let Ok(number) = hexen2.setup_intermission(hexen2::MENU_INTERMISSION) else {
            return false;
        };
        self.level.intermission = number;
        self.level.completed_time = double_to_float(self.clock.realtime);
        true
    }

    /// Whether `key` going down ends the menu's intermission 12 with `map keep1` (H2-27.6):
    /// "`if (cl.intermission == 12 && down)`", reached by any key but Escape, which
    /// `Key_Event` sends to the menu and returns.
    #[must_use]
    pub fn key_starts_mission(&self, key: u8) -> bool {
        key != K_ESCAPE
            && match &self.state {
                GameState::Hexen2(_) => true,
                GameState::Quake | GameState::QuakeWorld(_) => false,
            }
            && self.level.intermission == hexen2::MENU_INTERMISSION
    }

    /// Whether the intermission hides the console and the menus,
    /// "`if (!(cl.intermission_flags & INTERMISSION_NO_MENUS))`" (H2-27.6).
    #[must_use]
    pub fn menus_hidden(&self) -> bool {
        self.level.intermission != 0
            && match &self.state {
                GameState::Hexen2(state) => Some(&**state),
                GameState::Quake | GameState::QuakeWorld(_) => None,
            }
            .and_then(Hexen2::intermission)
            .is_some_and(|screen| screen.flags & hexen2::NO_MENUS != 0)
    }
}
