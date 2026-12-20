// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2017 Eric Wasylishen
// Copyright (C) 2026 QuakeC Studio contributors
//
// Ported from ericwa/ericw-tools@36eec1da2a194467e6baac2f444c2dd04b57d266: include/common/qvec.hh, normalizeInPlace

//! [`DVec3`]: a vector of three `double`s, as ericw-tools' `qvec3d` and a `.map` file's
//! coordinates are, and its maths from ericw-tools' `qvec.hh`.

use core::ops::{Add, AddAssign, Div, Index, IndexMut, Mul, Neg, Sub, SubAssign};

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};

use crate::{Axis, Vec3};

/// A vector of three `double`s: a position, a direction, a normal or a size in the map tools'
/// precision, where [`Vec3`] is the engine's.
///
/// Each method computes in double, in the order its rustdoc gives, so a result agrees bit for
/// bit with the code it replaces. It is written to JSON as the bare array.
#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DVec3([f64; 3]);

/// Its schema is the bare array's, with no text of its own, so a command's reference reads as
/// it did before a point had a type.
impl JsonSchema for DVec3 {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        <[f64; 3]>::schema_name()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        <[f64; 3]>::json_schema(generator)
    }
}

/// A vector prints as its bare array, `[1.0, 2.0, 3.0]`, so a message that names a point reads
/// the same as before the point had a type.
impl core::fmt::Debug for DVec3 {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.fmt(f)
    }
}

impl DVec3 {
    /// Every component 0.
    pub const ZERO: Self = Self([0.0; 3]);

    /// The vector `(x, y, z)`.
    #[must_use]
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self([x, y, z])
    }

    /// The vector with `v` in every component.
    #[must_use]
    pub const fn splat(v: f64) -> Self {
        Self([v, v, v])
    }

    /// The vector `value` along `axis` and 0 along the other two.
    #[must_use]
    pub const fn along(axis: Axis, value: f64) -> Self {
        match axis {
            Axis::X => Self::new(value, 0.0, 0.0),
            Axis::Y => Self::new(0.0, value, 0.0),
            Axis::Z => Self::new(0.0, 0.0, value),
        }
    }

    /// The vector of three doubles, in index order.
    #[must_use]
    pub const fn from_array(v: [f64; 3]) -> Self {
        Self(v)
    }

    /// The three components, in index order: for a format or a file's text.
    #[must_use]
    pub const fn get(self) -> [f64; 3] {
        self.0
    }

    /// Component 0.
    #[must_use]
    pub const fn x(self) -> f64 {
        self.0[0]
    }

    /// Component 1.
    #[must_use]
    pub const fn y(self) -> f64 {
        self.0[1]
    }

    /// Component 2.
    #[must_use]
    pub const fn z(self) -> f64 {
        self.0[2]
    }

    /// The vector rounded to floats, each component to the nearest as C's `(float)` does:
    /// a map tool's point as the engine holds it.
    #[must_use]
    pub fn to_f32(self) -> Vec3 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a double stored in a float, rounding to nearest as C's conversion does"
        )]
        let [x, y, z] = self.0.map(|c| c as f32);
        Vec3::new(x, y, z)
    }

    /// Whether every component is finite: neither infinite nor NaN.
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.0.iter().all(|c| c.is_finite())
    }

    /// The same vector with its component along `axis` set to `value`.
    #[must_use]
    pub fn with(mut self, axis: Axis, value: f64) -> Self {
        self[axis] = value;
        self
    }

    /// The point halfway to `other`: `(self[i] + other[i]) / 2` for each component.
    #[must_use]
    pub fn midpoint(self, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([(a + x) / 2.0, (b + y) / 2.0, (c + z) / 2.0])
    }

    /// The lesser of each pair of components, as [`f64::min`] takes it: a box's low corner
    /// grown to hold `other`.
    #[must_use]
    pub fn min(self, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([a.min(x), b.min(y), c.min(z)])
    }

    /// The greater of each pair of components, as [`f64::max`] takes it: a box's high corner
    /// grown to hold `other`.
    #[must_use]
    pub fn max(self, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([a.max(x), b.max(y), c.max(z)])
    }

    /// Each component times the same component of `other`: `self[i] * other[i]`, as a point is
    /// scaled by a factor to each axis.
    #[must_use]
    pub fn mul_each(self, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([a * x, b * y, c * z])
    }

    /// The vector with `f` applied to each component, in index order.
    #[must_use]
    pub fn map(self, f: impl FnMut(f64) -> f64) -> Self {
        Self(self.0.map(f))
    }

    /// `qv::dot (v1, v2)`: `v1[0]*v2[0] + v1[1]*v2[1] + v1[2]*v2[2]`.
    #[must_use]
    pub fn dot(self, other: Self) -> f64 {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        a * x + b * y + c * z
    }

    /// `qv::cross (v1, v2)`: `v1[1]*v2[2] - v1[2]*v2[1]`, `v1[2]*v2[0] - v1[0]*v2[2]`,
    /// `v1[0]*v2[1] - v1[1]*v2[0]`.
    #[must_use]
    pub fn cross(self, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([b * z - c * y, c * x - a * z, a * y - b * x])
    }

    /// `qv::length (v)`: the square root of the vector's [`dot`](Self::dot) with itself.
    #[must_use]
    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    /// How far it is to `other`: the [`length`](Self::length) of `other - self`.
    #[must_use]
    pub fn distance(self, other: Self) -> f64 {
        Self::sub(other, self).length()
    }

    /// `qv::normalizeInPlace (v)`: the vector with each component divided by its
    /// [`length`](Self::length), and that length. A vector of length 0 is returned as it is.
    #[must_use]
    pub fn normalize(self) -> (Self, f64) {
        let length = self.length();
        if length == 0.0 {
            return (self, length);
        }
        (Self::div(self, length), length)
    }

    /// `self[i] + scale*other[i]`: the point `scale` of the way along `other` from here.
    #[must_use]
    pub fn scaled_add(self, scale: f64, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([a + scale * x, b + scale * y, c + scale * z])
    }
}

