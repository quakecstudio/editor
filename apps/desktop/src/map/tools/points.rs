// SPDX-License-Identifier: GPL-3.0-or-later

//! The Clip and Hull tools, which place points and make an edit of them (P7-08).

use eframe::egui::Ui;
use qs_layout::ViewKey;
use qs_units::{Axis, DVec3};

use super::BrushTools;
use super::action::BrushAction;
use super::input::PaneInput;
use super::rays::{at_height, snapped};
use super::tool::MapTool;
use crate::keymap;
use crate::map::panes::Pane;

/// The most clip points a plane takes.
const CLIP_POINTS: usize = 3;

/// How far from the second of two clip points the guessed third is, in map units.
const CLIP_UP: f64 = 1.0;

/// How much of two clip points' squared distance must lie off an axis for a third point along
/// it to make a plane: two points nearly along the axis would make a degenerate one.
const ALONG_AXIS: f64 = 0.01;

/// The third point of a clip plane through `a` and `b`: one along the axis `first`, the view's
/// in a 2D view or up in the 3D view, as TrenchBroom's two-point clip makes a plane along the
/// view, or along the first axis the two do not lie along, so the plane is never degenerate.
pub(super) fn third_clip_point(a: DVec3, b: DVec3, first: Axis) -> DVec3 {
    let squared = |axis: Option<Axis>| -> f64 {
        a.get()
            .iter()
            .zip(b.get())
            .zip(Axis::ALL)
            .filter(|&(_, i)| Some(i) != axis)
            .map(|((x, y), _)| (y - x) * (y - x))
            .sum()
    };
    let span = squared(None);
    let axis = core::iter::once(first)
        .chain(Axis::ALL)
        .find(|&axis| squared(Some(axis)) > span * ALONG_AXIS)
        .unwrap_or(first);
    b.with(axis, b[axis] + CLIP_UP)
}

/// The fewest points that can span a brush: four, a tetrahedron's.
const HULL_LEAST: usize = 4;

impl BrushTools {
    /// The Hull tool (P7-08): a click places a point where it meets the first brush, or the
    /// ground, and Return makes the convex brush around the points, as TrenchBroom's complex
    /// shape tool.
    fn hull_input(&mut self, ui: &Ui, at: PaneInput<'_>) -> Vec<BrushAction> {
        if at.response.clicked()
            && let Some(place) = at.response.interact_pointer_pos()
        {
            let (start, direction) = at.ray(place);
            let met = at
                .scene
                .hit_distance(start, direction, at.hidden)
                .map(|t| start + direction * t)
                .or_else(|| at_height((start, direction), 0.0));
            if let Some(point) = met {
                self.hull.push(snapped(point, self.grid));
            }
            return Vec::new();
        }
        if ui.input_mut(|i| keymap::pressed(i, ViewKey::Confirm)) && self.hull.len() >= HULL_LEAST {
            return vec![BrushAction::Hull(core::mem::take(&mut self.hull))];
        }
        Vec::new()
    }

    /// The tools that place points, the Clip and Hull tools (P7-08): what they asked, when
    /// they took the input.
    pub(super) fn point_tools(&mut self, ui: &Ui, at: PaneInput<'_>) -> Option<Vec<BrushAction>> {
        match self.tool {
            MapTool::Clip => self.clip_input(ui, at),
            MapTool::Hull => Some(self.hull_input(ui, at)),
            MapTool::Select
            | MapTool::Brush
            | MapTool::Vertex
            | MapTool::Move
            | MapTool::Measure
            | MapTool::Shape => None,
        }
    }

    /// TrenchBroom's clip points (P7-08, its manual's "Clip Points" and "Matching Clip Plane"):
    /// with a brush selected, a click on one of its faces in the 3D view places a point there,
    /// on the face and its grid; in a 2D view anywhere, on the grid, at the selected brush's
    /// middle depth; a double-click on a face makes the plane that face's; Return clips the
    /// selected brush by the plane through the points, two guessing a third straight up. What
    /// the input asked, when the clip points took it.
    fn clip_input(&mut self, ui: &Ui, at: PaneInput<'_>) -> Option<Vec<BrushAction>> {
        let PaneInput {
            response,
            scene,
            hidden,
            pane,
            ..
        } = at;
        let &(entity, brush) = self.chosen.first()?;
        if ui.input_mut(|i| keymap::pressed(i, ViewKey::Confirm)) && self.clip_points.len() >= 2 {
            let points = core::mem::take(&mut self.clip_points);
            let [a, b] = [points.first()?, points.get(1)?].map(|p| *p);
            let first = match pane {
                Pane::Plan(plan) => plan.axis(),
                Pane::Perspective => Axis::Z,
            };
            let c = points
                .get(2)
                .copied()
                .unwrap_or_else(|| third_clip_point(a, b, first));
            self.reshaped = vec![(entity, brush)];
            return Some(vec![BrushAction::Clip(entity, brush, [a, b, c], self.keep)]);
        }
        let (start, direction) = at.ray(response.interact_pointer_pos()?);
        if response.double_clicked()
            && let Some(face) = scene.pick_face(start, direction, hidden)
            && (face.entity, face.brush) == (entity, brush)
            && let Some(shape) = scene.face(face)
        {
            let corners = &shape.polygon;
            let step = corners.len().checked_div(CLIP_POINTS).unwrap_or_default();
            self.clip_points = [0, step, step.saturating_mul(2)]
                .iter()
                .filter_map(|&i| corners.get(i).copied())
                .collect();
            return Some(Vec::new());
        }
        if !response.clicked() || self.clip_points.len() >= CLIP_POINTS {
            return None;
        }
        let point = match pane {
            Pane::Perspective => {
                let face = scene.pick_face(start, direction, hidden)?;
                if (face.entity, face.brush) != (entity, brush) {
                    return None;
                }
                let (normal, distance) = scene.face(face)?.plane;
                let t = (distance - normal.dot(start)) / normal.dot(direction);
                // On the grid, then back onto the face along its normal: glued to it.
                let snapped = snapped(start + direction * t, self.grid);
                let normal = DVec3::from(normal);
                let off = snapped.dot(normal) - f64::from(distance);
                snapped - normal * off
            }
            Pane::Plan(plan) => {
                let bounds = self.bounds(scene)?;
                let axis = plan.axis();
                let depth = (bounds.mins()[axis] + bounds.maxs()[axis]) / 2.0;
                snapped(start, self.grid).with(axis, depth)
            }
        };
        self.clip_points.push(point);
        Some(Vec::new())
    }
}
