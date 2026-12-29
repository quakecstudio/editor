// SPDX-License-Identifier: GPL-3.0-or-later

//! What the tests read of the window, or do to it without waiting for a clock or a model.

use std::path::PathBuf;

use qs_map_edit::uv::FaceRef;
use qs_workbench::game_files::GameFiles;

use super::Shell;
use crate::agent::ThreadIndex;
use crate::editor::{Editor, Request};
use crate::fallback::SystemFonts;
use crate::features::Commands;
use crate::map::editor::MapEditor;
use crate::multibuffer::Multibuffer;

impl Shell {
    /// The editor of the second pane, while the editor is split (P4-32).
    #[cfg(test)]
    pub(crate) const fn second_pane_editor(&self) -> Option<&Editor> {
        self.features.editors.second.as_ref()
    }

    /// The editor, once it has drawn a file.
    #[cfg(test)]
    pub(crate) const fn editor(&self) -> Option<&Editor> {
        self.features.editors.editor.as_ref()
    }

    /// The editor, once it has drawn a file, to change.
    #[cfg(test)]
    pub(crate) const fn editor_mut(&mut self) -> Option<&mut Editor> {
        self.features.editors.editor.as_mut()
    }

    /// Replaces the system font fallback, as a test does to choose what the "system" has.
    #[cfg(test)]
    pub(crate) fn set_system_fonts(&mut self, fonts: SystemFonts) {
        self.system_fonts = fonts;
    }

    /// The system fonts given to egui so far.
    #[cfg(test)]
    pub(crate) fn system_fonts_added(&self) -> usize {
        self.system_fonts.added()
    }

    /// Takes `files` as what the look for the game found, whatever this machine has.
    #[cfg(test)]
    pub(crate) fn assume_game_found(&mut self, files: GameFiles) {
        let commands = Commands::new(&mut self.session, &mut self.notice);
        self.features.project.assume_found(&commands, files);
    }

    /// Waits for an inline edit's answer and shows it. For tests.
    #[cfg(test)]
    pub(crate) fn wait_inline(&mut self) {
        if let Some(answer) = self.features.agent.wait_inline() {
            self.show_inline(answer);
        }
    }

    /// Waits for the next thing agent thread `index`'s model sends and takes it; `false` when
    /// its model has ended. For tests.
    #[cfg(test)]
    pub(crate) fn wait_agent(&mut self, index: ThreadIndex) -> bool {
        self.features.agent.panel.wait(&mut self.session, index)
    }

    /// Waits for external agent thread `index` to say something and takes it. For the tests,
    /// which are Unix's.
    #[cfg(all(test, unix))]
    pub(crate) fn wait_external_agent(&mut self, index: usize) -> bool {
        let session = &mut self.session;
        self.features
            .agent
            .panel
            .external_thread(index)
            .is_some_and(|thread| thread.wait(session))
    }

    /// What the last export did, for tests.
    #[cfg(test)]
    pub(crate) const fn export_note(&self) -> Option<&Result<PathBuf, String>> {
        self.features.project.export_note.as_ref()
    }

    /// What the toolbar says went wrong, for tests.
    #[cfg(test)]
    pub(crate) fn toolbar_error(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Takes `paths` as the watcher does when another program wrote them, for tests, which
    /// do not wait on the clock.
    #[cfg(test)]
    pub(crate) fn files_written(&mut self, paths: Vec<PathBuf>) {
        self.with_map(|map, commands| map.files_changed(commands, paths));
    }

    /// Selects these faces of the open map for the UV editor, as Alt-clicks would.
    #[cfg(test)]
    pub(crate) fn select_map_faces(&mut self, faces: &[FaceRef]) {
        self.features.map.map_editor.select_faces(faces);
    }

    /// The map editor, for tests to find where it drew the map's entities.
    #[cfg(test)]
    pub(crate) const fn map_editor(&self) -> &MapEditor {
        &self.features.map.map_editor
    }

    /// Whether the check that the map can be finished, started by a compile, is still running
    /// on its own thread (L-77).
    #[cfg(test)]
    pub(crate) const fn checking_playability(&self) -> bool {
        self.features.map.checking_playability()
    }

    /// Whether the map's budget, which a compile starts, is still being made on its own
    /// thread (L-79).
    #[cfg(test)]
    pub(crate) const fn making_budget(&self) -> bool {
        self.features.map.making_budget()
    }

    /// Runs what the editor asked for, as a frame would after the editor drew.
    #[cfg(test)]
    pub(crate) fn handle_requests_for_test(&mut self, requests: Vec<Request>) {
        self.handle(requests);
    }

    /// The multibuffer the Search tab shows (P4-33).
    #[cfg(test)]
    pub(crate) const fn multibuffer(&self) -> &Multibuffer {
        &self.features.editors.multibuffer
    }
}
