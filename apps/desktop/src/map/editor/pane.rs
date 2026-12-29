// SPDX-License-Identifier: GPL-3.0-or-later

//! One pane of the map view for one frame: [`MapEditor::pane`] lists the steps in order, from
//! taking the keyboard to drawing.

use std::collections::BTreeSet;

use eframe::egui::{self, Pos2, Rect, Response, Role, Sense, Ui, WidgetInfo};
use qs_map_edit::{EntityIndex, MAP_SAVE, MapReport};
use qs_units::DVec3;

use crate::keymap;
use crate::map::browser::ClassDrag;
use crate::map::groups::overview_keys;
use crate::map::panes::{Pane, Projection};
use crate::map::prefabs::PrefabDrag;
use crate::map::tools::PaneInput;
use crate::map::tools::{MapTool, PickMode};
use crate::pick::{Answer, Pick};
use crate::theme::Theme;
use qs_layout::ViewKey;

use super::actions::{ClipboardAction, MapAction, ViewSetting};
use super::camera::Framing;
use super::shortcuts::{arrange_keys, grid_key, selection_keys};
use super::{Keyboard, MapEditor};

/// How far in front of the camera a class dropped into the view is placed, in map units.
const PLACE_DISTANCE: f32 = 256.0;

/// What every pane of one frame of the view reads.
#[derive(Clone, Copy)]
pub(super) struct Frame<'a> {
    /// The entities not drawn.
    pub(super) hidden: &'a BTreeSet<EntityIndex>,
    /// The entity selected.
    pub(super) selected: Option<EntityIndex>,
    /// The map's last check, while it is current (P6-11).
    pub(super) report: Option<&'a MapReport>,
}

/// One pane while its frame is worked out: where it is, how it shows the map, and what the
/// pointer does in it.
pub(super) struct PaneFrame<'a> {
    /// What every pane reads.
    pub(super) frame: Frame<'a>,
    /// Which view it is.
    pub(super) pane: Pane,
    /// Where it is in the window.
    pub(super) area: Rect,
    /// How a point of the map is drawn in it.
    pub(super) projection: Projection,
    /// What the pointer did in it this frame.
    pub(super) response: Response,
    /// The entities selected as the frame began: the document's own and those added with Shift.
    pub(super) selection: BTreeSet<EntityIndex>,
    /// Where the pointer is, when it is over the pane.
    pub(super) pointer: Option<Pos2>,
}

impl MapEditor {
    /// One pane of the view in `area`: its camera, keys, picking, linking, drops, menu and
    /// drawing, in that order; what it asked for.
    pub(super) fn pane(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        pane: Pane,
        area: Rect,
        frame: Frame<'_>,
    ) -> Vec<MapAction> {
        let response = self.pane_response(ui, pane, area);
        let Some(projection) = self.move_camera(ui, &response, (pane, area), frame.hidden) else {
            return Vec::new();
        };
        let at = PaneFrame {
            frame,
            pane,
            area,
            projection,
            selection: self.selection(frame.selected),
            pointer: ui
                .ctx()
                .pointer_latest_pos()
                .filter(|at| area.contains(*at)),
            response,
        };
        let mut actions = Vec::new();
        if at.response.has_focus() {
            actions.extend(self.pane_keys(ui, &at));
        }
        actions.extend(self.clicks(ui, &at));
        actions.extend(self.finish_link(&at));
        self.answer_command_line(ui, &at);
        actions.extend(self.drops(&at));
        actions.extend(self.context_menu(&at));
        if at.response.has_focus() {
            actions.extend(self.clipboard(ui, &at));
        }
        let centres = self.draw(ui, theme, &at);
        if pane == Pane::Perspective {
            self.centres = centres;
        }
        actions
    }

    /// The entities selected: `selected`, the document's own, and those added with Shift.
    pub(super) fn selection(&self, selected: Option<EntityIndex>) -> BTreeSet<EntityIndex> {
        selected
            .into_iter()
            .chain(self.also.iter().copied())
            .collect()
    }

