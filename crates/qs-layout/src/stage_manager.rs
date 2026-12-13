// SPDX-License-Identifier: GPL-3.0-or-later

//! macOS Stage Manager (L-144): with it on, a window of another process that comes forward
//! takes a stage of its own and moves this window into the strip at the side, so the preview
//! host's docked window would hide the IDE behind it. The game then plays in the Game tab, in
//! this process, whatever place the layout gives it, and the IDE stays on screen beside it;
//! Pop Out and full screen then act on the game where it plays (L-167).

use crate::GamePlace;

/// The system tool that reads macOS's settings.
#[cfg(target_os = "macos")]
const DEFAULTS: &str = "/usr/bin/defaults";

/// The setting that says whether Stage Manager is on: `GloballyEnabled` of
/// `com.apple.WindowManager`, `1` when it is.
#[cfg(target_os = "macos")]
const SETTING: [&str; 3] = ["read", "com.apple.WindowManager", "GloballyEnabled"];

/// Whether macOS Stage Manager is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StageManager {
    /// It is not, or the system has none.
    #[default]
    Off,
    /// It is: another process's window comes forward on a stage of its own.
    On,
}

impl StageManager {
    /// What the system says now: macOS's setting, read once as the app starts; off elsewhere,
    /// and when the setting cannot be read.
    #[must_use]
    pub fn read() -> Self {
        #[cfg(target_os = "macos")]
        {
            match std::process::Command::new(DEFAULTS).args(SETTING).output() {
                Ok(output) if output.status.success() => {
                    Self::of_setting(&String::from_utf8_lossy(&output.stdout))
                }
                Ok(_) => Self::Off,
                Err(error) => {
                    tracing::warn!(%error, "Stage Manager's setting was not read");
                    Self::Off
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            Self::Off
        }
    }

    /// The state `GloballyEnabled`'s value, as `defaults read` prints it, gives.
    #[must_use]
    pub fn of_setting(value: &str) -> Self {
        if value.trim() == "1" {
            Self::On
        } else {
            Self::Off
        }
    }

    /// Where the game plays when the layout puts it in `place`: the Game tab in place of the
    /// preview host's window while Stage Manager is on.
    #[must_use]
    pub const fn place(self, place: GamePlace) -> GamePlace {
        match (self, place) {
            (Self::On, GamePlace::Window) => GamePlace::Tab,
            (Self::On | Self::Off, place) => place,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::StageManager;
    use crate::GamePlace;

    // No spec statement: L-144: `defaults read com.apple.WindowManager GloballyEnabled` prints 1
    // when Stage Manager is on; anything else is off
    #[test]
    fn the_setting_is_on_only_when_it_says_1() {
        assert_eq!(StageManager::of_setting("1\n"), StageManager::On);
        for off in ["0\n", "", "true", "10"] {
            assert_eq!(StageManager::of_setting(off), StageManager::Off, "{off:?}");
        }
    }

    // No spec statement: L-144, ENG-9: with Stage Manager on the game the layout docks in the
    // preview host's window plays in the Game tab, keeping the IDE on screen; the other places
    // and Stage Manager off change nothing
    #[test]
    fn stage_manager_keeps_the_game_in_the_ide() {
        let on = StageManager::On;
        assert_eq!(on.place(GamePlace::Window), GamePlace::Tab);
        assert_eq!(on.place(GamePlace::Tab), GamePlace::Tab);
        assert_eq!(on.place(GamePlace::Popped), GamePlace::Popped);
        for place in [GamePlace::Window, GamePlace::Tab, GamePlace::Popped] {
            assert_eq!(StageManager::Off.place(place), place);
        }
    }
}
