// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/gl/gl_heightmap.c, Heightmap_Trace_Brush, Heightmap_Trace_Quad, Heightmap_Trace_Patch, Heightmap_Trace

//! A box moved against the brushes that a program has added (FTEBI-45.9).

use qc_builtins::fte::vectors::Axes;
use qc_vm::convert::double_to_float;
use qs_units::{Bounds, DVec3, Vec3};

use super::{AddedBrushes, Brush, BrushId, Face, FacePlane, Form};
use crate::collision::{DIST_EPSILON, Trace, TracePlane};
use crate::fteqw::contents::Contents;
use crate::fteqw::trace::{Impact, Movement, Struck};

/// What a move enters before it has entered anything, and leaves before it has left anything.
const NOT_ENTERED: f64 = -1.0;
const NOT_LEFT: f64 = 10.0;
/// How far around a square of a patch a move is stopped.
const PATCH_SKIN: f32 = 1.0 / 64.0;
/// The parts of a box's width and depth that make a capsule's radius.
const QUARTER: f64 = 4.0;

/// The shape of what moves: `geomtype` of the entity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MoverShape {
    #[default]
    Box,
    /// `GEOMTYPE_CAPSULE`: a pillar with round ends.
    Capsule,
}

impl MoverShape {
    /// The shape that an entity's `geomtype` is.
    #[expect(
        clippy::float_cmp_const,
        reason = "spec FTEBI-45.9: FTE compares the field with a whole number"
    )]
    pub(crate) fn of_entity(geomtype: f32) -> Self {
        const CAPSULE: f32 = 3.0;
        if geomtype == CAPSULE {
            Self::Capsule
        } else {
            Self::Box
        }
    }
}

/// Which face of an added brush a move met, as a program has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::fteqw) enum FaceNumber {
    Face(usize),
    /// The side of the brush's box, or any part of a patch.
    Other,
}

impl FaceNumber {
    pub(in crate::fteqw) fn number(self) -> i32 {
        match self {
            Self::Face(face) => i32::try_from(face.saturating_add(1)).unwrap_or(-1),
            Self::Other => -1,
        }
    }
}

/// The added brush that a move met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::fteqw) struct AddedHit {
    pub(in crate::fteqw) brush: BrushId,
    pub(in crate::fteqw) face: FaceNumber,
}

/// How far what moves reaches from its origin.
#[derive(Clone, Copy, Debug)]
pub(in crate::fteqw) enum Reach {
    Point,
    Box(Bounds),
    Capsule {
        up: Vec3,
        radius: f32,
        /// The middle of each round end, above and below the origin.
        top: f32,
        bottom: f32,
    },
}

impl Reach {
    pub(in crate::fteqw) fn new(movement: &Movement, axes: Option<&Axes>) -> Self {
        let size = movement.size;
        match movement.shape {
            MoverShape::Capsule => {
                let around = size.size();
                let radius = double_to_float(f64::from(around.x() + around.y()) / QUARTER);
                Self::Capsule {
                    up: axes.map_or(Vec3::new(0.0, 0.0, 1.0), |Axes([forward, left, up])| {
                        let height = |axis: &[f32; 3]| Vec3::from_array(*axis).z();
                        Vec3::new(height(forward), -height(left), height(up))
                    }),
                    radius,
                    top: size.maxs().z() - radius,
                    bottom: size.mins().z() + radius,
                }
            }
            MoverShape::Box if size.mins().is_zero() && size.maxs().is_zero() => Self::Point,
            MoverShape::Box => Self::Box(size),
        }
    }

    /// The plane's distance, moved out so that the origin of what moves is stopped by it.
    pub(in crate::fteqw) fn distance(self, plane: FacePlane) -> f64 {
        let FacePlane { normal, dist } = plane;
        let dist = f64::from(dist);
        match self {
            Self::Point => dist,
            Self::Box(size) => {
                let [x, y, z] = normal.get().map(|part| part < 0.0);
                let (mins, maxs) = (size.mins(), size.maxs());
                let nearest = Vec3::new(
                    if x { maxs.x() } else { mins.x() },
                    if y { maxs.y() } else { mins.y() },
                    if z { maxs.z() } else { mins.z() },
                );
                dist - f64::from(nearest.dot(normal))
            }
            Self::Capsule {
                up,
                radius,
                top,
                bottom,
            } => {
                let along = up.dot(normal);
                let end = if along < 0.0 { top } else { bottom };
                dist - (f64::from(along) * f64::from(end) - f64::from(radius))
            }
        }
    }
}

