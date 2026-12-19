// SPDX-License-Identifier: GPL-3.0-or-later

//! The map editor's selection commands (P7-08, MAP-30), TrenchBroom's Edit menu's: Select All,
//! Select Siblings, Invert Selection, and the selections a brush makes, Select Touching, Select
//! Inside and Select Tall, as its manual's "Selecting Objects" describes them. Each reads the
//! scene the view draws, so what is hidden is never selected.

use std::collections::BTreeSet;

use qs_map_edit::{BrushIndex, EntityIndex};
use qs_units::{Axis, Vec3};

use crate::map_scene::{BrushShape, Line, Scene};

/// A brush, by its entity and its place among the entity's brushes.
pub(crate) type BrushRef = (EntityIndex, BrushIndex);

/// What a selection is: whole entities and brushes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Picked {
    /// Whole entities, the world never among them.
    pub(crate) entities: Vec<EntityIndex>,
    /// Brushes, each by its entity.
    pub(crate) brushes: Vec<BrushRef>,
}

/// Which objects a selecting brush picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Region {
    /// Those it touches (TrenchBroom's Select Touching).
    Touching,
    /// Those wholly inside it (Select Inside).
    Inside,
    /// Those inside it stretched without end along an axis, as a 2D view sees it (Select
    /// Tall).
    Tall(Axis),
}

/// How far a point may be past a plane and still be on it, in map units.
const ON_PLANE: f32 = 0.01;

impl Scene {
    /// Everything not hidden: every entity but the world, and the world's brushes.
    pub(crate) fn all(&self, hidden: &BTreeSet<EntityIndex>) -> Picked {
        Picked {
            entities: self
                .entities
                .iter()
                .map(|shape| shape.index)
                .filter(|entity| !hidden.contains(entity))
                .collect(),
            brushes: self
                .brushes
                .iter()
                .filter(|shape| shape.entity.is_world() && !hidden.contains(&shape.entity))
                .map(|shape| (shape.entity, shape.brush))
                .collect(),
        }
    }

    /// Everything not hidden that `picked` leaves out.
    pub(crate) fn inverted(&self, picked: &Picked, hidden: &BTreeSet<EntityIndex>) -> Picked {
        let all = self.all(hidden);
        Picked {
            entities: all
                .entities
                .into_iter()
                .filter(|entity| !picked.entities.contains(entity))
                .collect(),
            brushes: all
                .brushes
                .into_iter()
                .filter(|brush| !picked.brushes.contains(brush))
                .collect(),
        }
    }

    /// Every brush of the entities holding `brushes`: TrenchBroom's Select Siblings.
    pub(crate) fn siblings(&self, brushes: &[BrushRef]) -> Vec<BrushRef> {
        let owners: BTreeSet<EntityIndex> = brushes.iter().map(|&(entity, _)| entity).collect();
        self.brushes
            .iter()
            .filter(|shape| owners.contains(&shape.entity))
            .map(|shape| (shape.entity, shape.brush))
            .collect()
    }

    /// Every brush the ray from `start` along `direction` enters, nearest first, none hidden:
    /// what selection drilling steps through (P7-08).
    pub(crate) fn brushes_along(
        &self,
        start: Vec3,
        direction: Vec3,
        hidden: &BTreeSet<EntityIndex>,
    ) -> Vec<BrushRef> {
        let mut entered: Vec<(f32, BrushRef)> = self
            .brushes
            .iter()
            .filter(|shape| !hidden.contains(&shape.entity))
            .filter_map(|shape| {
                let t = shape.entered(start, direction)?;
                Some((t, (shape.entity, shape.brush)))
            })
            .collect();
        entered.sort_by(|a, b| a.0.total_cmp(&b.0));
        entered.into_iter().map(|(_, brush)| brush).collect()
    }

