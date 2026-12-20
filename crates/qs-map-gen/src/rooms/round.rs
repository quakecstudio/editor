// SPDX-License-Identifier: GPL-3.0-or-later

//! Round things built from `qs-map`'s curves whose every corner is on the grid (MAP-10.9): a
//! stair tower's ring wall, steps and pillar, and round columns. Each is a solid standing in a
//! space already taken out of the rock, never a space itself, so its faces at other angles
//! than half a right angle make no corner off the grid where the rock is cut (MAP-3.3).

use qs_map::shapes::{CurveSides, Shape, ShapeError, Wall};
use qs_map::{Brush, BrushError, Surface};
use qs_units::{DBounds, DVec3};

use crate::layout::{SEGMENT_DEGREES, TOWER_SEGMENTS};

/// The degrees in a whole turn.
const FULL_TURN: f64 = 360.0;

/// A round thing about `middle`, `radius` out, its corners on a grid of `grid`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Round {
    /// Its middle.
    pub(super) middle: [f64; 2],
    /// How far out it reaches.
    pub(super) radius: f64,
    /// The grid its corners are on.
    pub(super) grid: f64,
}

impl Round {
    /// The solid of `sides` sides between the heights `z`, painted with `surface`.
    ///
    /// # Errors
    ///
    /// The [`BrushError`] of a brush that could not be made.
    pub(super) fn solid(
        &self,
        sides: CurveSides,
        z: [f64; 2],
        surface: &Surface,
    ) -> Result<Brush, BrushError> {
        let shape = Shape::Curve {
            sides,
            grid: self.grid,
            wall: Wall::Solid,
        };
        let corners = self.corners(z);
        Self::shaped(&shape, corners.mins(), corners.maxs(), surface)?
            .into_iter()
            .next()
            .ok_or(BrushError::Degenerate)
    }

    /// The ring of [`TOWER_SEGMENTS`] segments from `thickness` in from its edge out to its
    /// edge, between the heights `z`, painted with `surface`: each with its number, segment `i`
    /// from `i` times [`SEGMENT_DEGREES`] anticlockwise from +x to the next.
    ///
    /// # Errors
    ///
    /// The [`BrushError`] of a brush that could not be made.
    pub(super) fn ring(
        &self,
        thickness: f64,
        z: [f64; 2],
        surface: &Surface,
    ) -> Result<Vec<(usize, Brush)>, BrushError> {
        let shape = Shape::Curve {
            sides: CurveSides::TwentyFour,
            grid: self.grid,
            wall: Wall::Hollow { thickness },
        };
        let corners = self.corners(z);
        let mut segments = Vec::new();
        for brush in Self::shaped(&shape, corners.mins(), corners.maxs(), surface)? {
            segments.push((self.segment_of(&brush), brush));
        }
        Ok(segments)
    }

    /// The box the curve fills, between the heights `z`.
    fn corners(&self, [z0, z1]: [f64; 2]) -> DBounds {
        let [x, y] = self.middle;
        let r = self.radius;
        DBounds::new(DVec3::new(x - r, y - r, z0), DVec3::new(x + r, y + r, z1))
    }

    /// The number of the segment `brush` is: the one its corners' middle is in.
    fn segment_of(&self, brush: &Brush) -> usize {
        let corners = brush.vertices();
        let [x, y] = self.middle;
        let (mut sx, mut sy) = (0.0, 0.0);
        for [cx, cy, _] in corners.iter().map(|at| at.get()) {
            sx += cx - x;
            sy += cy - y;
        }
        let degrees = sy.atan2(sx).to_degrees().rem_euclid(FULL_TURN);
        let mut segment = 0;
        let mut from = SEGMENT_DEGREES;
        while from <= degrees && segment < TOWER_SEGMENTS {
            from += SEGMENT_DEGREES;
            segment = segment.saturating_add(1);
        }
        segment
    }

    /// The brushes of `shape` in the box from `a` to `b`. Its settings are this module's, in
    /// range, so the one error it gives is a brush's.
    fn shaped(
        shape: &Shape,
        a: DVec3,
        b: DVec3,
        surface: &Surface,
    ) -> Result<Vec<Brush>, BrushError> {
        shape.brushes(a, b, surface).map_err(|error| match error {
            ShapeError::Brush(error) => error,
            ShapeError::Size
            | ShapeError::Sides(_)
            | ShapeError::Thickness(_)
            | ShapeError::Arc { .. }
            | ShapeError::CurveSides(_)
            | ShapeError::Rings(_)
            | ShapeError::Subdivisions(_)
            | ShapeError::Faces(_)
            | ShapeError::Points(_)
            | ShapeError::Step
            | ShapeError::Grid(_) => BrushError::Degenerate,
        })
    }
}
