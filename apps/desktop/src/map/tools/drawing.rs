// SPDX-License-Identifier: GPL-3.0-or-later

//! Drawing the brushes selected and the drag under way.

use eframe::egui;
use eframe::egui::{Painter, Stroke};
use qs_units::Vec3;

use super::BrushTools;
use super::drag::{BRUSH_HEIGHT, Drag, Readout, SHAPE_HEIGHT};
use super::rays::{Ray, at_height, ground_box, single_point, snapped_f32};
use super::tool::MapTool;
use crate::map::editor::box_lines;
use crate::map::panes::Projection;
use crate::map::scene::Scene;
use crate::theme::{Theme, Token};

/// The height of the clip plane drawn while a cut line is dragged, in map units.
const CLIP_HEIGHT: f32 = 256.0;

/// The radius of a corner's handle, in points.
const VERTEX_DOT: f32 = 3.0;

/// How far a readout is from the view's lower left corner, in points.
const READOUT_INSET: f32 = 8.0;

/// The size of a readout's text, in points.
const READOUT_SIZE: f32 = 13.0;

impl BrushTools {
    /// Draws the selected brushes, the Vertex tool's corners and the drag under way.
    pub(crate) fn draw(
        &self,
        painter: &Painter,
        projection: &Projection,
        theme: &Theme,
        scene: &Scene,
        pointer: Option<Ray>,
    ) {
        let accent = Stroke::new(2.0, theme.color(Token::Accent));
        self.uv.draw(painter, projection, theme, scene);
        // The Hull tool's points and the clip points, each a dot.
        for &point in self.hull.iter().chain(&self.clip_points) {
            if let Some(at) = projection.point(single_point(point)) {
                painter.circle_filled(at, VERTEX_DOT, accent.color);
            }
        }
        for &(entity, brush) in &self.chosen {
            let Some(shape) = scene.brush(entity, brush) else {
                continue;
            };
            for line in &shape.lines {
                projection.line(painter, *line, accent);
            }
            if self.tool == MapTool::Vertex {
                let picked = theme.color(Token::Focus);
                for &corner in &shape.vertices {
                    if let Some(at) = projection.point(corner.to_f32()) {
                        if self.corners.contains(&corner) {
                            painter.circle_filled(at, VERTEX_DOT * 2.0, picked);
                        } else {
                            painter.circle_filled(at, VERTEX_DOT, accent.color);
                        }
                    }
                }
            }
        }
        let focus = Stroke::new(2.0, theme.color(Token::Focus));
        let showing = match self.tool {
            MapTool::Move | MapTool::Measure => true,
            MapTool::Vertex => self.drag.is_some(),
            MapTool::Select | MapTool::Brush | MapTool::Clip | MapTool::Shape | MapTool::Hull => {
                false
            }
        };
        if showing && let Some(readout) = self.shown {
            self.draw_readout(painter, projection, theme, scene, readout);
        }
        let Some(drag) = self.drag else {
            return;
        };
        let from = match drag {
            Drag::Ground(from) => snapped_f32(from, self.grid),
            Drag::Corner(_, from) => from.to_f32(),
            Drag::Selection(..) | Drag::Measure(..) | Drag::Face(..) => return,
        };
        let Some(to) = pointer.and_then(|ray| at_height(ray, from.z())) else {
            return;
        };
        let to = match drag {
            Drag::Corner(..) => snapped_f32(to, self.grid).with_z(from.z()),
            Drag::Ground(_) | Drag::Selection(..) | Drag::Measure(..) | Drag::Face(..) => {
                snapped_f32(to, self.grid)
            }
        };
        match self.tool {
            MapTool::Brush => {
                for line in box_lines(ground_box(from, to, BRUSH_HEIGHT)) {
                    projection.line(painter, line, focus);
                }
            }
            MapTool::Shape => {
                for line in box_lines(ground_box(from, to, SHAPE_HEIGHT)) {
                    projection.line(painter, line, focus);
                }
            }
            MapTool::Clip => {
                let up = |p: Vec3| p.with_z(p.z() + CLIP_HEIGHT);
                for line in [
                    [from, to],
                    [to, up(to)],
                    [up(to), up(from)],
                    [up(from), from],
                ] {
                    projection.line(painter, line, focus);
                }
            }
            MapTool::Vertex => {
                projection.line(painter, [from, to], focus);
                if let Some(at) = projection.point(to) {
                    painter.circle_filled(at, VERTEX_DOT, focus.color);
                }
            }
            MapTool::Select | MapTool::Move | MapTool::Measure | MapTool::Hull => {}
        }
    }

    /// Draws what the Move or Measure tool shows: the selection where it is going or the line
    /// measured, and the numbers in the view's lower left corner.
    fn draw_readout(
        &self,
        painter: &Painter,
        projection: &Projection,
        theme: &Theme,
        scene: &Scene,
        readout: Readout,
    ) {
        let focus = Stroke::new(2.0, theme.color(Token::Focus));
        match readout {
            Readout::Move { by, .. } if matches!(self.drag, Some(Drag::Selection(..))) => {
                let by = by.to_f32();
                for &(entity, brush) in &self.chosen {
                    let Some(shape) = scene.brush(entity, brush) else {
                        continue;
                    };
                    for [a, b] in &shape.lines {
                        projection.line(painter, [*a + by, *b + by], focus);
                    }
                }
            }
            Readout::Move { .. } => {}
            Readout::Measure { from, to } => {
                let (from, to) = (from.to_f32(), to.to_f32());
                projection.line(painter, [from, to], focus);
                for end in [from, to] {
                    if let Some(at) = projection.point(end) {
                        painter.circle_filled(at, VERTEX_DOT, focus.color);
                    }
                }
            }
        }
        let corner = painter.clip_rect().left_bottom();
        painter.text(
            egui::pos2(corner.x + READOUT_INSET, corner.y - READOUT_INSET),
            egui::Align2::LEFT_BOTTOM,
            readout.text(),
            egui::FontId::monospace(READOUT_SIZE),
            theme.color(Token::Text),
        );
    }
}