/// `hmtrace_t`: a move past the brushes, and what has stopped it so far.
struct Passage {
    start: Vec3,
    end: Vec3,
    reach: Reach,
    starts_inside: bool,
    /// How far the move gets, and how far it is to what stops it.
    near: f64,
    truth: f32,
    plane: TracePlane,
}

/// Where a move enters a brush and where it leaves it.
struct Stay {
    entered: f64,
    /// As `entered`, short of the plane by a little.
    near: f64,
    left: f64,
    plane: TracePlane,
    face: FaceNumber,
    starts_outside: bool,
}

/// Whether a move that only lies along a plane is all behind it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OnPlane {
    Behind,
    Crossing,
}

impl Stay {
    const fn new() -> Self {
        Self {
            entered: NOT_ENTERED,
            near: 0.0,
            left: NOT_LEFT,
            plane: TracePlane {
                normal: Vec3::ZERO,
                dist: 0.0,
            },
            face: FaceNumber::Other,
            starts_outside: false,
        }
    }

    /// The move against one plane; `None` when it never gets behind it.
    fn against(
        &mut self,
        line: (Vec3, Vec3),
        (normal, dist): (Vec3, f64),
        face: FaceNumber,
        on_plane: OnPlane,
    ) -> Option<()> {
        let first = f64::from(line.0.dot(normal)) - dist;
        let last = f64::from(line.1.dot(normal)) - dist;
        if first > 0.0 && last >= first {
            return None;
        }
        self.starts_outside |= first > 0.0;
        if (first < 0.0 || first <= 0.0 && on_plane == OnPlane::Behind) && last <= 0.0 {
            return Some(());
        }
        let fraction = first / (first - last);
        if first > last {
            if self.entered < fraction {
                self.entered = fraction;
                self.near = (first - DIST_EPSILON) / (first - last);
                self.plane = TracePlane {
                    normal,
                    dist: double_to_float(dist),
                };
                self.face = face;
            }
        } else if self.left > fraction {
            self.left = fraction;
        }
        Some(())
    }
}

/// The six directions of a box's sides: `brushes_t`'s `axialplanes` in its order.
const SIDES: [[f32; 3]; 6] = [
    [1.0, 0.0, 0.0],
    [0.0, 1.0, 0.0],
    [0.0, 0.0, 1.0],
    [-1.0, 0.0, 0.0],
    [0.0, -1.0, 0.0],
    [0.0, 0.0, -1.0],
];

/// How many of them look up an axis.
const UPWARD: usize = 3;

impl Brush {
    /// The sides of its box, which stop a box at a sharp edge; none when the brush has them all.
    fn sides(&self, faces: &[Face]) -> Vec<FacePlane> {
        let has = |side: &[f32; 3]| {
            // FTE looks at the first part of the normal that is a whole 1.
            faces.iter().any(|face| {
                let normal = face.plane.normal.get();
                let first = SIDES.iter().find(|other| {
                    normal
                        .iter()
                        .zip(*other)
                        .any(|(part, one)| *one != 0.0 && part.total_cmp(one).is_eq())
                });
                first == Some(side)
            })
        };
        if SIDES.iter().all(has) {
            return Vec::new();
        }
        SIDES.map(|side| self.side(Vec3::from_array(side))).to_vec()
    }

    fn side(&self, normal: Vec3) -> FacePlane {
        let [x, y, z] = normal.get();
        let dist = if x + y + z > 0.0 {
            self.bounds.maxs().dot(normal)
        } else {
            self.bounds.mins().dot(normal)
        };
        FacePlane { normal, dist }
    }
}

