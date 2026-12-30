// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/mathlib.c, Matrix4_Multiply, Matrix4x4_CM_Transform4, Matrix4x4_CM_ModelViewMatrix, Matrix4x4_CM_Projection2, Matrix4x4_CM_Orthographic, Matrix4_Invert

//! The matrices that take a point of the map to a point of the screen, and back (CSM-17.9).

use core::f64::consts::PI;

use qc_vm::convert::double_to_float;
use qs_units::Vec3;

/// Rows and columns of a [`Matrix`].
const SIZE: usize = 4;
/// `360.0 / M_PI`: from half an angle in radians to a whole one in degrees.
pub(super) const HALF_ANGLE: f64 = 360.0 / PI;
const RADIANS: f64 = PI / 180.0;

/// Four rows of four numbers. FTEQW has them by columns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Matrix([[f32; SIZE]; SIZE]);

/// What an orthographic view shows: `size` units, from `nearest` to `farthest`.
pub(super) struct Slab {
    pub(super) size: [f32; 2],
    pub(super) nearest: f32,
    pub(super) farthest: f32,
}

/// `tan(fov * M_PI / 360.0)`: half of what an angle of view shows at a distance of 1.
pub(super) fn half_width(fov: f32) -> f64 {
    (f64::from(fov) / HALF_ANGLE).tan()
}

impl Matrix {
    /// `Matrix4x4_CM_ModelViewMatrix`: from the map to an eye at `origin` that looks along
    /// `angles`.
    pub(super) fn view(angles: [f32; 3], origin: Vec3) -> Self {
        let [(sp, cp), (sy, cy), (sr, cr)] = angles.map(|angle| {
            let (sin, cos) = (-f64::from(angle) * RADIANS).sin_cos();
            (double_to_float(sin), double_to_float(cos))
        });
        let rows = [
            [-sr * sp * cy - cr * sy, sr * sp * sy - cr * cy, sr * cp],
            [-cr * sp * cy + sr * sy, cr * sp * sy + sr * cy, cr * cp],
            [-cp * cy, cp * sy, -sp],
        ];
        let [x, y, z] = rows.map(|row| {
            let [a, b, c] = row;
            [a, b, c, -Vec3::from(row).dot(origin)]
        });
        Self([x, y, z, [0.0, 0.0, 0.0, 1.0]])
    }

    /// `Matrix4x4_CM_Projection2`: a view of `fov` degrees each way, without an end.
    pub(super) fn perspective(fov: [f32; 2], nearest: f32) -> Self {
        let [x, y] = fov.map(|fov| {
            let most = double_to_float(f64::from(nearest) * half_width(fov));
            (2.0 * nearest) / (most + most)
        });
        Self([
            [x, 0.0, 0.0, 0.0],
            [0.0, y, 0.0, 0.0],
            [0.0, 0.0, -1.0, -2.0 * nearest],
            [0.0, 0.0, -1.0, 0.0],
        ])
    }

