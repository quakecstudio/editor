// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_heightmap.c, Terr_Brush_Insert, Terr_Brush_DeleteIdx, Terr_Brush_DeleteId, Heightmap_PointContents
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/q1bsp.c, Fragment_ClipPolyToPlane, Fragment_ClipPlaneToBrush

//! The brushes and curved patches that a program adds to a map while it runs (FTEBI-45).

mod calls;
mod clipping;
mod patches;
mod telling;

use qc_vm::convert::double_to_float;
use qs_units::{Bounds, Vec3};

use super::contents::Contents;

pub(crate) use clipping::MoverShape;
pub(super) use clipping::{AddedHit, Reach};
use patches::Patch;
pub use telling::BrushChange;
pub(super) use telling::{SVC_BRUSH_EDIT, Told};

/// `MAX_QPATH - 1`: the longest name of a texture.
const LONGEST_NAME: usize = 127;
/// The fewest faces that close a brush.
const FEWEST_FACES: usize = 4;
/// The most corners that a face of a brush may have.
const MOST_CORNERS: usize = 64;
/// The most of the numbers of brushes.
const LAST_ID: u32 = 0x00ff_ffff;
/// `FRAG_EPSILON`: how near a corner is to a plane that it is on.
const ON_PLANE: f32 = 1.0 / 32.0;
/// Half the side of the square that a face is cut from.
const LARGE: f32 = 32767.0;
/// How near a whole number a corner is to be moved onto it.
const NEARLY_WHOLE: f64 = 0.001;

/// The number that a program knows an added brush by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BrushId(u32);

impl BrushId {
    /// The number that a program gave.
    const fn of_program(id: i32) -> Self {
        Self(id.cast_unsigned())
    }

    /// The number as a program has it.
    pub(super) const fn number(self) -> i32 {
        self.0.cast_signed()
    }
}

/// The plane of a face, which looks out of the brush.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct FacePlane {
    pub(super) normal: Vec3,
    pub(super) dist: f32,
}

/// One face of a brush.
#[derive(Clone, Debug, Default, PartialEq)]
struct Face {
    texture: Vec<u8>,
    plane: FacePlane,
    /// How the texture lies on it: a direction and an offset for each side of the texture.
    axes: [(Vec3, f32); 2],
    corners: Vec<Vec3>,
}

/// What a brush is made of.
#[derive(Clone, Debug, PartialEq)]
enum Form {
    Faces(Vec<Face>),
    Patch(Patch),
}

/// Whether an editor has marked a brush.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Selection {
    #[default]
    Plain,
    Selected,
}

/// `brushes_t`: a brush that a program has added.
#[derive(Clone, Debug, PartialEq)]
pub struct Brush {
    id: BrushId,
    contents: Contents,
    bounds: Bounds,
    form: Form,
    selection: Selection,
}

/// The brushes that have been added to one map.
#[derive(Clone, Debug, Default)]
pub struct AddedBrushes {
    /// In FTE's order: the last one takes the place of one that is removed.
    list: Vec<Brush>,
    last_id: u32,
    /// The box of every brush that there has been.
    bounds: Option<Bounds>,
}

/// Why a brush was not added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NotClosed;

/// What a developer is told of a face that is left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeftOut {
    Duplicate,
    Redundant,
}

impl LeftOut {
    const fn line(self) -> &'static [u8] {
        match self {
            Self::Duplicate => b"duplicate plane\n",
            Self::Redundant => b"redundant face\n",
        }
    }
}

/// `Fragment_ClipPolyToPlane`: the part of a face's corners that is behind `plane`.
fn cut(corners: &[Vec3], plane: FacePlane) -> Vec<Vec3> {
    let normal = -plane.normal;
    let kept: Vec<(Vec3, f32)> = corners
        .iter()
        .map(|&corner| (corner, corner.dot(normal) - -plane.dist))
        .collect();
    if kept.iter().all(|(_, inside)| *inside < -ON_PLANE) {
        return Vec::new();
    }
    if kept.iter().all(|(_, inside)| *inside >= -ON_PLANE) {
        return corners.to_vec();
    }
    let mut part = Vec::new();
    let next = kept.iter().cycle().skip(1);
    for (&(from, inside), &(to, next_inside)) in kept.iter().zip(next) {
        let is_on = |inside: f32| (-ON_PLANE..=ON_PLANE).contains(&inside);
        if inside >= -ON_PLANE {
            part.push(from);
        }
        if is_on(inside) || is_on(next_inside) || (inside > 0.0) == (next_inside > 0.0) {
            continue;
        }
        let fraction = inside / (inside - next_inside);
        part.push(from + (to - from) * fraction);
    }
    part
}