    /// The pane as egui's widget: it takes the keyboard on a click or when a command asked, and
    /// notes where the context menu opens.
    fn pane_response(&mut self, ui: &Ui, pane: Pane, area: Rect) -> Response {
        let response = ui.interact(
            area,
            egui::Id::unique(core::any::TypeId::of::<Self>()).with(pane),
            Sense::click_and_drag(),
        );
        response.widget_info(|| WidgetInfo::labeled(Role::Unknown, true, pane.text().get()));
        let asked = std::mem::take(&mut self.keyboard_asked) == Keyboard::Here;
        if response.clicked() || response.secondary_clicked() || asked {
            response.request_focus();
        }
        if response.secondary_clicked() {
            self.menu_at = response
                .interact_pointer_pos()
                .or_else(|| ui.ctx().pointer_latest_pos());
        }
        response
    }

    /// The keys of the pane with the keyboard. The order matters: a key is taken by the first
    /// step that reads it.
    fn pane_keys(&mut self, ui: &Ui, at: &PaneFrame<'_>) -> Vec<MapAction> {
        let mut actions = Vec::new();
        self.keyboard = Keyboard::Here;
        // Escape while the command line waits for a click gives its command up.
        if self.answering.asked.is_some() && ui.input_mut(|i| keymap::pressed(i, ViewKey::Cancel)) {
            self.answering.answer = Some(Answer::GaveUp);
        }
        self.tools.tool_keys(ui);
        if ui.input_mut(|i| keymap::pressed(i, ViewKey::Cancel))
            && self.linking.picking.take().is_none()
            && !self.tools.cancel()
        {
            self.also.clear();
            actions.push(MapAction::Select(None));
        }
        // TrenchBroom's Focus on Selection, Ctrl+U (Cmd+U on macOS, as Qt maps Ctrl).
        if ui.input_mut(|i| keymap::pressed(i, ViewKey::FocusSelection)) {
            self.cameras.frame = Some(Framing::Selection);
            ui.ctx().request_repaint();
        }
        actions.extend(arrange_keys(
            ui,
            &self.cameras.perspective,
            &at.selection,
            self.tools.chosen(),
        ));
        actions.extend(self.select_keys(ui, at.pane, &at.selection, at.frame.hidden));
        if let Some(grid) = grid_key(ui, self.tools.grid) {
            actions.push(MapAction::View(ViewSetting::Grid(grid)));
        }
        // The arrows move the selection, as TrenchBroom's do, not the keyboard focus, and
        // Escape cancels.
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                at.response.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    // Escape cancels in the view rather than taking its keyboard away.
                    escape: true,
                    ..egui::EventFilter::default()
                },
            );
        });
        // With faces picked, the arrows and Page Up and Down align their texture rather
        // than move the selection, as TrenchBroom's.
        actions.extend(self.tools.uv_keys(ui).map(MapAction::Brush));
        // The overview and group keys first: Cmd+Shift+D is Create Linked Duplicate before
        // Cmd+D can take it as Duplicate.
        let chosen: Vec<EntityIndex> = at.selection.iter().copied().collect();
        let world = self.world_brushes();
        let grouping = self.grouping(&chosen, &world);
        actions.extend(
            overview_keys(ui, &chosen, grouping)
                .into_iter()
                .map(MapAction::Group),
        );
        if at.pane == Pane::Perspective
            && let Some(camera) = self.cameras.fly(ui)
            && let Some(entity) = at.frame.selected
        {
            actions.extend(selection_keys(ui, camera, entity, self.tools.grid));
        }
        if ui.input_mut(|i| keymap::command_pressed(i, MAP_SAVE)) {
            actions.push(MapAction::Save);
        }
        actions
    }

    /// What a click or a drag with the tool chosen does. While the command line asks for what a
    /// click can give, a click is its answer instead ([`MapEditor::answer_command_line`]).
    fn clicks(&mut self, ui: &Ui, at: &PaneFrame<'_>) -> Vec<MapAction> {
        if self.answering.asked.is_some() {
            return Vec::new();
        }
        if self.tools.tool() != MapTool::Select {
            let found = self.tools.input(
                ui,
                PaneInput {
                    response: &at.response,
                    scene: &self.drawn.scene,
                    hidden: at.frame.hidden,
                    projection: &at.projection,
                    pane: at.pane,
                },
            );
            return found.into_iter().map(MapAction::Brush).collect();
        }
        let Some(pointer) = at.response.interact_pointer_pos() else {
            return Vec::new();
        };
        let alt = ui.input(|i| i.modifiers.alt);
        let mut action = None;
        if at.response.clicked() {
            if alt {
                self.pick_face(ui, at, pointer);
            } else {
                action = self.select_at(ui, at, pointer);
            }
        }
        if at.response.drag_started_by(egui::PointerButton::Primary) && alt {
            self.linking.from = self
                .entity_at(at, pointer)
                .filter(|entity| at.selection.contains(entity));
        }
        action.into_iter().collect()
    }

    /// An Alt-click: picks the face under the pointer for the UV editor, Shift adding it.
    fn pick_face(&mut self, ui: &Ui, at: &PaneFrame<'_>, pointer: Pos2) {
        let mode = if ui.input(|i| i.modifiers.shift) {
            PickMode::Toggle
        } else {
            PickMode::Replace
        };
        self.tools.pick_face(
            at.projection.ray(pointer),
            &self.drawn.scene,
            at.frame.hidden,
            mode,
        );
    }

    /// A click with the Select tool: links to the entity under the pointer while the eyedropper
    /// waits for one, adds it to the selection or takes it out with Shift, else selects it.
    fn select_at(&mut self, ui: &Ui, at: &PaneFrame<'_>, pointer: Pos2) -> Option<MapAction> {
        self.tools.clear_faces();
        let selected = at.frame.selected;
        let picked = self.entity_at(at, pointer);
        let shift = ui.input(|i| i.modifiers.shift);
        if let Some(key) = self.linking.picking.take() {
            let (from, to) = (selected?, picked?);
            if from == to {
                return None;
            }
            self.linking.last_key = Some(key.clone());
            return Some(MapAction::Link(from, key, to));
        }
        if shift && selected.is_some() && picked != selected {
            if let Some(entity) = picked
                && !self.also.remove(&entity)
            {
                self.also.insert(entity);
            }
            return None;
        }
        self.also.clear();
        Some(MapAction::Select(picked))
    }

    /// The entity under `pointer` that is not hidden.
    fn entity_at(&self, at: &PaneFrame<'_>, pointer: Pos2) -> Option<EntityIndex> {
        let (start, direction) = at.projection.ray(pointer);
        self.drawn.scene.pick(start, direction, at.frame.hidden)
    }

    /// The end of an Alt-drag from one entity: a link to the entity it stopped over.
    fn finish_link(&mut self, at: &PaneFrame<'_>) -> Option<MapAction> {
        if !at.response.drag_stopped() {
            return None;
        }
        let from = self.linking.from.take()?;
        let to = self.entity_at(at, at.pointer?)?;
        if to == from {
            return None;
        }
        Some(MapAction::Link(from, self.link_key()?, to))
    }

    /// Where something dropped at `pointer` goes in the map, on the grid.
    fn dropped_at(&self, at: &PaneFrame<'_>, pointer: Pos2) -> DVec3 {
        let (start, direction) = at.projection.ray(pointer);
        let snap = |c: f32| self.tools.grid.snap(f64::from(c));
        let distance = match at.pane {
            Pane::Perspective => PLACE_DISTANCE,
            // On the ground in the top view; on the line through the map's middle in the
            // others.
            Pane::Plan(_) => start.get().iter().map(|c| c.abs()).fold(0.0, f32::max),
        };
        DVec3::from_array((start + direction * distance).get().map(snap))
    }

    /// Gives the command line what a click picked, while it asks for something a click can give
    /// (UI-23).
    fn answer_command_line(&mut self, ui: &Ui, at: &PaneFrame<'_>) {
        let Some(asked) = self.answering.asked else {
            return;
        };
        if at.response.hovered() {
            // The view shows that a click is the command line's answer.
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if !at.response.clicked() {
            return;
        }
        let Some(pointer) = at.response.interact_pointer_pos() else {
            return;
        };
        let (start, direction) = at.projection.ray(pointer);
        let (scene, hidden) = (&self.drawn.scene, at.frame.hidden);
        let value = match asked {
            Pick::Entity => self
                .entity_at(at, pointer)
                .and_then(|entity| typed(&entity)),
            Pick::Brush => scene
                .pick_brush(start, direction, hidden)
                .and_then(|(_, brush)| typed(&brush)),
            Pick::FaceIndex => scene
                .pick_face(start, direction, hidden)
                .and_then(|face| typed(&face.face)),
            Pick::Face => scene
                .pick_face(start, direction, hidden)
                .and_then(|face| typed(&face)),
            Pick::Point => typed(&self.dropped_at(at, pointer)),
        };
        self.answering.answer = value.map(Answer::Value);
    }

    /// A class or a prefab dropped into the pane from its browser.
    fn drops(&self, at: &PaneFrame<'_>) -> Vec<MapAction> {
        let mut actions = Vec::new();
        // egui's release takes whatever is dragged before it checks its kind, so each kind is
        // looked for first.
        if at.response.dnd_hover_payload::<ClassDrag>().is_some()
            && let Some(ClassDrag(classname)) =
                at.response.dnd_release_payload::<ClassDrag>().as_deref()
            && let Some(pointer) = at.pointer
        {
            actions.push(MapAction::Place(
                classname.clone(),
                self.dropped_at(at, pointer),
            ));
        }
        if at.response.dnd_hover_payload::<PrefabDrag>().is_some()
            && let Some(PrefabDrag(path)) =
                at.response.dnd_release_payload::<PrefabDrag>().as_deref()
            && let Some(pointer) = at.pointer
        {
            actions.push(MapAction::PlacePrefab(
                path.clone(),
                self.dropped_at(at, pointer),
            ));
        }
        actions
    }

    /// The place in the map the context menu opened at, where a point entity made from it goes.
    pub(super) fn menu_place(&self, at: &PaneFrame<'_>) -> Option<DVec3> {
        self.menu_at.map(|pointer| self.dropped_at(at, pointer))
    }

    /// TrenchBroom's Copy, Paste and Paste at Original Position (Cmd+C, Cmd+V, Cmd+Alt+V),
    /// which egui hands over as its copy and paste events while the view has the keyboard.
    fn clipboard(&self, ui: &Ui, at: &PaneFrame<'_>) -> Vec<MapAction> {
        let mut actions = Vec::new();
        let (copy, pasted, original) = ui.input(|i| {
            let copy = i.events.iter().any(|e| matches!(e, egui::Event::Copy));
            let pasted = i.events.iter().find_map(|e| match e {
                egui::Event::Paste(text) => Some(text.clone()),
                _ => None,
            });
            (copy, pasted, i.modifiers.alt)
        });
        if copy {
            actions.push(MapAction::Clipboard(ClipboardAction::Copy(
                self.tools.chosen().to_vec(),
                at.selection.iter().copied().collect(),
            )));
        }
        if let Some(text) = pasted {
            let place = (!original)
                .then(|| self.dropped_at(at, at.pointer.unwrap_or_else(|| at.area.center())));
            actions.push(MapAction::Clipboard(ClipboardAction::Paste(text, place)));
        }
        actions
    }
}

/// `value` as it is typed on the command line: its JSON.
fn typed<T: serde::Serialize>(value: &T) -> Option<String> {
    serde_json::to_string(value).ok()
}