    /// `Matrix4x4_CM_Orthographic`, about the middle of the view.
    pub(super) fn orthographic(slab: &Slab) -> Self {
        let [x, y] = slab.size.map(|size| 2.0 / size);
        let depth = slab.farthest - slab.nearest;
        Self([
            [x, 0.0, 0.0, 0.0],
            [0.0, y, 0.0, 0.0],
            [
                0.0,
                0.0,
                -2.0 / depth,
                -(slab.farthest + slab.nearest) / depth,
            ],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    /// `Matrix4_Multiply`: `inner`, and then this one.
    pub(super) fn times(&self, inner: &Self) -> Self {
        let Self([a, b, c, d]) = inner;
        Self(self.0.map(|[x, y, z, w]| {
            core::array::from_fn(|at| {
                let of = |row: &[f32; SIZE]| row.get(at).copied().unwrap_or(0.0);
                x * of(a) + y * of(b) + z * of(c) + w * of(d)
            })
        }))
    }

    /// `Matrix4x4_CM_Transform4`.
    pub(super) fn transform(&self, [x, y, z, w]: [f32; SIZE]) -> [f32; SIZE] {
        self.0.map(|[a, b, c, d]| a * x + b * y + c * z + d * w)
    }

    /// `Matrix4_Invert`: the matrix that takes back what this one does, `None` when none does.
    pub(super) fn inverse(&self) -> Option<Self> {
        let unit = |row: usize| core::array::from_fn(|at| if at == row { 1.0 } else { 0.0 });
        // Each row of this matrix, beside the same row of the one that changes nothing.
        let mut rows: Vec<([f32; SIZE], [f32; SIZE])> = self
            .0
            .into_iter()
            .enumerate()
            .map(|(at, row)| (row, unit(at)))
            .collect();
        for column in 0..SIZE {
            let entry = |row: &([f32; SIZE], [f32; SIZE])| row.0.get(column).copied();
            let left = rows.get(column..)?.iter().filter_map(entry).map(f32::abs);
            let (below, _) = left
                .enumerate()
                .max_by(|(_, one), (_, other)| one.total_cmp(other))?;
            rows.swap(column, column.saturating_add(below));
            let (pivot, pivot_unit) = *rows.get(column)?;
            let first = *pivot.get(column)?;
            if first == 0.0 {
                return None;
            }
            for (at, (row, unit)) in rows.iter_mut().enumerate() {
                if at == column {
                    continue;
                }
                let share = row.get(column)? / first;
                for (part, pivots) in row.iter_mut().zip(pivot) {
                    *part -= share * pivots;
                }
                for (part, pivots) in unit.iter_mut().zip(pivot_unit) {
                    *part -= share * pivots;
                }
            }
        }
        let mut inverse = [[0.0; SIZE]; SIZE];
        for (at, (done, (row, unit))) in inverse.iter_mut().zip(rows).enumerate() {
            let scale = row.get(at)?;
            *done = unit.map(|part| part / scale);
        }
        Some(Self(inverse))
    }
}

#[cfg(test)]
mod tests {
    use qs_units::Vec3;

    use super::{Matrix, Slab};

    fn is_near(found: [f32; 4], expected: [f32; 4]) -> bool {
        let mut pairs = found.into_iter().zip(expected);
        pairs.all(|(found, expected)| (found - expected).abs() < 0.001)
    }

    // spec CSM-17.9: what an eye sees is before it at -z, to its right at x and above it at y
    #[test]
    fn an_eye_sees_what_is_before_it() {
        let origin = Vec3::new(10.0, 20.0, 30.0);
        // To the north, along y, with east to the right.
        let view = Matrix::view([0.0, 90.0, 0.0], origin);
        assert!(is_near(
            view.transform([15.0, 120.0, 37.0, 1.0]),
            [5.0, 7.0, -100.0, 1.0]
        ));
        // Down, with the north above.
        let down = Matrix::view([90.0, 90.0, 0.0], origin);
        assert!(is_near(
            down.transform([10.0, 27.0, 0.0, 1.0]),
            [0.0, 7.0, -30.0, 1.0]
        ));
        // Rolled to the right, so that what is above is to the left.
        let rolled = Matrix::view([0.0, 0.0, 90.0], Vec3::ZERO);
        assert!(is_near(
            rolled.transform([8.0, 0.0, 2.0, 1.0]),
            [-2.0, 0.0, -8.0, 1.0]
        ));
    }

    // spec CSM-17.9: the way back from the screen is the way there taken back
    #[test]
    fn an_inverse_takes_a_matrix_back() {
        let view = Matrix::view([20.0, 130.0, -5.0], Vec3::new(4.0, -3.0, 2.0));
        let slab = Slab {
            size: [64.0, 32.0],
            nearest: 4.0,
            farthest: 1000.0,
        };
        let point = [11.0, -7.0, 23.0, 1.0];
        for lens in [
            Matrix::perspective([90.0, 70.0], 4.0),
            Matrix::orthographic(&slab),
        ] {
            let seen = lens.times(&view);
            let back = seen
                .inverse()
                .map(|back| back.transform(seen.transform(point)));
            assert!(back.is_some_and(|back| is_near(back, point)), "{back:?}");
        }
    }

    // spec CSM-17.9: a view without any width cannot be taken back
    #[test]
    fn a_flat_matrix_has_no_inverse() {
        let slab = Slab {
            size: [f32::INFINITY, 1.0],
            nearest: 0.0,
            farthest: 1.0,
        };
        assert_eq!(Matrix::orthographic(&slab).inverse(), None);
    }
}