/// `Fragment_ClipPlaneToBrush`: the corners of face `number` of a brush of these planes, none
/// when the others cut it away.
fn corners_of(planes: &[FacePlane], number: usize) -> Vec<Vec3> {
    let Some(face) = planes.get(number) else {
        return Vec::new();
    };
    let [x, y, z] = face.normal.get().map(f32::abs);
    let away = if z > x && z > y {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    };
    let (right, _) = face.normal.cross(away).normalize();
    let (forward, _) = face.normal.cross(right).normalize();
    let middle = face.normal * face.dist;
    let mut corners: Vec<Vec3> = [
        (LARGE, LARGE),
        (LARGE, -LARGE),
        (-LARGE, -LARGE),
        (-LARGE, LARGE),
    ]
    .into_iter()
    .map(|(across, along)| middle.scaled_add(across, right).scaled_add(along, forward))
    .collect();
    for (n, plane) in planes.iter().enumerate() {
        if n == number {
            continue;
        }
        corners = cut(&corners, *plane);
        if corners.len() <= 2 {
            return Vec::new();
        }
    }
    let settle = |part: f32| {
        let whole = (f64::from(part) + f64::from(crate::HALF)).floor();
        if (f64::from(part) - whole).abs() < NEARLY_WHOLE {
            double_to_float(whole)
        } else {
            part
        }
    };
    corners.iter().map(|corner| corner.map(settle)).collect()
}

impl Brush {
    /// Whether `point` is in it. A patch has no inside.
    fn holds(&self, point: Vec3) -> bool {
        match &self.form {
            Form::Faces(faces) => faces
                .iter()
                .all(|face| face.plane.dist - point.dot(face.plane.normal) >= 0.0),
            Form::Patch(_) => false,
        }
    }
}

impl AddedBrushes {
    fn get(&self, id: BrushId) -> Option<&Brush> {
        self.list.iter().find(|brush| brush.id == id)
    }

    /// The box of the map that `map` is the box of, with every brush that has been added.
    pub(super) fn bounds(&self, map: Bounds) -> Bounds {
        self.bounds.map_or(map, |bounds| bounds.joined(map))
    }

    /// `Heightmap_PointContents`: what the brushes have at `point`.
    pub(super) fn contents(&self, point: Vec3) -> Contents {
        let holding = self.list.iter().filter(|brush| brush.holds(point));
        holding.fold(Contents::EMPTY, |all, brush| all | brush.contents)
    }

    /// `Terr_Brush_DeleteId`: takes a brush away; `None` when there is none of the number.
    fn remove(&mut self, id: BrushId) -> Option<Brush> {
        let place = self.list.iter().position(|brush| brush.id == id)?;
        Some(self.list.swap_remove(place))
    }

    /// `Terr_Brush_Insert` for a brush of `faces`, whose corners are worked out. What a developer
    /// is told of the faces that are left out goes to `told`.
    fn insert(
        &mut self,
        contents: Contents,
        faces: Vec<Face>,
        told: &mut Vec<LeftOut>,
    ) -> Result<&Brush, NotClosed> {
        let planes: Vec<FacePlane> = faces.iter().map(|face| face.plane).collect();
        let mut kept: Vec<Face> = Vec::with_capacity(faces.len());
        for (number, mut face) in faces.into_iter().enumerate() {
            if kept.iter().any(|other| other.plane == face.plane) {
                told.push(LeftOut::Duplicate);
                continue;
            }
            face.corners = corners_of(&planes, number);
            if face.corners.is_empty() || face.corners.len() > MOST_CORNERS {
                told.push(LeftOut::Redundant);
                continue;
            }
            kept.push(face);
        }
        if kept.len() < FEWEST_FACES {
            return Err(NotClosed);
        }
        let corners: Vec<Vec3> = kept.iter().flat_map(|face| face.corners.clone()).collect();
        let bounds = Bounds::around(&corners).ok_or(NotClosed)?;
        Ok(self.add(contents, bounds, Form::Faces(kept)))
    }

    /// The rest of `Terr_Brush_Insert`: gives the brush a number that no other has.
    fn add(&mut self, contents: Contents, bounds: Bounds, form: Form) -> &Brush {
        let id = loop {
            self.last_id = self.last_id.wrapping_add(1);
            let id = BrushId(self.last_id & LAST_ID);
            if self.get(id).is_none() {
                break id;
            }
        };
        self.bounds = Some(self.bounds.map_or(bounds, |all| all.joined(bounds)));
        self.list.push_mut(Brush {
            id,
            contents,
            bounds,
            form,
            selection: Selection::default(),
        })
    }
}

#[cfg(test)]
mod tests;
