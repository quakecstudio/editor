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
pub(crate) type Vector = [f32; 3];

/// The dot product.
#[must_use]
pub(crate) fn dot(a: Vector, b: Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `CrossProduct`.
#[must_use]
pub(crate) fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `VectorNegate`.
#[must_use]
pub(crate) fn negate(v: Vector) -> Vector {
    v.map(|part| -part)
}

/// `r_meshpitch` and `r_meshroll`: which way a model's pitch and roll go, each 1 or -1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshSigns {
    pitch: f32,
    roll: f32,
}

impl MeshSigns {
    /// As FTEQW starts for every game but Hexen II, which sets `r_meshroll` to -1.
    pub(crate) const QUAKE: Self = Self {
        pitch: -1.0,
        roll: 1.0,
    };

    /// The signs that the settings' values ask for, `r_meshpitch_callback`. A setting that there is
    /// none of is as in [`Self::QUAKE`].
    pub fn from_settings(pitch: Option<f32>, roll: Option<f32>) -> Self {
        let sign = |value: f32| if value <= 0.0 { -1.0 } else { 1.0 };
        Self {
            pitch: pitch.map_or(Self::QUAKE.pitch, sign),
            roll: roll.map_or(Self::QUAKE.roll, sign),
        }
    }

    /// Which way a pitch goes, 1 or -1.
    #[must_use]
    pub const fn pitch(self) -> f32 {
        self.pitch
    }
}

/// Three directions at right angles: forward, left and up (FTEBI-5).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Axes(pub(crate) [Vector; 3]);

