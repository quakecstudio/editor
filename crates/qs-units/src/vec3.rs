// SPDX-License-Identifier: GPL-3.0-or-later

//! [`Vec3`]: a vector of three `float`s, id's `vec3_t` with `vec_t` a `float`, and its maths
//! from id's `mathlib.h` and `mathlib.c`.

use core::ops::{Add, AddAssign, Index, IndexMut, Mul, Neg, Sub, SubAssign};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One axis of a [`Vec3`]: id's index 0, 1 or 2 into a `vec3_t`. It is `"x"`, `"y"` or `"z"` in
/// JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    /// Index 0.
    X,
    /// Index 1.
    Y,
    /// Index 2: up in Quake's world.
    Z,
}

impl Axis {
    /// The three axes, in id's index order, for a C loop `for (i = 0; i < 3; i++)`.
    pub const ALL: [Self; 3] = [Self::X, Self::Y, Self::Z];

    /// Its index into three coordinates: 0, 1 or 2.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }

    /// The axis after it, wrapping from Z to X: C's `(axis + 1) % 3`.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::X => Self::Y,
            Self::Y => Self::Z,
            Self::Z => Self::X,
        }
    }
}

/// A vector of three `float`s: a position, a direction, a velocity, a normal or a size.
///
/// Each method computes as the C it stands for does, in the same order and the same precision,
/// so a result agrees bit for bit with id's. It is written to JSON as the bare array.
#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(inline)]
pub struct Vec3([f32; 3]);

/// A vector prints as its bare array, `[1.0, 2.0, 3.0]`, so a message that names a point reads
/// the same as before the point had a type.
impl core::fmt::Debug for Vec3 {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.fmt(f)
    }
}

impl Vec3 {
    /// `vec3_origin`: every component 0.
    pub const ZERO: Self = Self([0.0; 3]);

    /// The vector `(x, y, z)`.
    #[must_use]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self([x, y, z])
    }

    /// The vector with `v` in every component, as C's `v[0] = v[1] = v[2] = v`.
    #[must_use]
    pub const fn splat(v: f32) -> Self {
        Self([v, v, v])
    }

    /// The vector `value` along `axis` and 0 along the other two, as C clears a vector and
    /// sets one component.
    #[must_use]
    pub const fn along(axis: Axis, value: f32) -> Self {
        match axis {
            Axis::X => Self::new(value, 0.0, 0.0),
            Axis::Y => Self::new(0.0, value, 0.0),
            Axis::Z => Self::new(0.0, 0.0, value),
        }
    }

    /// The vector of a `vec3_t`'s three floats, in index order.
    #[must_use]
    pub const fn from_array(v: [f32; 3]) -> Self {
        Self(v)
    }

    /// The three components, in index order: for a format, a wire message, the VM or the GPU.
    #[must_use]
    pub const fn get(self) -> [f32; 3] {
        self.0
    }

    /// Component 0.
    #[must_use]
    pub const fn x(self) -> f32 {
        self.0[0]
    }

    /// Component 1.
    #[must_use]
    pub const fn y(self) -> f32 {
        self.0[1]
    }

    /// Component 2.
    #[must_use]
    pub const fn z(self) -> f32 {
        self.0[2]
    }

    /// `!v[0] && !v[1] && !v[2]`: every component 0, either sign.
    #[must_use]
    pub fn is_zero(self) -> bool {
        self.0.iter().all(|&c| c == 0.0)
    }

    /// The same vector with its third component `z`: the point at another height.
    #[must_use]
    pub const fn with_z(self, z: f32) -> Self {
        let [x, y, _] = self.0;
        Self([x, y, z])
    }

    /// The point halfway to `other`: `(self[i] + other[i]) / 2` for each component, the sum
    /// rounded to float before the halving, as a box's middle is found.
    #[must_use]
    pub fn midpoint(self, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([(a + x) / 2.0, (b + y) / 2.0, (c + z) / 2.0])
    }

    /// The lesser of each pair of components, as [`f32::min`] takes it: a box's low corner
    /// grown to hold `other`.
    #[must_use]
    pub fn min(self, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([a.min(x), b.min(y), c.min(z)])
    }

    /// The greater of each pair of components, as [`f32::max`] takes it: a box's high corner
    /// grown to hold `other`.
    #[must_use]
    pub fn max(self, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([a.max(x), b.max(y), c.max(z)])
    }

    /// The first axis whose component is largest in magnitude, X when none is above 0: each
    /// axis in order taken when its magnitude is greater than the largest so far, which starts
    /// at 0.
    #[must_use]
    pub fn largest_axis(self) -> Axis {
        let mut axis = Axis::X;
        let mut largest = 0.0_f32;
        for at in Axis::ALL {
            let magnitude = self[at].abs();
            if magnitude > largest {
                largest = magnitude;
                axis = at;
            }
        }
        axis
    }

    /// Each component times the same component of `other`: `self[i] * other[i]`, as a colour
    /// is tinted by another.
    #[must_use]
    pub fn mul_each(self, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([a * x, b * y, c * z])
    }

    /// The vector with `f` applied to each component, in index order.
    #[must_use]
    pub fn map(self, f: impl FnMut(f32) -> f32) -> Self {
        Self(self.0.map(f))
    }

    /// `DotProduct (x, y)`: `x[0]*y[0] + x[1]*y[1] + x[2]*y[2]`, in float.
    #[must_use]
    pub fn dot(self, other: Self) -> f32 {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        a * x + b * y + c * z
    }

    /// QuakeSpasm's `DoublePrecisionDotProduct (x, y)`: `(double)x[0]*y[0] + (double)x[1]*y[1]
    /// + (double)x[2]*y[2]`, each product and sum in double.
    #[must_use]
    pub fn dot_f64(self, other: Self) -> f64 {
        let [a, b, c] = self.0.map(f64::from);
        let [x, y, z] = other.0.map(f64::from);
        a * x + b * y + c * z
    }

    /// `CrossProduct (v1, v2, cross)`: `v1[1]*v2[2] - v1[2]*v2[1]`, `v1[2]*v2[0] -
    /// v1[0]*v2[2]`, `v1[0]*v2[1] - v1[1]*v2[0]`.
    #[must_use]
    pub fn cross(self, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([b * z - c * y, c * x - a * z, a * y - b * x])
    }

    /// `Length (v)`: the squares summed in float in index order, `sqrt` of the sum in double,
    /// stored to a float.
    ///
    /// A `sqrt` in float of the same sum gives the same float: a double carries more than twice
    /// a float's bits, so rounding the double root to float is the float root.
    #[must_use]
    pub fn length(self) -> f32 {
        let [x, y, z] = self.0;
        let sum = x * x + y * y + z * z;
        #[expect(
            clippy::cast_possible_truncation,
            reason = "Length: C stores the double sqrt in a float, rounding to nearest as `as` does"
        )]
        let length = f64::from(sum).sqrt() as f32;
        length
    }

    /// `VectorNormalize (v)`: the vector scaled by `1/length` to length 1, and its
    /// [`length`](Self::length); a vector of length 0 is returned as it is. Each component is
    /// multiplied by the float reciprocal, which can round differently from dividing by the
    /// length.
    #[must_use]
    pub fn normalize(self) -> (Self, f32) {
        let length = self.length();
        if length == 0.0 {
            return (self, length);
        }
        let ilength = 1.0 / length;
        (Self::mul(self, ilength), length)
    }

    /// `VectorMA (veca, scale, vecb, vecc)`: `veca[i] + scale*vecb[i]`, the product rounded to
    /// float before the sum.
    #[must_use]
    pub fn scaled_add(self, scale: f32, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([a + scale * x, b + scale * y, c + scale * z])
    }
}

