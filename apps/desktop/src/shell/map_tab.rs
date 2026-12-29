// SPDX-License-Identifier: GPL-3.0-or-later

//! The Map tab: the map editor, and the view of a compiled map.

use eframe::egui;
use eframe::egui::Ui;
use qs_map_edit::MAP_GENERATE;
use qs_map_edit::MapGame as _;
use qs_render::{Camera, MapMesh};

use super::Shell;
use super::area::{Area, CentreTab};
use super::game::PREVIEW_POLL;
use crate::map::feature::{Budgeting, MapFeature};
use crate::map::view;
use crate::map::view::MapView;
use crate::strings::Text;

/// How often the open map is backed up while it has unsaved edits, in seconds (P6-20).
pub(crate) const MAP_BACKUP_INTERVAL: f64 = 60.0;

impl Shell {
    /// Shows `mesh` in the map view from `camera`, and the view; false when the window has no
    /// wgpu device to draw it with.
    pub fn show_map(&mut self, mesh: &MapMesh, camera: Camera) -> bool {
        let Some(state) = &self.render_state else {
            return false;
        };
        view::install(state, mesh);
        self.features.map.map = Some(MapView::new(camera));
        self.centre_tab = CentreTab::Map;
        true
    }

    /// The map view, once a map is shown.
    #[must_use]
    pub const fn map_view(&self) -> Option<&MapView> {
        self.features.map.map.as_ref()
    }

    /// Whether a pane of the map view has the keyboard, where the map's keys are taken.
    #[must_use]
    pub fn map_has_keyboard(&self) -> bool {
        self.map_shown() && self.features.map.map_editor.has_keyboard()
    }

    /// Gives the map view the keyboard when it is next drawn, for a Map menu item chosen
    /// while a field or a panel had it (P7-17).
    pub fn give_map_keyboard(&mut self) {
        self.features.map.map_editor.take_keyboard();
    }

    /// Whether a map shows in the centre: what the Map menu's items act on.
    #[must_use]
    pub fn map_shown(&self) -> bool {
        self.centre_tab == CentreTab::Map && self.session.context().workbench.map().is_some()
    }

    /// Makes a random level in the open project and shows it in the map tab (L-48). When
    /// none is made the toolbar says why, as it does for Play, and the guide to the game's
    /// files opens when the game is what it lacked. An open map with unsaved edits is not
    /// replaced: the level would take its place.
    pub fn new_random_map(&mut self) {
        let context = self.session.context();
        let unsaved = context
            .workbench
            .map()
            .is_some_and(qs_map_edit::MapDocument::is_unsaved);
        let no_game = context.workbench.root().is_some()
            && context
                .preview
                .game_base_path(context.workbench.played_game())
                .is_none();
        let result = if unsaved {
            Err(Text::RandomMapUnsaved.get().to_owned())
        } else {
            self.session
                .execute(
                    MAP_GENERATE,
                    serde_json::Value::Object(serde_json::Map::new()),
                )
                .map(|_| ())
                .map_err(|error| error.to_string())
        };
        match result {
            Ok(()) => {
                self.centre_tab = CentreTab::Map;
                self.notice = None;
            }
            Err(error) => {
                tracing::warn!(%error, "no random map was made");
                if no_game && !unsaved {
                    self.show_game_guide();
                }
                self.notice = Some(error);
            }
        }
    }

    /// Draws the map editor in the Map tab when a map is open, running what it asks for;
    /// whether it did.
    pub(super) fn map_tab(&mut self, ui: &mut Ui) -> bool {
        let settings = *self.layout();
        // The format a map's compile is in, which the lit view reads it in (H2-31.4).
        let played = self.session.context().workbench.played_game().maps();
        let Some(document) = self.session.context().workbench.map() else {
            return false;
        };
        let editor = &mut self.features.map.map_editor;
        let theme = &self.theme;
        let state = self.render_state.as_ref();
        // The map editor keeps a least height for its view and browser; when the centre is
        // shorter, as with large text (P7-12), the tab scrolls rather than drawing under the
        // bottom panel. Only its scroll bar scrolls it: the wheel and drags are the view's.
        let height = ui.available_height();
        let actions = egui::ScrollArea::vertical()
            .id_salt(Area::MapTab)
            .scroll_source(egui::scroll_area::ScrollSource {
                scroll_bar: true,
                drag: egui::scroll_area::DragScroll::Never,
                mouse_wheel: false,
            })
            .show(ui, |ui| {
                let size = egui::vec2(ui.available_width(), height);
                ui.allocate_ui(size, |ui| {
                    editor.ui(ui, theme, document, (&settings, state, played))
                })
                .inner
            })
            .inner;
        self.with_map(|map, commands| map.map_actions(commands, actions));
        if let Some(text) = self.features.map.take_copied() {
            ui.ctx().copy_text(text);
        }
        self.with_map(MapFeature::refresh_map_outline);
        if self.with_map(MapFeature::refresh_map_review) {
            // The Properties panel, drawn before the map this frame, shows them on the next.
            ui.ctx().request_repaint();
        }
        // L-79: the engine limits of a map just compiled, made on their own thread and looked
        // for again soon.
        match self.with_map(MapFeature::refresh_map_budget) {
            Budgeting::Idle => {}
            Budgeting::Shown => ui.ctx().request_repaint(),
            Budgeting::Running => ui.ctx().request_repaint_after(PREVIEW_POLL),
        }
        // A playability check running on its own thread is looked for again soon (L-77).
        if self.with_map(MapFeature::poll_playability) {
            ui.ctx().request_repaint_after(PREVIEW_POLL);
        }
        if let Some(document) = self.session.context().workbench.map()
            && let Some(show) = self.features.map.map_editor.filter_stale(document.edits())
            && let Err(error) = self.with_map(|map, commands| map.filter_map(commands, show))
        {
            tracing::warn!(%error, "the map filter was not found again");
            self.features
                .map
                .map_editor
                .set_refused(Some(error.to_string()));
        }
        if let Some(document) = self.session.context().workbench.map()
            && self.features.map.map_editor.keys_stale(document.revision())
        {
            self.with_map(MapFeature::refresh_map_keys);
            // The Properties panel, drawn before the map this frame, shows them on the next.
            ui.ctx().request_repaint();
        }
        true
    }

    /// Puts the map editor's 3D camera at `camera`, as a showcase or a script looks from.
    pub const fn set_map_camera(&mut self, camera: Camera) {
        self.features.map.map_editor.set_camera(camera);
    }

    /// Brings the map editor up to date with the open map, whichever tab is shown: another map
    /// opened, its backup (P6-20), and what other programs wrote to its files.
    pub(super) fn follow_map(&mut self, ctx: &egui::Context) {
        self.with_map(MapFeature::sync_map);
        self.with_map(|map, commands| map.back_up_map(commands, ctx));
        self.with_map(|map, commands| map.watch_disk(commands, ctx));
    }

    /// Draws the compiled map given to [`Shell::show_map`]; false when there is none.
    pub(super) fn compiled_map(&mut self, ui: &mut Ui) -> bool {
        let Some(map) = &mut self.features.map.map else {
            return false;
        };
        map.ui(ui);
        true
    }
}
