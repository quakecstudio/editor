// SPDX-License-Identifier: GPL-3.0-or-later

//! The keys the window takes.

use eframe::egui::{Id, Ui};
use qs_layout::FOCUS_COMMANDS;
use qs_workbench::map::profile::MAP_RUN_PROFILE;

use super::Shell;
use super::area::{CentreTab, EDITOR_AREA};
use crate::keymap;
use crate::keymap::{Platform, Scope};
use crate::map::editor::MapAction;
use crate::map::profiles::ProfileAction;

impl Shell {
    /// The shortcuts pressed this frame: the palette's, and while it is closed each binding's
    /// command (`keymap`), the editor's own keys left to it while it has the keyboard.
    pub(super) fn keys(&mut self, ui: &Ui) {
        // While the game in the Game tab has the keyboard its keys are its own: Ctrl fires
        // and W runs, which together are no shortcut of the window's. Only the keys that
        // move the keyboard are taken, so it can always leave the game.
        let playing = self.game.slot.has_keyboard(ui.ctx());
        if !playing && ui.input_mut(|i| i.consume_shortcut(&keymap::OPEN_PALETTE)) {
            self.finder.close();
            self.open_palette();
            return;
        }
        if !playing && ui.input_mut(|i| i.consume_shortcut(&keymap::OPEN_FOLDER)) {
            self.open_folder();
            return;
        }
        if !playing && ui.input_mut(|i| i.consume_shortcut(&keymap::OPEN_FILE_FINDER)) {
            self.palette.close();
            self.features.editors.picker.0.close();
            self.finder.open();
            return;
        }
        if self.palette.is_open() || self.finder.is_open() {
            return;
        }
        // The editor, with its own undo history, takes its keys itself.
        // The editor takes its keys itself, and so does a field being typed in: there Cmd+Z
        // takes back the typing, not the project's last edit.
        let editing =
            ui.memory(|m| m.has_focus(Id::unique(EDITOR_AREA))) || ui.ctx().text_edit_focused();
        // P4-37: an edit of the keymap file takes effect on the next frame.
        let registry = self.session.registry();
        let bindable = |id: &str| keymap::bindable(registry, id);
        self.settings.keymap.reload_if_changed(&bindable);
        let map_shown =
            self.centre_tab == CentreTab::Map && self.session.context().workbench.map().is_some();
        let in_view = map_shown && self.features.map.map_editor.has_keyboard();
        for binding in self.settings.keymap.in_match_order() {
            let taken = match binding.scope {
                // A key the map view takes itself is the view's while it has the keyboard.
                Scope::Everywhere => !(in_view && Platform::HERE.is_view_key(binding.shortcut)),
                Scope::Shell => !editing,
                Scope::Map => !editing && map_shown,
                Scope::MapView => in_view,
            };
            // The map editor takes these itself, with what it holds.
            if !taken || keymap::MAP_EDITOR_KEYS.contains(&binding.command.as_str()) {
                continue;
            }
            if playing && !Self::leaves_the_game(&binding.command) {
                continue;
            }
            if !ui.input_mut(|i| i.consume_shortcut(&binding.shortcut)) {
                continue;
            }
            // A profile run by its key shows its notice and reads the portals again, as the
            // button's does.
            if binding.command == MAP_RUN_PROFILE {
                self.with_map(|map, commands| {
                    map.map_actions(commands, vec![MapAction::Profile(ProfileAction::Run)]);
                });
                continue;
            }
            self.run_chosen(&binding.command);
        }
    }

    /// Whether the key of `command` is taken from a game that has the keyboard: a focus
    /// key, which lets the keyboard leave it, and only where the platform's modifier is Cmd.
    /// Where it is Ctrl the focus keys are Ctrl with 1 to 4, Quake's fire with a weapon's
    /// number, so there the game keeps every key and a click outside it takes the keyboard.
    pub(crate) fn leaves_the_game(command: &str) -> bool {
        // L-73: the full-screen key is the IDE's on every platform; Quake has no use for
        // Alt+Enter.
        command == qs_layout::TOGGLE_GAME_FULL_SCREEN
            || (Platform::HERE == Platform::Mac && FOCUS_COMMANDS.contains(&command))
    }
}
