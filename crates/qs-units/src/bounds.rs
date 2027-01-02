// SPDX-License-Identifier: GPL-3.0-or-later

//! [`Bounds`]: a box with its faces along the axes, held as its least and greatest corner,
//! id's `mins` and `maxs`.

use core::ops::{Add, Index, Sub};

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{Axis, DVec3, Vec3};

/// A corner of a [`Bounds`]: [`Vec3`], for a box in the engine's floats, or [`DVec3`], for one
/// in the map tools' doubles. No other type is one.
pub trait Corner:
    Copy
    + PartialEq
    + Add<Output = Self>
    + Sub<Output = Self>
    + Index<Axis, Output = Self::Scalar>
    + sealed::Sealed
{
    /// One coordinate of the corner: `f32` or `f64`.
    type Scalar: Copy + PartialOrd;

    /// The lesser of each pair of components.
    #[must_use]
    fn lesser(self, other: Self) -> Self;

    /// The greater of each pair of components.
    #[must_use]
    fn greater(self, other: Self) -> Self;

    /// The point halfway to `other`.
    #[must_use]
    fn halfway(self, other: Self) -> Self;
}

mod sealed {
    pub trait Sealed {}
    impl Sealed for crate::Vec3 {}
    impl Sealed for crate::DVec3 {}
}

impl Corner for Vec3 {
    type Scalar = f32;

    fn lesser(self, other: Self) -> Self {
        self.min(other)
    }

    fn greater(self, other: Self) -> Self {
        self.max(other)
    }

    fn halfway(self, other: Self) -> Self {
        self.midpoint(other)
    }
}

impl Corner for DVec3 {
    type Scalar = f64;

    fn lesser(self, other: Self) -> Self {
        self.min(other)
    }

    fn greater(self, other: Self) -> Self {
        self.max(other)
    }

    fn halfway(self, other: Self) -> Self {
        self.midpoint(other)
    }
}

/// A box with its faces along the axes: its least corner, id's `mins`, and its greatest,
/// `maxs`. It is in floats, on [`Vec3`], unless it is a [`DBounds`].
///
/// A box whose `mins` is above its `maxs` on an axis holds nothing. Such a box is where a
/// loop starts that widens a box to hold each point it meets, as id's `ClearBounds` does.
/// It is written to JSON as the two corners, `[mins, maxs]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds<V = Vec3> {
    mins: V,
    maxs: V,
}

/// A [`Bounds`] in doubles, on [`DVec3`]: ericw-tools' `aabb3d`, and a box in a `.map` file's
/// coordinates.
pub type DBounds = Bounds<DVec3>;

impl<V: Corner> Bounds<V> {
    /// The box from `mins` to `maxs`.
    #[must_use]
    pub const fn new(mins: V, maxs: V) -> Self {
        Self { mins, maxs }
    }

    /// The box that holds only `point`.
    #[must_use]
    pub const fn at(point: V) -> Self {
        Self::new(point, point)
    }

    /// The box whose opposite corners are `a` and `b`, whichever way round they are given.
    #[must_use]
    pub fn between(a: V, b: V) -> Self {
        Self::new(a.lesser(b), a.greater(b))
    }

    /// The smallest box that holds every one of `points`; `None` with no point.
    #[must_use]
    pub fn around(points: &[V]) -> Option<Self> {
        let (&first, rest) = points.split_first()?;
        Some(
            rest.iter()
                .fold(Self::at(first), |around, &point| around.with(point)),
        )
    }

    /// The least corner.
    #[must_use]
    pub const fn mins(self) -> V {
        self.mins
    }

    /// The greatest corner.
    #[must_use]
    pub const fn maxs(self) -> V {
        self.maxs
    }

    /// The box widened to hold `point`, as id's `AddPointToBounds` widens one.
    #[must_use]
    pub fn with(self, point: V) -> Self {
        Self::new(self.mins.lesser(point), self.maxs.greater(point))
    }

    /// The box that holds this box and `other`.
    #[must_use]
    pub fn joined(self, other: Self) -> Self {
        Self::new(self.mins.lesser(other.mins), self.maxs.greater(other.maxs))
    }

    /// The box moved by `offset`: `offset` added to each corner.
    #[must_use]
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "Corner is sealed to Vec3 and DVec3, whose sums are float sums"
    )]
    pub fn moved(self, offset: V) -> Self {
        Self::new(self.mins + offset, self.maxs + offset)
    }

    /// The box widened on every side by `by`: `by` taken from `mins` and added to `maxs`.
    #[must_use]
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "Corner is sealed to Vec3 and DVec3, whose sums are float sums"
    )]
    pub fn grown(self, by: V) -> Self {
        Self::new(self.mins - by, self.maxs + by)
    }

    /// Its size along each axis: `maxs - mins`.
    #[must_use]
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "Corner is sealed to Vec3 and DVec3, whose differences are float differences"
    )]
    pub fn size(self) -> V {
        self.maxs - self.mins
    }

    /// Its middle: the point halfway from `mins` to `maxs`.
    #[must_use]
    pub fn centre(self) -> V {
        self.mins.halfway(self.maxs)
    }

    /// Whether `point` is in the box or on its surface.
    #[must_use]
    pub fn holds(self, point: V) -> bool {
        Axis::ALL
            .into_iter()
            .all(|axis| self.mins[axis] <= point[axis] && point[axis] <= self.maxs[axis])
    }

    /// Whether the two boxes share any volume. Boxes that only touch share none.
    #[must_use]
    pub fn overlaps(self, other: Self) -> bool {
        Axis::ALL
            .into_iter()
            .all(|axis| self.mins[axis] < other.maxs[axis] && other.mins[axis] < self.maxs[axis])
    }

    /// Whether the two boxes share a point: any volume, or only a face, an edge or a corner.
    #[must_use]
    pub fn touches(self, other: Self) -> bool {
        Axis::ALL
            .into_iter()
            .all(|axis| self.mins[axis] <= other.maxs[axis] && other.mins[axis] <= self.maxs[axis])
    }
}

impl<V: Corner> From<[V; 2]> for Bounds<V> {
    /// The box from the first corner to the second.
    fn from([mins, maxs]: [V; 2]) -> Self {
        Self::new(mins, maxs)
    }
}

impl<V: Corner> From<Bounds<V>> for [V; 2] {
    fn from(bounds: Bounds<V>) -> Self {
        [bounds.mins, bounds.maxs]
    }
}

impl From<Bounds> for DBounds {
    /// Each float as the double of the same value.
    fn from(bounds: Bounds) -> Self {
        Self::new(bounds.mins.into(), bounds.maxs.into())
    }
}

impl<V: Corner + Serialize> Serialize for Bounds<V> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        [self.mins, self.maxs].serialize(serializer)
    }
}

impl<'de, V: Corner + Deserialize<'de>> Deserialize<'de> for Bounds<V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        <[V; 2]>::deserialize(deserializer).map(Self::from)
    }
}

impl<V: JsonSchema> JsonSchema for Bounds<V> {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        <[V; 2]>::schema_name()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        <[V; 2]>::json_schema(generator)
    }
}

#[cfg(test)]
mod tests;
