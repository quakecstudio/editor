// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use super::{Axis, Vec3};

/// `1.1` squared, rounded to float: the product a fused multiply-add would keep exact.
const ROUNDED_SQUARE: f32 = 1.1 * 1.1;

#[test]
fn dot_sums_in_index_order() {
    let a = Vec3::new(1.0e8, -1.0e8, 1.0);
    let ones = Vec3::splat(1.0);
    // DotProduct: (1e8 - 1e8) + 1.
    assert_eq!(a.dot(ones), 1.0);
    // Summed from the last component, 1 is lost in -1e8.
    assert_eq!(1.0_f32 * 1.0 + -1.0e8 * 1.0 + 1.0e8 * 1.0, 0.0);
}

#[test]
fn dot_f64_sums_in_double() {
    let a = Vec3::new(1.0e8, 1.0, -1.0e8);
    let ones = Vec3::splat(1.0);
    assert_eq!(a.dot_f64(ones), 1.0);
    assert_eq!(a.dot(ones), 0.0);
}

#[test]
fn dot_multiplies_each_pair_of_components() {
    let a = Vec3::new(2.0, 3.0, 5.0);
    let b = Vec3::new(7.0, 11.0, 13.0);
    assert_eq!(a.dot(b), 2.0 * 7.0 + 3.0 * 11.0 + 5.0 * 13.0);
    assert_eq!(a.dot_f64(b), 2.0 * 7.0 + 3.0 * 11.0 + 5.0 * 13.0);
    assert_eq!((a.x(), a.y(), a.z()), (2.0, 3.0, 5.0));
}

#[test]
fn cross_rounds_each_product() {
    let a = Vec3::new(0.0, 1.1, ROUNDED_SQUARE);
    let b = Vec3::new(0.0, 1.0, 1.1);
    // v1[1]*v2[2] - v1[2]*v2[1], each product rounded: 1.1*1.1 - (1.1*1.1) is 0.
    assert_eq!(a.cross(b), Vec3::ZERO);
    assert_ne!(1.1_f32.mul_add(1.1, -ROUNDED_SQUARE), 0.0);
    let x = Vec3::new(1.0, 0.0, 0.0);
    let y = Vec3::new(0.0, 1.0, 0.0);
    assert_eq!(x.cross(y), Vec3::new(0.0, 0.0, 1.0));
    assert_eq!(y.cross(x), Vec3::new(0.0, 0.0, -1.0));
    assert_eq!(
        Vec3::new(2.0, 3.0, 5.0).cross(Vec3::new(7.0, 11.0, 13.0)),
        {
            Vec3::new(
                3.0 * 13.0 - 5.0 * 11.0,
                5.0 * 7.0 - 2.0 * 13.0,
                2.0 * 11.0 - 3.0 * 7.0,
            )
        }
    );
}

#[test]
fn length_sums_the_squares_in_index_order() {
    let v = Vec3::new(-2278.0, 8363.0, -2412.5);
    assert_eq!(v.length(), 8_997.179);
    // Summed from the last component, the float sum rounds the other way.
    let reversed = (-2412.5_f32 * -2412.5 + 8363.0 * 8363.0 + -2278.0 * -2278.0).sqrt();
    assert_eq!(reversed, 8_997.178);
    assert_eq!(Vec3::new(3.0, 4.0, 12.0).length(), 13.0);
    assert_eq!(Vec3::ZERO.length(), 0.0);
}

#[test]
fn normalize_multiplies_by_the_reciprocal() {
    let (unit, length) = Vec3::new(1.0, 0.0, 7.0).normalize();
    assert_eq!(length, Vec3::new(1.0, 0.0, 7.0).length());
    assert_eq!(unit, Vec3::new(1.0 / length, 0.0, 7.0 * (1.0 / length)));
    // Dividing by the length rounds the last component the other way.
    assert_ne!(unit.z(), 7.0 / length);
    let (unit, length) = Vec3::new(0.0, -3.0, 4.0).normalize();
    assert_eq!((unit, length), (Vec3::new(0.0, -0.6, 0.8), 5.0));
    // A zero vector is returned as it is, its signs kept.
    let (zero, length) = Vec3::new(-0.0, 0.0, -0.0).normalize();
    assert_eq!(length, 0.0);
    assert_eq!(
        zero.get().map(f32::to_bits),
        [(-0.0_f32).to_bits(), 0, (-0.0_f32).to_bits()]
    );
}

#[test]
fn scaled_add_rounds_the_product_first() {
    let a = Vec3::new(-ROUNDED_SQUARE, 1.0, 2.0);
    let b = Vec3::new(1.1, 2.0, -4.0);
    assert_eq!(
        a.scaled_add(1.1, b),
        Vec3::new(0.0, 1.0 + 1.1 * 2.0, 2.0 + 1.1 * -4.0)
    );
    assert_ne!(1.1_f32.mul_add(1.1, -ROUNDED_SQUARE), 0.0);
}

#[test]
fn with_z_keeps_x_and_y() {
    let at = Vec3::new(-0.0, 2.0, 3.0);
    assert_eq!(at.with_z(7.0).get(), [-0.0, 2.0, 7.0]);
    assert!(at.with_z(7.0).x().is_sign_negative(), "x keeps its sign");
}

#[test]
fn midpoint_halves_each_sum() {
    let middle = Vec3::new(1.0, -4.0, 10.0).midpoint(Vec3::new(3.0, 8.0, -2.0));
    assert_eq!(middle.get(), [2.0, 2.0, 4.0]);
    // The sum is rounded to float first: f32::MAX doubled is infinite, halved still infinite.
    let big = Vec3::splat(f32::MAX);
    assert_eq!(big.midpoint(big).x(), f32::INFINITY);
}