impl From<[f64; 3]> for DVec3 {
    fn from(v: [f64; 3]) -> Self {
        Self(v)
    }
}

impl From<DVec3> for [f64; 3] {
    fn from(v: DVec3) -> Self {
        v.0
    }
}

/// Each float as the double of the same value.
impl From<Vec3> for DVec3 {
    fn from(v: Vec3) -> Self {
        Self(v.get().map(f64::from))
    }
}

impl Index<Axis> for DVec3 {
    type Output = f64;

    fn index(&self, axis: Axis) -> &f64 {
        let [x, y, z] = &self.0;
        match axis {
            Axis::X => x,
            Axis::Y => y,
            Axis::Z => z,
        }
    }
}

impl IndexMut<Axis> for DVec3 {
    fn index_mut(&mut self, axis: Axis) -> &mut f64 {
        let [x, y, z] = &mut self.0;
        match axis {
            Axis::X => x,
            Axis::Y => y,
            Axis::Z => z,
        }
    }
}

/// `a[i] + b[i]`.
impl Add for DVec3 {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([a + x, b + y, c + z])
    }
}

impl AddAssign for DVec3 {
    fn add_assign(&mut self, other: Self) {
        *self = Self::add(*self, other);
    }
}

/// `a[i] - b[i]`.
impl Sub for DVec3 {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        let [a, b, c] = self.0;
        let [x, y, z] = other.0;
        Self([a - x, b - y, c - z])
    }
}

impl SubAssign for DVec3 {
    fn sub_assign(&mut self, other: Self) {
        *self = Self::sub(*self, other);
    }
}

/// `-v[i]`.
impl Neg for DVec3 {
    type Output = Self;

    fn neg(self) -> Self {
        self.map(|c| -c)
    }
}

/// `v[i] * scale`.
impl Mul<f64> for DVec3 {
    type Output = Self;

    fn mul(self, scale: f64) -> Self {
        self.map(|c| c * scale)
    }
}

/// `v[i] / by`: each component divided, which can round differently from a multiplication by
/// the reciprocal.
impl Div<f64> for DVec3 {
    type Output = Self;

    fn div(self, by: f64) -> Self {
        self.map(|c| c / by)
    }
}

#[cfg(test)]
mod tests;
