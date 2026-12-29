// SPDX-License-Identifier: GPL-3.0-or-later

//! What the left button drags: the drag's start, what it shows on the way, and the edit it ends
//! in.

use super::input::PaneInput;
use super::rays::facing;
use crate::map::panes::Pane;
use std::collections::BTreeMap;

use eframe::egui::{Pos2, Ui};
use qs_layout::MapGrid;
use qs_map_edit::uv::FaceRef;
use qs_map_edit::{BrushIndex, EntityIndex, ExtrudeMode};
use qs_units::{Axis, DVec3, Vec3};

use super::action::BrushAction;
use super::rays::{
    ALONG_PLANE, Ray, at_height, ground_box, meets, single_point, snapped, upright_facing,
};
use super::tool::MapTool;
use super::{BrushRef, BrushTools};
use crate::map::panes::Projection;
use crate::map::scene::{Scene, single};
use crate::strings::{measure_readout, move_readout};

/// The height of a box the Brush tool draws, in map units: four grid steps.
pub(super) const BRUSH_HEIGHT: f32 = 64.0;

/// The height of a box the Shape tool fills, in map units: eight grid steps.
pub(super) const SHAPE_HEIGHT: f32 = 128.0;

/// How near the pointer must be to a corner, in points, for the Vertex tool to take it.
const VERTEX_REACH: f32 = 8.0;

/// How far ahead along the pointer's ray a measure's first point is, in map units: on the
/// plane facing the view there, in front of the camera.
const MEASURE_AHEAD: f32 = 256.0;

/// What the Move or Measure tool shows, while it drags and after.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Readout {
    /// The selection moved by `by`, the pointer at `at`.
    Move {
        /// The move so far, on the grid.
        by: DVec3,
        /// Where the pointer is, on the grid.
        at: DVec3,
    },
    /// From one point to another, both on the grid.
    Measure {
        /// Where it starts.
        from: DVec3,
        /// Where it ends.
        to: DVec3,
    },
}

impl Readout {
    /// Its text, in Quake units.
    pub(crate) fn text(self) -> String {
        match self {
            Self::Move { by, at } => move_readout(by, at),
            Self::Measure { from, to } => {
                let along = [to.x() - from.x(), to.y() - from.y(), to.z() - from.z()];
                let distance = along.iter().map(|c| c * c).sum::<f64>().sqrt();
                measure_readout(distance, DVec3::from_array(along))
            }
        }
    }
}

/// What the left button is dragging.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Drag {
    /// A box or a cut line, from this point on the ground.
    Ground(Vec3),
    /// A corner of a brush, from where it is.
    Corner(BrushRef, DVec3),
    /// The selected brushes, from this point, on the plane across this axis through it.
    Selection(Vec3, Axis),
    /// A measure, from this point, on the plane across this axis through it.
    Measure(Vec3, Axis),
    /// A face of a selected brush, from where it was grabbed, along its outward normal, in a
    /// mode of TrenchBroom's extrude tool (P7-08).
    Face(FaceRef, Vec3, Vec3, ExtrudeMode),
}

impl Drag {
    /// How far along a face drag's normal the pointer's `ray` is, from where the face was
    /// grabbed: the nearest point of the normal's line to the ray, on `grid`.
    fn face_distance(from: Vec3, normal: Vec3, (start, direction): Ray, grid: MapGrid) -> f64 {
        let to_start = start - from;
        let along = direction.dot(normal);
        let across = 1.0 - along * along;
        if across < ALONG_PLANE {
            return 0.0;
        }
        let s = (to_start.dot(normal) - to_start.dot(direction) * along) / across;
        grid.snap(f64::from(s))
    }
}

/// How a Move drag is held to an axis, by the keys held (TrenchBroom's axis restriction).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Restrict {
    /// Across the drag's plane.
    Free,
    /// Up and down only, with Alt.
    Vertical,
    /// Along the axis moved farthest, with Shift.
    OneAxis,
}