#[test]
fn min_and_max_take_each_component_alone() {
    let a = Vec3::new(1.0, 5.0, -3.0);
    let b = Vec3::new(2.0, -5.0, -4.0);
    assert_eq!(a.min(b).get(), [1.0, -5.0, -4.0]);
    assert_eq!(a.max(b).get(), [2.0, 5.0, -3.0]);
    // f32::min ignores a NaN.
    let nan = Vec3::new(f32::NAN, 0.0, 0.0);
    assert_eq!(nan.min(a).x(), 1.0);
    assert_eq!(nan.max(a).x(), 1.0);
}

#[test]
fn splat_fills_every_component() {
    assert_eq!(Vec3::splat(-2.5), Vec3::new(-2.5, -2.5, -2.5));
    assert_eq!(Vec3::splat(0.0), Vec3::ZERO);
}

#[test]
fn operators_work_per_component() {
    let a = Vec3::new(1.0, 2.0, 3.0);
    let b = Vec3::new(0.5, -1.0, 4.0);
    assert_eq!(a + b, Vec3::new(1.5, 1.0, 7.0));
    assert_eq!(a - b, Vec3::new(0.5, 3.0, -1.0));
    assert_eq!(-a, Vec3::new(-1.0, -2.0, -3.0));
    assert_eq!(a * 2.0, Vec3::new(2.0, 4.0, 6.0));
    let mut c = a;
    c += b;
    assert_eq!(c, a + b);
    c -= b;
    assert_eq!(c, a);
    assert_eq!(a.map(|v| v * v), Vec3::new(1.0, 4.0, 9.0));
}

#[test]
fn each_axis_reads_and_writes_its_component() {
    let mut v = Vec3::new(1.0, 2.0, 3.0);
    assert_eq!([v.x(), v.y(), v.z()], [1.0, 2.0, 3.0]);
    assert_eq!(Axis::ALL.map(|axis| v[axis]), [1.0, 2.0, 3.0]);
    v[Axis::X] = 4.0;
    v[Axis::Y] += 1.0;
    v[Axis::Z] = -1.0;
    assert_eq!(v.get(), [4.0, 3.0, -1.0]);
    assert_eq!(<[f32; 3]>::from(v), [4.0, 3.0, -1.0]);
    assert_eq!(Vec3::new(4.0, 3.0, -1.0), v);
    assert_eq!(Vec3::from_array([4.0, 3.0, -1.0]), v);
    assert_eq!(Vec3::default(), Vec3::ZERO);
    assert!(Vec3::new(0.0, -0.0, 0.0).is_zero());
    assert!(!Vec3::new(0.0, 0.0, f32::MIN_POSITIVE).is_zero());
    assert!(!Vec3::new(f32::NAN, 0.0, 0.0).is_zero());
}

#[test]
fn a_vector_is_a_bare_array_in_json() {
    let v = Vec3::new(1.0, -2.5, 0.0);
    assert_eq!(serde_json::to_string(&v).unwrap(), "[1.0,-2.5,0.0]");
    assert_eq!(serde_json::from_str::<Vec3>("[1,-2.5,0]").unwrap(), v);
    assert!(serde_json::from_str::<Vec3>("[1,2]").is_err());
}

#[test]
fn next_axis_wraps_from_z_to_x() {
    assert_eq!(Axis::X.next(), Axis::Y);
    assert_eq!(Axis::Y.next(), Axis::Z);
    assert_eq!(Axis::Z.next(), Axis::X);
}

#[test]
fn each_axis_is_its_index_into_a_vec3_t() {
    assert_eq!(Axis::ALL.map(Axis::index), [0, 1, 2]);
}

#[test]
fn an_array_converts_both_ways_unchanged() {
    let v = Vec3::from([1.0, -2.0, 3.5]);
    assert_eq!(v, Vec3::new(1.0, -2.0, 3.5));
    assert_eq!(<[f32; 3]>::from(v), [1.0, -2.0, 3.5]);
}

#[test]
fn along_sets_one_component() {
    assert_eq!(Vec3::along(Axis::X, 3.0).get(), [3.0, 0.0, 0.0]);
    assert_eq!(Vec3::along(Axis::Y, -2.0).get(), [0.0, -2.0, 0.0]);
    assert_eq!(Vec3::along(Axis::Z, 5.0).get(), [0.0, 0.0, 5.0]);
}

#[test]
fn mul_each_multiplies_matching_components() {
    let colour = Vec3::new(2.0, -3.0, 0.5);
    assert_eq!(
        colour.mul_each(Vec3::new(4.0, 5.0, -6.0)).get(),
        [8.0, -15.0, -3.0]
    );
}

#[test]
fn largest_axis_takes_the_first_of_the_greatest_magnitude() {
    assert_eq!(Vec3::new(1.0, -3.0, 2.0).largest_axis(), Axis::Y);
    assert_eq!(
        Vec3::new(0.5, 0.5, -0.5).largest_axis(),
        Axis::X,
        "the first of equals"
    );
    assert_eq!(Vec3::new(0.0, 1.0, -1.0).largest_axis(), Axis::Y);
    assert_eq!(Vec3::new(0.0, 0.0, -4.0).largest_axis(), Axis::Z);
    assert_eq!(Vec3::ZERO.largest_axis(), Axis::X);
    assert_eq!(Vec3::new(f32::NAN, 0.0, 2.0).largest_axis(), Axis::Z);
}
