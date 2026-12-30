// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/gl_q2bsp.c, Patch_FlatnessTest, Patch_GetFlatness, Patch_Evaluate_QuadricBezier, Patch_EvaluateStride, PatchInfo_Evaluate

//! Curved patches: a grid of points, each three by three of which pull a surface into a curve
//! (FTEBI-45.8).

use qc_vm::convert::{float_to_int, int_to_float};
use qs_units::{Bounds, Vec3};

/// The numbers of a point: its place, its colour with its alpha, and its place in the texture.
pub(super) const POINT_NUMBERS: usize = 9;
/// Where the colour and the place in the texture start.
pub(super) const COLOR: usize = 3;
pub(super) const IN_TEXTURE: usize = 7;
/// What a corner has that no curve gives a place.
const UNSET: f32 = -1.0;
/// `r_subdivisions` may be from 1 to this.
const COARSEST: i32 = 15;
/// The most times that a curve is halved: a side of a mesh has fewer corners than 65,536.
const MOST_HALVINGS: u32 = 16;
/// The most corners that ours works out for a patch.
const MOST_CORNERS: usize = 1 << 20;
/// The points along a side of one curve, and the points that each adds.
const CURVE: usize = 3;
const CURVE_STEP: usize = 2;

/// `qcpatchvert_t`: a point of a patch, or a corner of its mesh.
pub(super) type PatchPoint = [f32; POINT_NUMBERS];

/// Points in rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Grid {
    pub(super) width: u16,
    pub(super) height: u16,
    pub(super) points: Vec<PatchPoint>,
}

/// How finely a curve is cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Pieces(pub(super) [i16; 2]);

/// `patchdata_s`: a curved patch.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Patch {
    pub(super) texture: Vec<u8>,
    pub(super) points: Grid,
    pub(super) pieces: Pieces,
    /// The mesh of its curves; `None` when it is flat between its points.
    pub(super) mesh: Option<Grid>,
}

/// The place of a point.
pub(super) fn place_of(point: &PatchPoint) -> Vec3 {
    let &[x, y, z, ..] = point;
    Vec3::new(x, y, z)
}

/// `Patch_FlatnessTest`: how many times a curve is halved before its middle is within the root
/// of `limit` of a straight line.
fn halvings(limit: f32, [from, middle, to]: [Vec3; CURVE], left: u32) -> u32 {
    let (along, length) = (to - from).normalize();
    if length == 0.0 || left == 0 {
        return 0;
    }
    let off = middle - from;
    let off = off.scaled_add(-off.dot(along), along);
    if off.dot(off) < limit {
        return 0;
    }
    let average = |a: Vec3, b: Vec3| (a + b) * crate::HALF;
    let (first, last) = (average(middle, from), average(to, middle));
    let centre = average(first, last);
    let left = left.saturating_sub(1);
    let deeper =
        halvings(limit, [from, first, centre], left).max(halvings(limit, [centre, last, to], left));
    deeper.saturating_add(1)
}

/// `Patch_Evaluate_QuadricBezier`: the point of a curve at `t`, from 0 to 1.
fn on_curve(t: f32, [from, middle, to]: [&PatchPoint; CURVE]) -> PatchPoint {
    const DOUBLE: f32 = 2.0;
    let square = t * t;
    let twice = DOUBLE * t;
    let first = 1.0 - twice + square;
    let second = twice - DOUBLE * square;
    core::array::from_fn(|n| {
        let part = |point: &PatchPoint| point.get(n).copied().unwrap_or(0.0);
        part(from) * first + part(middle) * second + part(to) * square
    })
}

impl Grid {
    fn at(&self, column: usize, row: usize) -> PatchPoint {
        // A patch whose sides are even has a curve that goes on past its points.
        let place = row
            .saturating_mul(usize::from(self.width))
            .saturating_add(column);
        self.points
            .get(place)
            .copied()
            .unwrap_or([0.0; POINT_NUMBERS])
    }

    /// `Patch_GetFlatness`: how many times the curves of each side are halved.
    fn halvings(&self, coarseness: i32) -> [u32; 2] {
        let limit = int_to_float(coarseness) * int_to_float(coarseness);
        let mut most = [0, 0];
        let ends = |side: u16| (0..usize::from(side).saturating_sub(1)).step_by(CURVE_STEP);
        for row in ends(self.height) {
            for column in ends(self.width) {
                for line in 0..CURVE {
                    let [across, down] =
                        [[0, 1, 2].map(|n| (n, line)), [0, 1, 2].map(|n| (line, n))].map(|curve| {
                            let curve = curve.map(|(x, y): (usize, usize)| {
                                place_of(&self.at(column.saturating_add(x), row.saturating_add(y)))
                            });
                            halvings(limit, curve, MOST_HALVINGS)
                        });
                    let [widest, highest] = &mut most;
                    *widest = across.max(*widest);
                    *highest = down.max(*highest);
                }
            }
        }
        most
    }

