// SPDX-License-Identifier: GPL-3.0-or-later

//! What the left button and the keys do in a pane of the map view, for the tool chosen.

use std::collections::BTreeSet;

use eframe::egui;
use eframe::egui::{Pos2, Response, Ui};
use qs_layout::{TextureStep, ViewKey};
use qs_map_edit::EntityIndex;
use qs_map_edit::uv::UvChoice;
use qs_units::DVec3;

use super::BrushTools;
use super::action::BrushAction;
use super::drag::{Drag, Readout, Restrict};
use super::rays::Ray;
use super::tool::MapTool;
use crate::keymap;
use crate::map::panes::{Pane, Projection};
use crate::map::scene::Scene;
use crate::map::uv::PickMode;

/// The degrees Page Up and Down turn a picked face's texture, TrenchBroom's grid angle.
const ALIGN_TURN: f64 = 15.0;

/// The degrees they turn it with Shift held.
const ALIGN_TURN_MOST: f64 = 90.0;

/// One pane of the map view as the pointer meets it this frame.
#[derive(Clone, Copy)]
pub(crate) struct PaneInput<'a> {
    /// What the pointer did in the pane.
    pub(crate) response: &'a Response,
    /// What the pane draws.
    pub(crate) scene: &'a Scene,
    /// The entities not drawn, which the pointer passes through.
    pub(crate) hidden: &'a BTreeSet<EntityIndex>,
    /// How the pane sees the map.
    pub(crate) projection: &'a Projection,
    /// Which pane it is.
    pub(crate) pane: Pane,
}

impl PaneInput<'_> {
    /// The ray from the pane's eye through `at`.
    pub(super) fn ray(&self, at: Pos2) -> Ray {
        self.projection.ray(at)
    }
}

impl BrushTools {
    /// Takes the tool whose key was pressed (UI-23): TrenchBroom's B, C and V, and our own
    /// for the tools it has no key for.
    pub(crate) fn tool_keys(&mut self, ui: &Ui) {
        const KEYS: [(ViewKey, MapTool); 7] = [
            (ViewKey::BrushTool, MapTool::Brush),
            (ViewKey::ClipTool, MapTool::Clip),
            (ViewKey::VertexTool, MapTool::Vertex),
            (ViewKey::MoveTool, MapTool::Move),
            (ViewKey::MeasureTool, MapTool::Measure),
            (ViewKey::ShapeTool, MapTool::Shape),
            (ViewKey::HullTool, MapTool::Hull),
        ];
        ui.input_mut(|i| {
            for (key, tool) in KEYS {
                if keymap::pressed(i, key) {
                    self.tool = tool;
                }
            }
        });
    }

    /// Reads the left button in a pane of the map view, for the tool chosen, other than Select;
    /// a drag is read only in the pane it started in. What it asked for.
    pub(crate) fn input(&mut self, ui: &Ui, at: PaneInput<'_>) -> Vec<BrushAction> {
        if let Some(asked) = self.point_tools(ui, at) {
            return asked;
        }
        if at.response.clicked() {
            if let Some(place) = at.response.interact_pointer_pos() {
                self.click(ui, at, place);
            }
            return Vec::new();
        }
        if at.response.drag_started_by(egui::PointerButton::Primary)
            && let Some(place) = ui.input(|i| i.pointer.press_origin())
        {
            self.drag = self
                .face_grab(ui, at, place)
                .or_else(|| self.drag_from(at, place));
            self.dragging_in = self.drag.map(|_| at.pane);
        }
        if self.dragging_in == Some(at.pane) {
            self.follow_drag(ui, at)
        } else {
            Vec::new()
        }
    }

    /// Picks what a click at `place` meets. Plain, it selects the brush there in place of the
    /// others, and with Shift adds it or lets it go. With Alt it picks a face, and with Ctrl, or
    /// Cmd on macOS, a corner for the Vertex tool.
    fn click(&mut self, ui: &Ui, at: PaneInput<'_>, place: Pos2) {
        let (start, direction) = at.ray(place);
        // Ctrl, or Cmd on macOS, as egui's `command` reads it, picks corners.
        let (shift, alt, command) = ui.input(|i| {
            (
                i.modifiers.shift,
                i.modifiers.alt,
                i.modifiers.command || i.modifiers.ctrl,
            )
        });
        if self.tool == MapTool::Vertex
            && command
            && let Some((brush, corner)) = self.corner_near(at.scene, at.projection, place)
            && self.chosen.first() == Some(&brush)
        {
            if let Some(place) = self.corner_place(corner) {
                self.corners.remove(place);
            } else {
                self.corners.push(corner);
            }
            return;
        }
        if alt {
            let mode = if shift {
                PickMode::Toggle
            } else {
                PickMode::Replace
            };
            self.pick_face((start, direction), at.scene, at.hidden, mode);
            return;
        }
        self.forget_points();
        // The 3D view picks the brush in front; a 2D view the smallest across it under the
        // pointer, so a brush behind another can be clicked, as TrenchBroom picks.
        let picked = match at.pane {
            Pane::Perspective => at.scene.pick_brush(start, direction, at.hidden),
            Pane::Plan(plan) => at
                .scene
                .pick_across(start, direction, plan.axis(), at.hidden),
        };
        if let Some(brush) = picked
            && let Some(shape) = at.scene.brush(brush.0, brush.1)
        {
            self.seen.insert(brush, shape.vertices.clone());
        }
        match picked {
            Some(brush) if shift => {
                if let Some(place) = self.chosen.iter().position(|&b| b == brush) {
                    self.chosen.remove(place);
                } else {
                    self.chosen.push(brush);
                }
            }
            Some(brush) => self.chosen = vec![brush],
            None if shift => {}
            None => self.chosen.clear(),
        }
    }

