// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (c) 2004-2025 FTE's team and its contributors
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/common/mathlib.c, PerpendicularVector, VVPerpendicularVector, VectorVectors, VectorAngles, AngleVectorsMesh, R_ConcatRotations
// Ported from fte-team/fteqw@f937b9d88f71fc4429db5fe56c6a98d922711b2e: engine/server/sv_move.c, World_GetEntGravityAxis, World_changeyaw

//! FTE's vectors, angles and axes (FTEBI-5).

use core::f64::consts::{FRAC_PI_2, PI};

use qc_vm::convert::double_to_float;

use crate::math::{anglemod, makevectors, normalize};

/// Half a turn, in degrees.
const HALF_TURN: f32 = 180.0;
/// A turn, in degrees.
const TURN: f32 = 360.0;

/// A vector of the program's.
pub type Vector = [f32; 3];

/// The dot product.
#[must_use]
pub fn dot(a: Vector, b: Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `CrossProduct`.
#[must_use]
pub fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `VectorNegate`.
#[must_use]
pub fn negate(v: Vector) -> Vector {
    v.map(|part| -part)
}

/// Three directions at right angles: forward, left and up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axes(pub [Vector; 3]);

impl Axes {
    /// The world's own.
    pub const WORLD: Self = Self([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);

    /// `World_GetEntGravityAxis`: the axes of an entity that falls towards `gravity`; `None` for
    /// one that falls as the world does, which has no `gravitydir`.
    #[must_use]
    pub fn under_gravity(gravity: Vector) -> Option<Self> {
        if gravity.iter().all(|part| *part == 0.0) {
            return None;
        }
        let up = normalize(negate(gravity));
        let forward = normalize(perpendicular(up));
        let left = normalize(cross(up, forward));
        Some(Self([forward, left, up]))
    }

    /// The axes a thing with these mesh angles has, `AngleVectorsMesh` with its right turned to
    /// its left.
    #[must_use]
    pub fn of_mesh_angles(angles: Vector) -> Self {
        Self::of_angles([-angles[0], angles[1], angles[2]])
    }

    /// The axes of a view with these angles.
    #[must_use]
    pub fn of_angles(angles: Vector) -> Self {
        let (forward, right, up) = makevectors(angles);
        Self([forward, negate(right), up])
    }

    /// `R_ConcatRotations (self, other)`: these axes as directions of `other`.
    #[must_use]
    pub fn within(self, other: Self) -> Self {
        let Self([x, y, z]) = other;
        Self(self.0.map(|axis| {
            core::array::from_fn(|part| {
                let of = |v: Vector| v.get(part).copied().unwrap_or(0.0);
                axis[0] * of(x) + axis[1] * of(y) + axis[2] * of(z)
            })
        }))
    }

    /// These axes as seen from `other`'s, the opposite of [`Self::within`].
    #[must_use]
    pub fn seen_from(self, other: Self) -> Self {
        Self(self.0.map(|axis| other.0.map(|of| dot(axis, of))))
    }

    /// The mesh angles of the axes.
    #[must_use]
    pub fn mesh_angles(self) -> Vector {
        vector_angles(self.0[0], Some(self.0[2]))
    }

    /// `World_changeyaw` for an entity that falls along these axes: its new angles, and its new yaw
    /// as it stands.
    #[must_use]
    pub fn change_yaw(self, angles: Vector, ideal: f32, speed: f32) -> (Vector, f32) {
        let seen = Self::of_mesh_angles(angles).seen_from(self).mesh_angles();
        let mut turned = ideal - anglemod(seen[1]);
        if turned > HALF_TURN {
            turned -= TURN;
        } else if turned < -HALF_TURN {
            turned += TURN;
        }
        let turned = if turned > 0.0 {
            if turned > speed { speed } else { turned }
        } else if turned < -speed {
            -speed
        } else {
            turned
        };
        let yaw = anglemod(seen[1] + turned);
        let turned = Self::of_angles([0.0, yaw, 0.0]).within(self);
        (turned.mesh_angles().map(anglemod), yaw)
    }
}

/// `PerpendicularVector`: the axis the vector goes least along, made perpendicular to it.
#[must_use]
pub fn perpendicular(v: Vector) -> Vector {
    let mut least = 1.0_f32;
    let mut axis = Axes::WORLD.0[0];
    for (part, along) in v.into_iter().zip(Axes::WORLD.0) {
        if part.abs() < least {
            axis = along;
            least = part.abs();
        }
    }
    // `ProjectPointOnPlane`, and the length made 1.
    let inverse = 1.0 / dot(v, v);
    let distance = dot(v, axis) * inverse;
    let on_plane = core::array::from_fn(|n| {
        let of = |v: Vector| v.get(n).copied().unwrap_or(0.0);
        of(axis) - distance * (of(v) * inverse)
    });
    normalize(on_plane)
}

/// `VectorVectors`: the right and up of something that faces `forward` (FTEBI-5.4).
#[must_use]
pub fn vector_vectors(forward: Vector) -> (Vector, Vector) {
    let right = if forward[0] == 0.0 && forward[1] == 0.0 {
        [0.0, if forward[2] == 0.0 { 0.0 } else { -1.0 }, 0.0]
    } else {
        normalize([forward[1], -forward[0], 0.0])
    };
    (right, cross(right, forward))
}

/// `VectorAngles` with `meshpitch`: the mesh angles of something that faces `forward`, its top
/// towards `up` (FTEBI-5.3).
#[must_use]
pub fn vector_angles(forward: Vector, up: Option<Vector>) -> Vector {
    // `r_meshpitch` is -1 and `r_meshroll` 1.
    let [pitch, yaw, roll] = direction_angles(forward, up);
    [-pitch, yaw, roll].map(whole_turn)
}

/// `VectorAngles` without `meshpitch`: the angles of a view that faces `forward`, its top towards
/// `up`.
#[must_use]
pub fn view_angles(forward: Vector, up: Option<Vector>) -> Vector {
    direction_angles(forward, up).map(whole_turn)
}

/// A negative angle as the one a turn above it.
fn whole_turn(angle: f32) -> f32 {
    if angle < 0.0 { angle + TURN } else { angle }
}

/// The angles of a view that faces `forward`, each within half a turn of 0.
fn direction_angles(forward: Vector, up: Option<Vector>) -> Vector {
    let atan2 = |y: f32, x: f32| double_to_float(f64::from(y).atan2(f64::from(x)));
    let (pitch, yaw, roll);
    if forward[0] == 0.0 && forward[1] == 0.0 {
        let quarter = double_to_float(FRAC_PI_2);
        roll = 0.0;
        if forward[2] > 0.0 {
            pitch = -quarter;
            yaw = up.map_or(0.0, |up| atan2(-up[1], -up[0]));
        } else {
            pitch = quarter;
            yaw = up.map_or(0.0, |up| atan2(up[1], up[0]));
        }
    } else {
        yaw = atan2(forward[1], forward[0]);
        let level = f64::from(forward[0] * forward[0] + forward[1] * forward[1]).sqrt();
        pitch = double_to_float(-f64::from(forward[2]).atan2(level));
        roll = up.map_or(0.0, |up| {
            let parts = |angle: f32| {
                let angle = f64::from(angle);
                (double_to_float(angle.sin()), double_to_float(angle.cos()))
            };
            let ((sp, cp), (sy, cy)) = (parts(pitch), parts(yaw));
            -atan2(dot(up, [-sy, cy, 0.0]), dot(up, [sp * cy, sp * sy, cp]))
        });
    }
    let degrees = |angle: f32| double_to_float(f64::from(angle) * (f64::from(HALF_TURN) / PI));
    [pitch, yaw, roll].map(degrees)
}

/// How far `angle` turns towards `ideal` at `speed`, from `World_changeyaw` and `PF_changepitch`.
#[must_use]
pub fn turn(angle: f32, ideal: f32, speed: f32) -> f32 {
    let mut turned = ideal - angle;
    if ideal > angle {
        if turned >= HALF_TURN {
            turned -= TURN;
        }
    } else if turned <= -HALF_TURN {
        turned += TURN;
    }
    if turned > 0.0 {
        if turned > speed { speed } else { turned }
    } else if turned < -speed {
        -speed
    } else {
        turned
    }
}