    /// `PatchInfo_Evaluate`: the mesh of the curves of these points, cut into `pieces`, or as
    /// finely as `coarseness` asks when they are below 0. `None` when it has too many corners.
    pub(super) fn mesh(&self, pieces: Pieces, coarseness: f32) -> Option<Self> {
        let Pieces([across, down]) = pieces;
        let steps = match (usize::try_from(across), usize::try_from(down)) {
            (Ok(across), Ok(down)) => [across, down],
            _ => self
                .halvings(float_to_int(coarseness).clamp(1, COARSEST))
                .map(|count| 1 << count),
        };
        if steps.contains(&0) {
            return Some(self.clone());
        }
        let [width, height] =
            [(self.width, steps[0]), (self.height, steps[1])].map(|(side, steps)| {
                let curves = usize::from(side).div_euclid(CURVE_STEP);
                curves.checked_mul(steps)?.checked_add(1)
            });
        let (width, height) = (width?, height?);
        let count = width
            .checked_mul(height)
            .filter(|count| *count <= MOST_CORNERS)?;
        let mut mesh = Self {
            width: u16::try_from(width).ok()?,
            height: u16::try_from(height).ok()?,
            points: vec![[UNSET; POINT_NUMBERS]; count],
        };
        self.fill(&mut mesh, steps);
        Some(mesh)
    }

    /// `Patch_EvaluateStride`: puts the corners of each curve in `mesh`.
    fn fill(&self, mesh: &mut Self, [across, down]: [usize; 2]) {
        let curves = |side: u16| usize::from(side).div_euclid(CURVE_STEP);
        let step = |steps: usize| 1.0 / int_to_float(i32::try_from(steps).unwrap_or(i32::MAX));
        // The last curve has the last corner too.
        let count = |curve: usize, side: u16, steps: usize| {
            steps.saturating_add(usize::from(curve.saturating_add(1) == curves(side)))
        };
        let width = usize::from(mesh.width);
        for v in 0..curves(self.height) {
            for u in 0..curves(self.width) {
                let first = |curve: usize| curve.saturating_mul(CURVE_STEP);
                let columns: [[PatchPoint; CURVE]; CURVE] = core::array::from_fn(|column| {
                    core::array::from_fn(|row| {
                        self.at(
                            first(u).saturating_add(column),
                            first(v).saturating_add(row),
                        )
                    })
                });
                let mut t = 0.0;
                for y in 0..count(v, self.height, down) {
                    let line = columns
                        .each_ref()
                        .map(|column| on_curve(t, column.each_ref()));
                    let mut s = 0.0;
                    let row = v.saturating_mul(down).saturating_add(y);
                    let start = row
                        .saturating_mul(width)
                        .saturating_add(u.saturating_mul(across));
                    for x in 0..count(u, self.width, across) {
                        if let Some(corner) = mesh.points.get_mut(start.saturating_add(x)) {
                            *corner = on_curve(s, line.each_ref());
                        }
                        s += step(across);
                    }
                    t += step(down);
                }
            }
        }
    }

    /// The mesh of a patch of these points: `None` when it is flat between them.
    pub(super) fn curves(&self, pieces: Pieces, coarseness: f32) -> Option<Self> {
        if pieces == Pieces([0; 2]) {
            return None;
        }
        self.mesh(pieces, coarseness)
    }

    /// The box around the points.
    pub(super) fn bounds(&self) -> Option<Bounds> {
        let places: Vec<Vec3> = self.points.iter().map(place_of).collect();
        Bounds::around(&places)
    }

    /// The squares of the grid, by three of their corners.
    pub(super) fn squares(&self) -> impl Iterator<Item = [Vec3; CURVE]> {
        let last = |side: u16| usize::from(side).saturating_sub(1);
        (0..last(self.height)).flat_map(move |row| {
            (0..last(self.width)).map(move |column| {
                [(0, 0), (1, 0), (0, 1)].map(|(x, y): (usize, usize)| {
                    place_of(&self.at(column.saturating_add(x), row.saturating_add(y)))
                })
            })
        })
    }
}
