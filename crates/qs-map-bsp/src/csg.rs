// SPDX-License-Identifier: GPL-3.0-or-later

//! CSG: the faces of an entity's brushes that are not inside another brush, gathered by plane
//! into surfaces (QBSP-6).

use std::collections::BTreeMap;

use crate::brush::BrushSet;
use crate::math::all;
use crate::planes::{PlaneId, Planes, Side};
use crate::winding::split_face;
use crate::{CompileError, Contents, Face, Surface};

impl Planes {
    /// Each face of `inside` cut by the stored plane `split`: the part on the side `outside_side`
    /// faces goes to `outside`, the rest stays inside, `ClipInside` (QBSP-6.1, QBSP-6.7).
    fn clip_inside(
        &self,
        inside: Vec<Face>,
        outside: &mut Vec<Face>,
        split: PlaneId,
        outside_side: Side,
        precedence: Precedence,
        face_points: usize,
    ) -> Result<Vec<Face>, CompileError> {
        let mut kept = Vec::new();
        let plane = self.get(split);
        for face in inside {
            let (to_outside, to_inside) = if face.plane == split {
                if face.side != outside_side || precedence == Precedence::Later {
                    // Always clip off a face facing the other way, and one a later brush covers.
                    (None, Some(face))
                } else {
                    (Some(face), None)
                }
            } else {
                let (front, back) = split_face(&face.points, plane, face_points)?;
                let front = front.map(|points| Face {
                    points,
                    ..face.clone()
                });
                let back = back.map(|points| Face { points, ..face });
                match outside_side {
                    Side::Front => (front, back),
                    Side::Back => (back, front),
                }
            };
            if let Some(face) = to_outside {
                outside.insert(0, face);
            }
            if let Some(face) = to_inside {
                kept.insert(0, face);
            }
        }
        Ok(kept)
    }
}

/// Whether the brush cutting another comes after it in CSG order (QBSP-6.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Precedence {
    Earlier,
    Later,
}

impl BrushSet {
    /// The surfaces of a brush set: every face not inside another brush, merged on its plane,
    /// `CSGFaces` and `BuildSurfaces` (QBSP-6).
    pub(crate) fn csg_faces(
        &self,
        planes: &Planes,
        face_points: usize,
    ) -> Result<Vec<Surface>, CompileError> {
        let mut valid: BTreeMap<PlaneId, Vec<Face>> = BTreeMap::new();
        for (index, b1) in self.brushes.iter().enumerate() {
            // `CopyFacesToOutside` adds each face to the front of the list.
            let mut outside: Vec<Face> = Vec::new();
            for face in &b1.faces {
                outside.insert(
                    0,
                    Face {
                        contents: [Contents::Empty, b1.contents],
                        ..face.clone()
                    },
                );
            }
            let mut precedence = Precedence::Earlier;
            for (other, b2) in self.brushes.iter().enumerate() {
                if other == index {
                    precedence = Precedence::Later;
                    continue;
                }
                if !all(b1.bounds.mins(), b2.bounds.maxs(), |low, high| low <= high)
                    || !all(b1.bounds.maxs(), b2.bounds.mins(), |high, low| high >= low)
                {
                    continue;
                }
                let mut inside = core::mem::take(&mut outside);
                for face in &b2.faces {
                    inside = planes.clip_inside(
                        inside,
                        &mut outside,
                        face.plane,
                        face.side,
                        precedence,
                        face_points,
                    )?;
                }
                // `FreeInside`: a solid brush keeps its faces inside a liquid or sky, facing it.
                if b1.contents == Contents::Solid && b2.contents.is_liquid_or_sky() {
                    for mut face in inside {
                        face.contents[0] = b2.contents;
                        outside.insert(0, face);
                    }
                }
            }
            // `SaveOutside`.
            for face in outside {
                let list = valid.entry(face.plane).or_default();
                let mirror = (b1.contents != Contents::Solid).then(|| Face {
                    side: face.side.other(),
                    contents: [face.contents[1], face.contents[0]],
                    points: face.points.iter().rev().copied().collect(),
                    ..face.clone()
                });
                planes.merge_into(list, face);
                if let Some(mirror) = mirror {
                    planes.merge_into(list, mirror);
                }
                list.reverse();
            }
        }
        // `BuildSurfaces` adds each plane's surface to the front of the list.
        let mut surfaces = Vec::new();
        for (plane, faces) in valid {
            if faces.is_empty() {
                continue;
            }
            surfaces.insert(0, Surface::new(plane, faces));
        }
        Ok(surfaces)
    }
}

#[cfg(test)]
mod tests;