impl From<[f32; 3]> for Vec3 {
    fn from(v: [f32; 3]) -> Self {
        Self(v)
    }
}

impl From<Vec3> for [f32; 3] {
    fn from(v: Vec3) -> Self {
        v.0
    }
}

impl Index<Axis> for Vec3 {
    type Output = f32;

    fn index(&self, axis: Axis) -> &f32 {
        let [x, y, z] = &self.0;
        match axis {
            Axis::X => x,
            Axis::Y => y,
            Axis::Z => z,
        }
    }
}

impl IndexMut<Axis> for Vec3 {
    fn index_mut(&mut self, axis: Axis) -> &mut f32 {
        let [x, y, z] = &mut self.0;
        match axis {
            Axis::X => x,
            Axis::Y => y,
            Axis::Z => z,
        }
    }
}

/// `VectorAdd (a, b, c)`: `a[i] + b[i]`.
impl Add for Vec3 {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([a + x, b + y, c + z])
    }
}

impl AddAssign for Vec3 {
    fn add_assign(&mut self, other: Self) {
        *self = Self::add(*self, other);
    }
}

/// `VectorSubtract (a, b, c)`: `a[i] - b[i]`.
impl Sub for Vec3 {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([a - x, b - y, c - z])
    }
}

impl SubAssign for Vec3 {
    fn sub_assign(&mut self, other: Self) {
        *self = Self::sub(*self, other);
    }
}

/// `VectorInverse (v)`: `-v[i]`.
impl Neg for Vec3 {
    type Output = Self;

    fn neg(self) -> Self {
        self.map(|c| -c)
    }
}

/// `VectorScale (in, scale, out)`: `in[i]*scale`.
impl Mul<f32> for Vec3 {
    type Output = Self;

    fn mul(self, scale: f32) -> Self {
        self.map(|c| c * scale)
    }
}

#[cfg(test)]
mod tests;
