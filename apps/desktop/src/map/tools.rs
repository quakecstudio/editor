// SPDX-License-Identifier: GPL-3.0-or-later

//! The map editor's brush tools (P6-08, MAP-2): TrenchBroom's Brush, Clip and Vertex tools
//! beside Select. Brush draws a box on the ground with a drag; Clip cuts the selected brush by
//! the vertical plane through a line dragged on the ground, keeping either side or both; Vertex
//! drags a corner of the selected brush across the plane it lies in; Shape fills a box dragged
//! on the ground with the shape chosen (P6-18, MAP-10). Move drags the selected brushes, with
//! texture lock or without, and Measure the distance between two points, each showing its
//! numbers in the view (P6-09). Clicking with any of them selects a brush, Shift+click adds
//! one, and the Properties panel shows the selection's size, aligns its textures, and
//! subtracts, merges and deletes the brushes selected; it also hollows, intersects, scales,
//! shears and sweeps them, extrudes or splits a face picked with Alt+click, and splits or
//! chamfers the edge between two corners the Vertex tool picked with Ctrl+click, several of
//! which a drag moves together (P6-18, MAP-15). Each edit is a [`BrushAction`] the shell runs
//! as a `map.brush_*` command, so each has undo.

mod action;
mod drag;
mod drawing;
mod input;
mod points;
mod properties;
mod rays;
mod shape;
mod tool;

use std::collections::{BTreeMap, BTreeSet};

use eframe::egui::Ui;
use qs_layout::MapGrid;
use qs_map::TextureLock;
use qs_map_edit::uv::FaceRef;
use qs_map_edit::{BrushIndex, EntityIndex, KeepPart};
use qs_units::{DBounds, DVec3};

use crate::icons::Toggled;
use crate::map::panes::Pane;
use crate::map::scene::Scene;
pub(crate) use crate::map::uv::PickMode;
use crate::map::uv::UvEditor;
use crate::strings::Text;

mod tool_fields;

/// A brush: the entity holding it and its place among the entity's brushes.
pub(crate) type BrushRef = (EntityIndex, BrushIndex);

/// The brush tools' state.
#[derive(Debug, Default)]
pub(crate) struct BrushTools {
    tool: MapTool,
    /// Which parts of a clipped brush stay.
    keep: KeepPart,
    /// The brushes selected, the first chosen first.
    chosen: Vec<BrushRef>,
    /// The corners each selected brush had when it was last seen: an edit or undo that moves
    /// brushes along leaves a place naming another brush, whose corners differ.
    seen: BTreeMap<BrushRef, Vec<DVec3>>,
    /// The brushes the last clip, vertex move, flip or turn asked to reshape, which stay
    /// selected.
    reshaped: Vec<BrushRef>,
    drag: Option<Drag>,
    /// The pane the drag started in, the only one that reads it.
    dragging_in: Option<Pane>,
    /// Whether moved brushes keep their textures fixed in the world (MAP-11.2).
    lock: TextureLock,
    /// What the Move or Measure tool last showed.
    shown: Option<Readout>,
    /// What the Shape tool makes.
    shape: ShapeOptions,
    /// The faces selected and the UV editor.
    uv: UvEditor,
    /// The brush tools' fields in the Properties panel (P6-18).
    fields: ToolFields,
    /// The corners of the first selected brush the Vertex tool picked with Ctrl+click.
    corners: Vec<DVec3>,
    /// The grid drags snap to (P7-08), the layout's.
    pub(crate) grid: MapGrid,
    /// The points the Hull tool has placed (P7-08).
    hull: Vec<DVec3>,
    /// The clip points placed with the Clip tool, up to three (P7-08).
    clip_points: Vec<DVec3>,
}

impl BrushTools {
    /// The tool the left button uses.
    pub(crate) const fn tool(&self) -> MapTool {
        self.tool
    }

    /// Picks the face `ray` meets first into the face selection as `mode` says, as an
    /// Alt-click or Alt-Shift-click does; the brushes chosen are let go.
    pub(crate) fn pick_face(
        &mut self,
        (start, direction): Ray,
        scene: &Scene,
        hidden: &BTreeSet<EntityIndex>,
        mode: PickMode,
    ) {
        self.uv
            .pick(scene.pick_face(start, direction, hidden), scene, mode);
        self.chosen.clear();
    }

    /// Lets go of the faces selected.
    pub(crate) fn clear_faces(&mut self) {
        self.uv.clear();
    }

    /// Adds `face` to the faces selected, as an Alt-Shift-click would.
    pub(crate) fn select_face(&mut self, face: FaceRef, scene: &Scene) {
        self.uv.pick(Some(face), scene, PickMode::Toggle);
    }