impl Axes {
    /// The world's own.
    pub const WORLD: Self = Self([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);

    /// `World_GetEntGravityAxis`: the axes of an entity that falls towards `gravity`; `None` for
    /// one that falls as the world does, which has no `gravitydir`.
    #[must_use]
    pub fn under_gravity(gravity: [f32; 3]) -> Option<Self> {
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
    pub fn of_mesh_angles(angles: [f32; 3], signs: MeshSigns) -> Self {
        let [pitch, yaw, roll] = angles;
        Self::of_angles([pitch * signs.pitch, yaw, roll * signs.roll])
    }

    /// The axes of a view with these angles.
    #[must_use]
    pub fn of_angles(angles: [f32; 3]) -> Self {
        let (forward, right, up) = makevectors(angles);
        Self([forward, negate(right), up])
    }

    /// The axes that go forward, left and up this way.
    #[must_use]
    pub const fn of_directions(directions: [[f32; 3]; 3]) -> Self {
        Self(directions)
    }

    /// The directions themselves: forward, left and up.
    #[must_use]
    pub const fn directions(self) -> [[f32; 3]; 3] {
        self.0
    }

    /// `v` of the world, told along the axes.
    #[must_use]
    pub fn seen(self, v: [f32; 3]) -> [f32; 3] {
        self.0.map(|axis| dot(v, axis))
    }

    /// `v`, told along the axes, in the world: by the axes that `Matrix3x3_RM_Invert_Simple` makes.
    /// The axes are not quite 1 long, which is made good by the length of the first.
    #[must_use]
    pub fn unseen(self, v: [f32; 3]) -> [f32; 3] {
        let Self([forward, left, up]) = self;
        let scale = 1.0 / f64::from(dot(forward, forward));
        let scaled = |part: f32| double_to_float(f64::from(part) * scale);
        [
            [forward[0], left[0], up[0]],
            [forward[1], left[1], up[1]],
            [forward[2], left[2], up[2]],
        ]
        .map(|column| dot(v, column.map(scaled)))
    }

    /// `R_ConcatRotations (self, other)`: these axes as directions of `other`.
    #[must_use]
    pub(crate) fn within(self, other: Self) -> Self {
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
    pub(crate) fn seen_from(self, other: Self) -> Self {
        Self(self.0.map(|axis| other.0.map(|of| dot(axis, of))))
    }

    /// The mesh angles of the axes.
    #[must_use]
    pub fn mesh_angles(self, signs: MeshSigns) -> [f32; 3] {
        vector_angles(self.0[0], Some(self.0[2]), signs)
    }

    /// The angles of a view along the axes, `VectorAngles` without `meshpitch`.
    #[must_use]
    pub fn view_angles(self) -> [f32; 3] {
        direction_angles(self.0[0], Some(self.0[2])).map(whole_turn)
    }

    /// `World_changeyaw` for an entity that falls along these axes: its new angles, and its new yaw
    /// as it stands.
    #[must_use]
    pub(crate) fn change_yaw(
        self,
        angles: Vector,
        ideal: f32,
        speed: f32,
        signs: MeshSigns,
    ) -> (Vector, f32) {
        let seen = Self::of_mesh_angles(angles, signs)
            .seen_from(self)
            .mesh_angles(signs);
        let mut turned = ideal - anglemod(seen[1]);
        if turned > HALF_TURN {
            turned -= TURN;
        } else if turned < -HALF_TURN {
            turned += TURN;
        }
        let yaw = anglemod(seen[1] + at_most(turned, speed));
        let turned = Self::of_angles([0.0, yaw, 0.0]).within(self);
        (turned.mesh_angles(signs).map(anglemod), yaw)
    }
}

/// `World_changeyaw`: `angles` turned towards `ideal` by `speed` at most, for an entity whose
/// `gravitydir` is `gravity`, and how far it has yet to turn (FTEBI-5.6).
#[must_use]
pub fn change_yaw(
    mut angles: [f32; 3],
    gravity: [f32; 3],
    (ideal, speed): (f32, f32),
    signs: MeshSigns,
) -> ([f32; 3], f32) {
    if let Some(axes) = Axes::under_gravity(gravity) {
        let (angles, yaw) = axes.change_yaw(angles, ideal, speed, signs);
        return (angles, ideal - yaw);
    }
    let yaw = anglemod(angles[1]);
    #[expect(clippy::float_cmp, reason = "spec FTEBI-5.6: `if (current == ideal)`")]
    if yaw == ideal {
        return (angles, 0.0);
    }
    angles[1] = anglemod(yaw + turn(yaw, ideal, speed));
    (angles, ideal - angles[1])
}

/// `PerpendicularVector`: the axis the vector goes least along, made perpendicular to it.
#[must_use]
pub(crate) fn perpendicular(v: Vector) -> Vector {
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
pub(crate) fn vector_vectors(forward: Vector) -> (Vector, Vector) {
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
pub(crate) fn vector_angles(forward: Vector, up: Option<Vector>, signs: MeshSigns) -> Vector {
    let [pitch, yaw, roll] = direction_angles(forward, up);
    [pitch * signs.pitch, yaw, roll * signs.roll].map(whole_turn)
}

/// `VectorAngles` without `meshpitch`: the angles of a view that faces `forward`, each from 0 to a
/// whole turn.
#[must_use]
pub fn view_angles(forward: Vector) -> Vector {
    direction_angles(forward, None).map(whole_turn)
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
pub(crate) fn turn(angle: f32, ideal: f32, speed: f32) -> f32 {
    let mut turned = ideal - angle;
    if turned >= HALF_TURN {
        turned -= TURN;
    } else if turned <= -HALF_TURN {
        turned += TURN;
    }
    at_most(turned, speed)
}

/// `turned`, or `speed` the same way when that is less.
fn at_most(turned: f32, speed: f32) -> f32 {
    if turned > 0.0 {
        turned.min(speed)
    } else {
        turned.max(-speed)
    }
}

#[cfg(test)]
mod tests {
    use super::{Axes, MeshSigns, perpendicular, vector_angles};

    // spec FTEBI-5.3: a model that faces up has a pitch above 0, unless the settings say otherwise
    #[test]
    fn a_models_pitch_goes_up() {
        for (setting, expected) in [(None, 45.0), (Some(-1.0), 45.0), (Some(1.0), 315.0)] {
            let signs = MeshSigns::from_settings(setting, None);
            let [pitch, ..] = vector_angles([1.0, 0.0, 1.0], None, signs);
            assert!((pitch - expected).abs() < 0.001, "{setting:?}: {pitch}");
        }
    }

    // spec FTEBI-5.6: half a turn is made the way it is counted, and a speed below 0 turns away
    #[test]
    fn half_a_turn_goes_the_way_it_is_counted() {
        for (from, ideal, speed, expected) in [
            (0.0, 180.0, 20.0, 20.0),
            (180.0, 0.0, 20.0, 160.0),
            (0.0, 0.0, -5.0, 5.0),
        ] {
            let (_, yaw) = Axes::WORLD.change_yaw([0.0, from, 0.0], ideal, speed, MeshSigns::QUAKE);
            assert!((yaw - expected).abs() < 0.01, "{from} to {ideal}: {yaw}");
        }
    }

    // Not a statement: the axes of a matrix may be longer than 1, and a place goes there and back.
    #[test]
    fn a_place_goes_to_the_axes_and_back() {
        let axes = Axes([[0.0, 2.0, 0.0], [-2.0, 0.0, 0.0], [0.0, 0.0, 2.0]]);
        let place = [3.0, 5.0, -7.0];
        let parts = |v: [f32; 3]| v.map(f32::to_bits);
        assert_eq!(parts(axes.seen(place)), parts([10.0, -6.0, -14.0]));
        assert_eq!(parts(axes.unseen(axes.seen(place))), parts(place));
    }

    // Not a statement: FTE divides by the square of the vector's length twice, so for a vector whose
    // length is not 1 the result is not quite at right angles to it.
    #[test]
    fn perpendicular_is_made_from_the_axis_least_gone_along() {
        // x is the least part. 1 - 0.5 * 0.5 / 2.25^2, and -0.5 / 2.25^2 for y and z, made 1 long.
        let found = perpendicular([0.5, 1.0, 1.0]);
        for (part, expected) in found.into_iter().zip([0.98936, -0.10281, -0.10281]) {
            assert!((part - expected).abs() < 0.0001, "{found:?}");
        }
    }
}