    /// The brush a click in a 2D view picks: of those under the pointer along the view's
    /// `axis`, the one smallest across the view, as TrenchBroom picks the smallest visible
    /// area there (its manual's "Selecting Objects"), here by each brush's box.
    pub(crate) fn pick_across(
        &self,
        start: Vec3,
        direction: Vec3,
        axis: Axis,
        hidden: &BTreeSet<EntityIndex>,
    ) -> Option<BrushRef> {
        let across = |shape: &BrushShape| {
            let corners = shape.corners();
            let extent = |i: Axis| {
                let values = corners.iter().map(|c| c[i]);
                let (low, high) = values.fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), v| {
                    (l.min(v), h.max(v))
                });
                high - low
            };
            Axis::ALL
                .into_iter()
                .filter(|&i| i != axis)
                .map(extent)
                .product::<f32>()
        };
        self.brushes_along(start, direction, hidden)
            .into_iter()
            .filter_map(|(entity, brush)| self.brush(entity, brush).map(|s| (across(s), s)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, shape)| (shape.entity, shape.brush))
    }

    /// What the brushes `by` pick in `region`, themselves left out, nothing hidden picked.
    pub(crate) fn picked_by(
        &self,
        by: &[BrushRef],
        region: Region,
        hidden: &BTreeSet<EntityIndex>,
    ) -> Picked {
        let selectors: Vec<&BrushShape> = by
            .iter()
            .filter_map(|&(entity, brush)| self.brush(entity, brush))
            .collect();
        let planes_of = |shape: &BrushShape| -> Vec<(Vec3, f32)> {
            match region {
                Region::Tall(axis) => shape
                    .planes
                    .iter()
                    .filter(|(normal, _)| normal[axis].abs() < f32::EPSILON)
                    .copied()
                    .collect(),
                Region::Touching | Region::Inside => shape.planes.clone(),
            }
        };
        // Two convex solids touch unless a face plane of one has all of the other past it, or the
        // cross of an edge of each parts them (the separating axis test).
        let takes = |points: &[Vec3], own: &[(Vec3, f32)], edges: &[Vec3]| {
            selectors.iter().any(|selector| {
                let planes = planes_of(selector);
                match region {
                    Region::Touching => {
                        let theirs = selector.corners();
                        !planes.iter().any(|&plane| all_outside(points, plane))
                            && !own.iter().any(|&plane| all_outside(&theirs, plane))
                            && !edges_part(
                                points,
                                edges,
                                &theirs,
                                &edge_directions(&selector.lines),
                            )
                    }
                    Region::Inside | Region::Tall(_) => planes
                        .iter()
                        .all(|&plane| points.iter().all(|&p| !outside(p, plane))),
                }
            })
        };
        let brushes = self
            .brushes
            .iter()
            .filter(|shape| !hidden.contains(&shape.entity))
            .filter(|shape| !by.contains(&(shape.entity, shape.brush)))
            .filter(|shape| {
                takes(
                    &shape.corners(),
                    &shape.planes,
                    &edge_directions(&shape.lines),
                )
            })
            .map(|shape| (shape.entity, shape.brush))
            .collect();
        // The entities holding the selecting brushes are left out with them.
        let owners: BTreeSet<EntityIndex> = by.iter().map(|&(entity, _)| entity).collect();
        let entities = self
            .entities
            .iter()
            .filter(|shape| !hidden.contains(&shape.index) && !owners.contains(&shape.index))
            .filter(|shape| {
                takes(
                    &box_corners(shape.bounds),
                    &box_planes(shape.bounds),
                    &BOX_EDGES,
                )
            })
            .map(|shape| shape.index)
            .collect();
        Picked { entities, brushes }
    }
}

impl BrushShape {
    /// Its corners as drawn.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a brush corner of a map is well inside f32's range"
    )]
    fn corners(&self) -> Vec<Vec3> {
        self.vertices
            .iter()
            .map(|corner| Vec3::from(corner.map(|c| c as f32)))
            .collect()
    }
}

/// The eight corners of the box `[min, max]`.
fn box_corners([min, max]: [Vec3; 2]) -> Vec<Vec3> {
    let mut corners = Vec::new();
    for x in [min.x(), max.x()] {
        for y in [min.y(), max.y()] {
            for z in [min.z(), max.z()] {
                corners.push(Vec3::new(x, y, z));
            }
        }
    }
    corners
}

/// The six face planes of the box `[min, max]`, each a normal pointing out and a distance.
fn box_planes([min, max]: [Vec3; 2]) -> Vec<(Vec3, f32)> {
    vec![
        (Vec3::new(1.0, 0.0, 0.0), max.x()),
        (Vec3::new(-1.0, 0.0, 0.0), -min.x()),
        (Vec3::new(0.0, 1.0, 0.0), max.y()),
        (Vec3::new(0.0, -1.0, 0.0), -min.y()),
        (Vec3::new(0.0, 0.0, 1.0), max.z()),
        (Vec3::new(0.0, 0.0, -1.0), -min.z()),
    ]
}

/// Whether `point` is past the plane `(normal, distance)`, on the side its normal points to.
fn outside(point: Vec3, (normal, distance): (Vec3, f32)) -> bool {
    normal.dot(point) - distance > ON_PLANE
}

/// The directions of a box's edges: the map's axes.
const BOX_EDGES: [Vec3; 3] = [
    Vec3::new(1.0, 0.0, 0.0),
    Vec3::new(0.0, 1.0, 0.0),
    Vec3::new(0.0, 0.0, 1.0),
];

/// Each of `lines`' directions, unnormalized.
fn edge_directions(lines: &[Line]) -> Vec<Vec3> {
    lines.iter().map(|&[a, b]| b - a).collect()
}

/// Whether the cross of an edge direction of each of two convex solids is an axis along which
/// their corners `a` and `b` lie apart, by more than [`ON_PLANE`].
fn edges_part(a: &[Vec3], a_edges: &[Vec3], b: &[Vec3], b_edges: &[Vec3]) -> bool {
    let span = |points: &[Vec3], across: Vec3| {
        points
            .iter()
            .map(|&p| p.dot(across))
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), d| {
                (lo.min(d), hi.max(d))
            })
    };
    a_edges.iter().any(|&a_edge| {
        b_edges.iter().any(|&b_edge| {
            let across = a_edge.cross(b_edge);
            let length = across.dot(across).sqrt();
            if length < f32::EPSILON {
                return false;
            }
            let ((a_lo, a_hi), (b_lo, b_hi)) = (span(a, across), span(b, across));
            let gap = ON_PLANE * length;
            a_hi + gap < b_lo || b_hi + gap < a_lo
        })
    })
}

/// Whether every one of `points` is past the plane: the plane parts them from the brush.
fn all_outside(points: &[Vec3], plane: (Vec3, f32)) -> bool {
    !points.is_empty() && points.iter().all(|&p| outside(p, plane))
}

#[cfg(test)]
mod tests;
