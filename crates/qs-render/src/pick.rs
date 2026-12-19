// SPDX-License-Identifier: GPL-3.0-or-later

//! Picking (P5-05): what a ray from the eye hits first among a mesh's triangles, so a click
//! in the map view selects the surface, brush entity or texture under the pointer.
//!
//! GLQuake has no picking; the map editors this follows (TrenchBroom, Radiant) cast a ray
//! from the eye through the pointer and take the nearest surface it hits, as here. Each model
//! is placed by its current matrix, so a door is picked where it is drawn.

use crate::mesh::{MapMesh, ModelIndex, TextureIndex, Vertex};
use qs_units::Vec3;

/// What a ray hit first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The model hit.
    pub model: ModelIndex,
    /// The texture of the surface hit.
    pub texture: TextureIndex,
    /// The first index of the triangle hit, into [`MapMesh::indices`].
    pub triangle: usize,
    /// How far along the ray it was, in map units.
    pub distance: f32,
    /// Where it was, in the map.
    pub point: Vec3,
}

impl MapMesh {
    /// The nearest triangle the ray from `origin` along `direction` hits from either side,
    /// each model placed by `placements`' matrix, the world's first, as
    /// `crate::MapRenderer::set_placements` draws them; a model with no matrix there by its
    /// placement when the mesh was built. `None` when it hits nothing.
    #[must_use]
    pub fn pick(&self, origin: Vec3, direction: Vec3, placements: &[[[f32; 4]; 4]]) -> Option<Hit> {
        let mut best: Option<Hit> = None;
        for batch in &self.batches {
            let Some(matrix) = placements
                .get(batch.model.get())
                .copied()
                .or_else(|| self.models.get(batch.model.get()).map(|p| p.matrix()))
            else {
                continue;
            };
            let first = usize::try_from(batch.first).unwrap_or(usize::MAX);
            let count = usize::try_from(batch.count).unwrap_or(0);
            let indices = self
                .indices
                .get(first..first.saturating_add(count))
                .unwrap_or_default();
            for (n, &[i, j, k]) in indices.as_chunks::<3>().0.iter().enumerate() {
                let corner = |index: u32| -> Option<Vec3> {
                    let Vertex { position, .. } =
                        self.vertices.get(usize::try_from(index).ok()?)?;
                    Some(transform(&matrix, *position))
                };
                let (Some(a), Some(b), Some(c)) = (corner(i), corner(j), corner(k)) else {
                    continue;
                };
                let Some(distance) = intersect(origin, direction, [a, b, c]) else {
                    continue;
                };
                if best.is_none_or(|hit| distance < hit.distance) {
                    best = Some(Hit {
                        model: batch.model,
                        texture: batch.texture,
                        triangle: first.saturating_add(n.saturating_mul(3)),
                        distance,
                        point: origin + direction * distance,
                    });
                }
            }
        }
        best
    }
}

/// The vertex `point` moved by the column-major `matrix`.
fn transform(&[c0, c1, c2, c3]: &[[f32; 4]; 4], [x, y, z]: [f32; 3]) -> Vec3 {
    let row = |i: usize| -> f32 {
        let at = |column: [f32; 4]| column.get(i).copied().unwrap_or(0.0);
        at(c0) * x + at(c1) * y + at(c2) * z + at(c3)
    };
    Vec3::new(row(0), row(1), row(2))
}

/// The Möller–Trumbore ray and triangle test: how far along the ray it meets the triangle,
/// in front of the origin, from either side.
fn intersect(origin: Vec3, direction: Vec3, [a, b, c]: [Vec3; 3]) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let p = direction.cross(e2);
    // A ray along the triangle's plane has no crossing: its inverse is not finite.
    let inverse = 1.0 / e1.dot(p);
    if !inverse.is_finite() {
        return None;
    }
    let t_vector = origin - a;
    let u = t_vector.dot(p) * inverse;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = t_vector.cross(e1);
    let v = direction.dot(q) * inverse;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inverse;
    (t > 0.0).then_some(t)
}

#[cfg(test)]
mod tests;