impl BrushTools {
    /// What a Move or Measure drag shows with the pointer on `ray`.
    pub(super) fn readout(
        drag: Drag,
        ray: Ray,
        grid: MapGrid,
        restrict: Restrict,
    ) -> Option<Readout> {
        let moved = |from: DVec3, to: DVec3| Readout::Move {
            by: to - from,
            at: to,
        };
        match drag {
            Drag::Selection(from, axis) => {
                // TrenchBroom's axis restriction: Alt moves up and down, across the upright
                // plane facing the camera most; Shift keeps the farthest axis of the move.
                let plane = match restrict {
                    Restrict::Vertical => upright_facing(ray),
                    Restrict::Free | Restrict::OneAxis => axis,
                };
                let from = snapped(from, grid);
                let mut to = snapped(meets(plane, ray, single_point(from))?, grid);
                match restrict {
                    Restrict::Vertical => {
                        let [fx, fy, _] = from.get();
                        let [_, _, tz] = to.get();
                        to = DVec3::new(fx, fy, tz);
                    }
                    Restrict::OneAxis => {
                        let by = (to - from).get().map(f64::abs);
                        let far = by
                            .iter()
                            .enumerate()
                            .max_by(|a, b| a.1.total_cmp(b.1))
                            .map_or(0, |(i, _)| i);
                        let mut kept = to.get();
                        for (i, (c, f)) in kept.iter_mut().zip(from.get()).enumerate() {
                            if i != far {
                                *c = f;
                            }
                        }
                        to = DVec3::from_array(kept);
                    }
                    Restrict::Free => {}
                }
                Some(moved(from, to))
            }
            Drag::Measure(from, axis) => Some(Readout::Measure {
                from: snapped(from, grid),
                to: snapped(meets(axis, ray, from)?, grid),
            }),
            Drag::Corner(_, from) => {
                let [x, y, _] = snapped(at_height(ray, single(from.z()))?, grid).get();
                Some(moved(from, DVec3::new(x, y, from.z())))
            }
            Drag::Ground(_) | Drag::Face(..) => None,
        }
    }

    /// The moves of the selected brushes by `by`, one per entity holding them; the brushes
    /// stay selected where they go.
    pub(super) fn moved(&mut self, by: DVec3) -> Vec<BrushAction> {
        let mut by_entity: BTreeMap<EntityIndex, Vec<BrushIndex>> = BTreeMap::new();
        for &(entity, brush) in &self.chosen {
            by_entity.entry(entity).or_default().push(brush);
            if let Some(corners) = self.seen.get_mut(&(entity, brush)) {
                for corner in corners {
                    *corner = DVec3::new(
                        corner.x() + by.x(),
                        corner.y() + by.y(),
                        corner.z() + by.z(),
                    );
                }
            }
        }
        by_entity
            .into_iter()
            .map(|(entity, brushes)| BrushAction::Move(entity, brushes, by, self.lock))
            .collect()
    }

    /// TrenchBroom's extrude tool (P7-08): Shift and a drag on a face of a selected brush moves
    /// it along its normal; with Cmd it splits, Cmd+Alt stamps, Alt moves the face. The face
    /// grabbed at `place`, where, its normal and the mode; none without Shift or a selected
    /// brush's face there.
    pub(super) fn face_grab(&self, ui: &Ui, at: PaneInput<'_>, place: Pos2) -> Option<Drag> {
        let (scene, (start, direction)) = (at.scene, at.ray(place));
        let held = ui.input(|i| i.modifiers);
        // Shift on the Move tool holds its drag to one axis, so a face is not grabbed there.
        if !held.shift || self.tool == MapTool::Move {
            return None;
        }
        let face = scene.pick_face(start, direction, at.hidden)?;
        if !self.chosen.contains(&(face.entity, face.brush)) {
            return None;
        }
        let (normal, distance) = scene.face(face)?.plane;
        let t = (distance - normal.dot(start)) / normal.dot(direction);
        let hit = start + direction * t;
        let mode = match (held.command, held.alt) {
            (true, true) => ExtrudeMode::Stamp,
            (true, false) => ExtrudeMode::Split,
            (false, true) => ExtrudeMode::Move,
            (false, false) => ExtrudeMode::Extrude,
        };
        Some(Drag::Face(face, hit, normal, mode))
    }

