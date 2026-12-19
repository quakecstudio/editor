// SPDX-License-Identifier: GPL-3.0-or-later

//! qbsp's vector arithmetic in single precision, `vec_t` being `float` (QBSP), with lengths
//! summed and divided in double precision as its `VectorLength` and `VectorNormalize` do.

pub(crate) use qs_units::{Axis, Vec3};

/// Where qbsp's `ClearBounds` starts a box's minimum and maximum, so any point widens it.
const CLEAR_BOUND: f32 = 99999.0;
/// A cleared box's minimum, `ClearBounds`.
pub(crate) const CLEAR_MINS: Vec3 = Vec3::splat(CLEAR_BOUND);
/// A cleared box's maximum, `ClearBounds`.
pub(crate) const CLEAR_MAXS: Vec3 = Vec3::splat(-CLEAR_BOUND);
/// What `Q_rint` adds before its floor (QBSP-4.4).
const RINT_HALF: f64 = 0.5;

/// How far apart two components may be and still be equal, `VectorCompare`'s `EQUAL_EPSILON`
/// (QBSP-5.3).
pub(crate) const EQUAL_EPSILON: f64 = 0.001;

/// `f` of each pair of components.
pub(crate) fn each(a: Vec3, b: Vec3, f: impl Fn(f32, f32) -> f32) -> Vec3 {
    let ([a0, a1, a2], [b0, b1, b2]) = (a.get(), b.get());
    Vec3::new(f(a0, b0), f(a1, b1), f(a2, b2))
}

/// Whether `f` holds for every pair of components.
pub(crate) fn all(a: Vec3, b: Vec3, f: impl Fn(f32, f32) -> bool) -> bool {
    let ([a0, a1, a2], [b0, b1, b2]) = (a.get(), b.get());
    f(a0, b0) && f(a1, b1) && f(a2, b2)
}

/// The index `offset` places after `i` around a winding of `count` points, as qbsp's
/// `(i + offset) % count`; 0 for an empty winding.
pub(crate) const fn cyclic(i: usize, offset: usize, count: usize) -> usize {
    match i.wrapping_add(offset).checked_rem(count) {
        Some(index) => index,
        None => 0,
    }
}

/// `VectorMA`: `a + scale * b`, its scale a `double`, so each component is computed in double
/// precision and stored as a float.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec QBSP-3.1, QBSP-11.2: qbsp's VectorMA computes in double into a vec3_t"
)]
pub(crate) fn ma(a: Vec3, scale: f64, b: Vec3) -> Vec3 {
    each(a, b, |a, b| (f64::from(a) + scale * f64::from(b)) as f32)
}

/// `VectorSubtract (vec3_origin, a)`: `0.0 - c`, which turns `0.0` into `+0.0`, not `-0.0`.
pub(crate) fn negate(a: Vec3) -> Vec3 {
    a.map(|c| 0.0 - c)
}

/// `VectorLength`: the squares summed in double precision.
pub(crate) fn length(a: Vec3) -> f64 {
    let mut sum = 0.0_f64;
    for c in a.get() {
        sum += f64::from(c * c);
    }
    sum.sqrt()
}

/// `VectorNormalize`: each component divided by the double-precision length, stored as a
/// float; the zero vector stays as it is.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec QBSP-2.3: qbsp divides a float by a double and stores the float"
)]
pub(crate) fn normalize(a: Vec3) -> Vec3 {
    let length = length(a);
    if length == 0.0 {
        return a;
    }
    a.map(|c| (f64::from(c) / length) as f32)
}

/// `VectorCompare`: every component within [`EQUAL_EPSILON`].
pub(crate) fn same(a: Vec3, b: Vec3) -> bool {
    all(a, b, |a, b| f64::from((a - b).abs()) <= EQUAL_EPSILON)
}

/// `Q_rint`: `floor (in + 0.5)`, the sum and the floor in double precision, the result stored
/// as a float.
#[expect(
    clippy::cast_possible_truncation,
    reason = "spec QBSP-4.4: qbsp's Q_rint returns the double floor as a vec_t"
)]
pub(crate) fn rint(value: f32) -> f32 {
    (f64::from(value) + RINT_HALF).floor() as f32
}

/// `a` and `b` within `epsilon`, compared as qbsp compares a float difference with a `double`
/// constant.
pub(crate) fn within(a: f32, b: f32, epsilon: f64) -> bool {
    f64::from((a - b).abs()) < epsilon
}