    /// Shows how far the drag under way has gone, and when the button is let go, ends it; the
    /// edit it ends in.
    fn follow_drag(&mut self, ui: &Ui, at: PaneInput<'_>) -> Vec<BrushAction> {
        let Some(drag) = self.drag else {
            return Vec::new();
        };
        let restrict = ui.input(|i| {
            if i.modifiers.alt {
                Restrict::Vertical
            } else if i.modifiers.shift {
                Restrict::OneAxis
            } else {
                Restrict::Free
            }
        });
        let ray = ui.ctx().pointer_latest_pos().map(|place| at.ray(place));
        if let Some(readout) = ray.and_then(|ray| Self::readout(drag, ray, self.grid, restrict)) {
            self.shown = Some(readout);
        }
        if !at.response.drag_stopped() {
            return Vec::new();
        }
        self.drag = None;
        match (drag, self.shown) {
            (Drag::Selection(..), Some(Readout::Move { by, .. }))
                if by.get().iter().any(|c| c.abs() > 0.0) =>
            {
                self.moved(by)
            }
            (Drag::Selection(..) | Drag::Measure(..), _) => Vec::new(),
            (Drag::Ground(_) | Drag::Corner(..) | Drag::Face(..), _) => {
                let edit = ray.and_then(|ray| self.finish(drag, ray));
                match &edit {
                    Some(
                        BrushAction::Clip(entity, brush, ..)
                        | BrushAction::Vertex(entity, brush, ..)
                        | BrushAction::Vertices(entity, brush, ..),
                    ) => self.reshaped = vec![(*entity, *brush)],
                    Some(BrushAction::Extrude(face, ..)) => {
                        self.reshaped = vec![(face.entity, face.brush)];
                    }
                    _ => {}
                }
                edit.into_iter().collect()
            }
        }
    }

    /// TrenchBroom's texture alignment keys while faces are picked (P7-08, its manual's
    /// "Material Alignment Keyboard Shortcuts"): the arrows shift the texture by the grid, twice
    /// it with Shift and 1 with Cmd; Page Up and Down turn it 15 degrees, 90 with Shift and 1
    /// with Cmd. None with no face picked, the keys left for the selection.
    pub(crate) fn uv_keys(&self, ui: &Ui) -> Option<BrushAction> {
        let faces = self.uv.faces();
        if faces.is_empty() {
            return None;
        }
        let grid = self.grid.units();
        ui.input_mut(|i| {
            // The coarse and fine keys before the plain one, which egui takes whatever Shift
            // is held.
            for (strength, step, angle) in [
                (TextureStep::Coarse, grid * 2.0, ALIGN_TURN_MOST),
                (TextureStep::Fine, 1.0, 1.0),
                (TextureStep::Plain, grid, ALIGN_TURN),
            ] {
                for (key, shift, rotate) in [
                    (ViewKey::TextureLeft, [-step, 0.0], 0.0),
                    (ViewKey::TextureRight, [step, 0.0], 0.0),
                    (ViewKey::TextureUp, [0.0, step], 0.0),
                    (ViewKey::TextureDown, [0.0, -step], 0.0),
                    (ViewKey::TextureClockwise, [0.0, 0.0], angle),
                    (ViewKey::TextureCounterClockwise, [0.0, 0.0], -angle),
                ] {
                    if keymap::pressed_for(i, key, strength) {
                        return Some(BrushAction::Uv(
                            faces,
                            UvChoice::Adjust {
                                shift,
                                rotate,
                                scale: [1.0, 1.0],
                            },
                        ));
                    }
                }
            }
            None
        })
    }

    /// TrenchBroom's selection drilling (P7-08): with a brush selected under the pointer, Cmd
    /// and the wheel step the selection to the next brush behind it, scrolling up, or in front,
    /// scrolling down. Whether it drilled, so the wheel does not also travel.
    pub(crate) fn drill(
        &mut self,
        scene: &Scene,
        (start, direction): Ray,
        scroll: f32,
        hidden: &BTreeSet<EntityIndex>,
    ) -> bool {
        let along = scene.brushes_along(start, direction, hidden);
        let Some(now) = self
            .chosen
            .first()
            .and_then(|chosen| along.iter().position(|b| b == chosen))
        else {
            return false;
        };
        let next = if scroll > 0.0 {
            now.saturating_add(1)
        } else {
            now.saturating_sub(1)
        };
        if let Some(&brush) = along.get(next) {
            self.choose(vec![brush], scene);
        }
        true
    }

    /// Where `corner` is among the corners picked.
    pub(super) fn corner_place(&self, corner: DVec3) -> Option<usize> {
        self.corners.iter().position(|&c| c == corner)
    }
}