    /// What the tool chosen starts dragging at `place`.
    pub(super) fn drag_from(&self, at: PaneInput<'_>, place: Pos2) -> Option<Drag> {
        let ray = at.ray(place);
        match self.tool {
            MapTool::Select | MapTool::Hull => None,
            MapTool::Brush | MapTool::Clip | MapTool::Shape => {
                at_height(ray, 0.0).map(Drag::Ground)
            }
            MapTool::Vertex => self
                .corner_near(at.scene, at.projection, place)
                .map(|(brush, corner)| Drag::Corner(brush, corner)),
            MapTool::Move => {
                let bounds = self.bounds(at.scene)?;
                let middle = single_point((bounds.mins() + bounds.maxs()) / 2.0);
                // In the 3D view a move is across the ground, as TrenchBroom's; a 2D view
                // moves across its own plane.
                let axis = match at.pane {
                    Pane::Perspective => Axis::Z,
                    Pane::Plan(_) => facing(ray),
                };
                meets(axis, ray, middle).map(|from| Drag::Selection(from, axis))
            }
            MapTool::Measure => {
                let (start, direction) = ray;
                let ahead = start + direction * MEASURE_AHEAD;
                let axis = facing(ray);
                meets(axis, ray, ahead).map(|from| Drag::Measure(from, axis))
            }
        }
    }

    /// The corner of a selected brush nearest `at` in the view, within reach.
    pub(super) fn corner_near(
        &self,
        scene: &Scene,
        projection: &Projection,
        at: Pos2,
    ) -> Option<(BrushRef, DVec3)> {
        let mut best: Option<(f32, BrushRef, DVec3)> = None;
        for &(entity, brush) in &self.chosen {
            let Some(shape) = scene.brush(entity, brush) else {
                continue;
            };
            for &corner in &shape.vertices {
                let Some(drawn) = projection.point(corner.to_f32()) else {
                    continue;
                };
                let distance = drawn.distance(at);
                if distance <= VERTEX_REACH && best.is_none_or(|(d, _, _)| distance < d) {
                    best = Some((distance, (entity, brush), corner));
                }
            }
        }
        best.map(|(_, brush, corner)| (brush, corner))
    }

    /// The edit a drag ending on `ray` makes.
    pub(super) fn finish(&self, drag: Drag, ray: Ray) -> Option<BrushAction> {
        match (self.tool, drag) {
            (_, Drag::Face(face, from, normal, mode)) => {
                let by = Drag::face_distance(from, normal, ray, self.grid);
                (by.abs() > 0.0).then_some(BrushAction::Extrude(face, by, self.lock, mode))
            }
            (MapTool::Brush, Drag::Ground(from)) => {
                let to = at_height(ray, from.z())?;
                let ground = ground_box(from, to, BRUSH_HEIGHT);
                let (min, max) = (ground.mins(), ground.maxs());
                Some(BrushAction::Create(
                    snapped(min, self.grid),
                    snapped(max, self.grid),
                ))
            }
            (MapTool::Shape, Drag::Ground(from)) => {
                let to = at_height(ray, from.z())?;
                let ground = ground_box(from, to, SHAPE_HEIGHT);
                let (min, max) = (ground.mins(), ground.maxs());
                Some(BrushAction::Shape(
                    snapped(min, self.grid),
                    snapped(max, self.grid),
                    self.shape.spec(),
                ))
            }
            (MapTool::Clip, Drag::Ground(from)) => {
                let &(entity, brush) = self.chosen.first()?;
                let (a, b) = (
                    snapped(from, self.grid),
                    snapped(at_height(ray, from.z())?, self.grid),
                );
                (a != b).then(|| {
                    let above = [b.x(), b.y(), b.z() + 1.0];
                    BrushAction::Clip(entity, brush, [a, b, DVec3::from_array(above)], self.keep)
                })
            }
            (MapTool::Vertex, Drag::Corner((entity, brush), from)) => {
                let to = at_height(ray, single(from.z()))?;
                let [x, y, _] = snapped(to, self.grid).get();
                if self.corners.len() > 1 && self.corners.contains(&from) {
                    let by = [x - from.x(), y - from.y()];
                    let moves = self
                        .corners
                        .iter()
                        .map(|&c| (c, DVec3::new(c.x() + by[0], c.y() + by[1], c.z())))
                        .collect();
                    return Some(BrushAction::Vertices(entity, brush, moves));
                }
                Some(BrushAction::Vertex(
                    entity,
                    brush,
                    from,
                    DVec3::new(x, y, from.z()),
                ))
            }
            (
                MapTool::Select
                | MapTool::Brush
                | MapTool::Clip
                | MapTool::Vertex
                | MapTool::Move
                | MapTool::Measure
                | MapTool::Shape
                | MapTool::Hull,
                _,
            ) => None,
        }
    }
}