    /// Forgets the selected brushes `scene` no longer has where they were: none is at the
    /// place, or another brush is, other than the one the last clip or vertex move reshaped.
    pub(crate) fn keep_found(&mut self, scene: &Scene) {
        let reshaped = core::mem::take(&mut self.reshaped);
        let seen = &mut self.seen;
        self.chosen.retain(|&chosen| {
            let Some(shape) = scene.brush(chosen.0, chosen.1) else {
                return false;
            };
            let same = seen.get(&chosen) == Some(&shape.vertices);
            if same || reshaped.contains(&chosen) {
                seen.insert(chosen, shape.vertices.clone());
            }
            same || reshaped.contains(&chosen)
        });
        let chosen = &self.chosen;
        self.seen.retain(|brush, _| chosen.contains(brush));
        self.uv.keep_found(scene);
    }

    /// The tool selector, and the clip's side when clipping.
    pub(crate) fn toolbar(&mut self, ui: &mut Ui) {
        for tool in MapTool::ALL {
            let state = if self.tool == tool {
                Toggled::On
            } else {
                Toggled::Off
            };
            if tool
                .icon()
                .toggle(ui, state, tool.text(), tool.tooltip())
                .clicked()
            {
                self.tool = tool;
            }
        }
        if self.tool == MapTool::Shape {
            ui.separator();
            self.shape.toolbar(ui);
        }
        if self.tool == MapTool::Clip {
            ui.separator();
            ui.selectable_value(&mut self.keep, KeepPart::Back, Text::MapKeepRight.get());
            ui.selectable_value(&mut self.keep, KeepPart::Front, Text::MapKeepLeft.get());
            ui.selectable_value(&mut self.keep, KeepPart::Both, Text::KeepBoth.get());
        }
        if self.tool == MapTool::Move {
            ui.separator();
            let mut locked = self.lock == TextureLock::Locked;
            if ui
                .toggle_value(&mut locked, Text::MapTextureLock.get())
                .changed()
            {
                self.lock = if locked {
                    TextureLock::Locked
                } else {
                    TextureLock::Free
                };
            }
        }
        if let Some(hint) = self.tool.hint() {
            ui.separator();
            ui.weak(hint.get());
        }
    }

    /// What the Move or Measure tool last showed.
    #[cfg(test)]
    pub(crate) const fn shown(&self) -> Option<Readout> {
        self.shown
    }

    /// The box around the selected brushes' corners, when any is selected.
    pub(crate) fn bounds(&self, scene: &Scene) -> Option<DBounds> {
        let corners: Vec<DVec3> = self
            .chosen
            .iter()
            .filter_map(|&(entity, brush)| scene.brush(entity, brush))
            .flat_map(|shape| shape.vertices.iter().copied())
            .collect();
        DBounds::around(&corners)
    }

    /// The brushes selected, the first chosen first.
    pub(crate) fn chosen(&self) -> &[BrushRef] {
        &self.chosen
    }

    /// Selects `brushes` of `scene` in place of the brushes selected (P7-08).
    pub(crate) fn choose(&mut self, brushes: Vec<BrushRef>, scene: &Scene) {
        self.seen.clear();
        for &brush in &brushes {
            if let Some(shape) = scene.brush(brush.0, brush.1) {
                self.seen.insert(brush, shape.vertices.clone());
            }
        }
        self.chosen = brushes;
        self.forget_points();
    }

    /// Forgets what was picked on the brushes chosen, which a new choice does not keep: the
    /// faces, the Vertex tool's corners and the clip points.
    fn forget_points(&mut self) {
        self.uv.clear();
        self.corners.clear();
        self.clip_points.clear();
    }

    /// Escape, as TrenchBroom cancels ("Canceling Operations and Tools"): a drag is dropped,
    /// else the Vertex tool's picked corners, else the tool goes back to Select. False when
    /// there was nothing of the tools' to cancel, so the selection goes instead.
    pub(crate) fn cancel(&mut self) -> bool {
        if self.drag.take().is_some() {
            self.dragging_in = None;
            self.shown = None;
            return true;
        }
        if !self.corners.is_empty() {
            self.corners.clear();
            return true;
        }
        if !self.hull.is_empty() {
            self.hull.clear();
            return true;
        }
        if self.clip_points.pop().is_some() {
            return true;
        }
        if self.tool != MapTool::Select {
            self.tool = MapTool::Select;
            return true;
        }
        if self.chosen.is_empty() {
            return false;
        }
        self.chosen.clear();
        self.uv.clear();
        true
    }
}

#[cfg(test)]
mod tests;

pub(crate) use action::BrushAction;
#[cfg(test)]
use action::TextureChange;
use drag::Drag;
pub(crate) use drag::Readout;
#[cfg(test)]
use drag::Restrict;
pub(crate) use input::PaneInput;
#[cfg(test)]
use points::third_clip_point;
#[cfg(test)]
use properties::{AlignFields, AlignPart};
pub(crate) use rays::Ray;
#[cfg(test)]
use rays::{at_height, facing, meets};
use shape::ShapeOptions;
pub(crate) use tool::MapTool;
use tool_fields::ToolFields;