impl Passage {
    /// `Heightmap_Trace_Brush`: the move against the planes of one convex thing.
    fn past(&mut self, planes: &[FacePlane], sides: &[FacePlane]) -> Option<FaceNumber> {
        let line = (self.start, self.end);
        let mut stay = Stay::new();
        for (number, &plane) in planes.iter().enumerate() {
            let dist = self.reach.distance(plane);
            let face = FaceNumber::Face(number);
            stay.against(line, (plane.normal, dist), face, OnPlane::Crossing)?;
        }
        if !matches!(self.reach, Reach::Point) {
            for &side in sides {
                let dist = self.side_distance(side);
                let on_plane = OnPlane::Behind;
                stay.against(line, (side.normal, dist), FaceNumber::Other, on_plane)?;
            }
        }
        if !stay.starts_outside {
            self.starts_inside = true;
            return None;
        }
        let is_met = stay.entered > NOT_ENTERED && stay.entered < stay.left;
        if !is_met || stay.entered >= f64::from(self.truth) {
            return None;
        }
        self.near = stay.near.max(0.0);
        self.truth = double_to_float(stay.entered);
        self.plane = stay.plane;
        Some(stay.face)
    }

    /// As [`Reach::distance`]: for the sides that look along an axis FTE takes a box's width off
    /// in floats.
    fn side_distance(&self, side: FacePlane) -> f64 {
        let [x, y, z] = side.normal.get();
        match self.reach {
            Reach::Box(size) if x + y + z > 0.0 => {
                f64::from(side.dist - size.mins().dot(side.normal))
            }
            reach => reach.distance(side),
        }
    }

    /// `Heightmap_Trace_Patch`: the move against the box of each square of a patch.
    fn past_patch(&mut self, patch: &super::Patch) -> Option<FaceNumber> {
        let mut met = None;
        for corners in patch.mesh.as_ref().unwrap_or(&patch.points).squares() {
            let Some(bounds) = Bounds::around(&corners) else {
                continue;
            };
            let (upward, downward) = SIDES.split_at(UPWARD);
            let planes = downward
                .iter()
                .chain(upward)
                .map(|&side| {
                    let normal = Vec3::from_array(side);
                    let [x, y, z] = side;
                    let edge = if x + y + z > 0.0 {
                        bounds.maxs()
                    } else {
                        bounds.mins()
                    };
                    FacePlane {
                        normal,
                        dist: edge.dot(normal) + PATCH_SKIN,
                    }
                })
                .collect::<Vec<_>>();
            if self.past(&planes, &[]).is_some() {
                met = Some(FaceNumber::Other);
            }
        }
        met
    }
}

impl AddedBrushes {
    /// `Heightmap_Trace`: a move, told from the model, against these brushes alone; `None` when
    /// they do not stop it.
    pub(in crate::fteqw) fn clip(
        &self,
        movement: &Movement,
        axes: Option<&Axes>,
    ) -> Option<Impact> {
        let (start, end) = (movement.start, movement.end);
        let mut passage = Passage {
            start,
            end,
            reach: Reach::new(movement, axes),
            starts_inside: false,
            near: 1.0,
            truth: 1.0,
            plane: TracePlane {
                normal: Vec3::ZERO,
                dist: 0.0,
            },
        };
        let line = Bounds::between(start, end);
        let swept = Bounds::new(
            line.mins() + movement.size.mins(),
            line.maxs() + movement.size.maxs(),
        )
        .grown(Vec3::splat(1.0));
        let mut hit = None;
        for brush in &self.list {
            if !brush.contents.meets(movement.stops) || !swept.touches(brush.bounds) {
                continue;
            }
            let face = match &brush.form {
                Form::Faces(faces) => {
                    let planes: Vec<FacePlane> = faces.iter().map(|face| face.plane).collect();
                    passage.past(&planes, &brush.sides(faces))
                }
                Form::Patch(patch) => passage.past_patch(patch),
            };
            if let Some(face) = face {
                hit = Some(AddedHit {
                    brush: brush.id,
                    face,
                });
            }
        }
        let added = hit?;
        let way = DVec3::from(end - start);
        let trace = Trace {
            allsolid: passage.starts_inside,
            startsolid: passage.starts_inside,
            fraction: double_to_float(passage.near),
            endpos: DVec3::from(start).scaled_add(passage.near, way).to_f32(),
            plane: passage.plane,
            ..Trace::new(end)
        };
        Some(Impact {
            trace,
            contents: Contents::EMPTY,
            struck: Struck::Added(added),
            sent: None,
        })
    }
}
