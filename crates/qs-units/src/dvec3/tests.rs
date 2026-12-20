// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use super::{Axis, DVec3, Vec3};

#[test]
fn the_constructors_fill_the_components_in_index_order() {
    let v = DVec3::new(2.0, 3.0, 5.0);
    assert_eq!((v.x(), v.y(), v.z()), (2.0, 3.0, 5.0));
    assert_eq!(v.get(), [2.0, 3.0, 5.0]);
    assert_eq!(DVec3::from_array([2.0, 3.0, 5.0]), v);
    assert_eq!(DVec3::from([2.0, 3.0, 5.0]), v);
    assert_eq!(<[f64; 3]>::from(v), [2.0, 3.0, 5.0]);
    assert_eq!(DVec3::splat(7.0), DVec3::new(7.0, 7.0, 7.0));
    assert_eq!(DVec3::ZERO, DVec3::new(0.0, 0.0, 0.0));
    assert_eq!(DVec3::default(), DVec3::ZERO);
}

#[test]
fn along_puts_the_value_on_one_axis() {
    assert_eq!(DVec3::along(Axis::X, 4.0), DVec3::new(4.0, 0.0, 0.0));
    assert_eq!(DVec3::along(Axis::Y, 4.0), DVec3::new(0.0, 4.0, 0.0));
    assert_eq!(DVec3::along(Axis::Z, 4.0), DVec3::new(0.0, 0.0, 4.0));
}

#[test]
fn an_axis_indexes_its_component() {
    let mut v = DVec3::new(2.0, 3.0, 5.0);
    assert_eq!((v[Axis::X], v[Axis::Y], v[Axis::Z]), (2.0, 3.0, 5.0));
    v[Axis::Y] = 11.0;
    assert_eq!(v, DVec3::new(2.0, 11.0, 5.0));
    v[Axis::X] = 7.0;
    v[Axis::Z] = 13.0;
    assert_eq!(v, DVec3::new(7.0, 11.0, 13.0));
    assert_eq!(v.with(Axis::Z, 1.0), DVec3::new(7.0, 11.0, 1.0));
    assert_eq!(v.with(Axis::X, 1.0), DVec3::new(1.0, 11.0, 13.0));
}

#[test]
fn to_f32_rounds_each_double_to_the_nearest_float() {
    let v = DVec3::new(0.1, -2.5, 1.0e40);
    assert_eq!(v.to_f32(), Vec3::new(0.1, -2.5, f32::INFINITY));
    // The float nearest 0.1 is not the double 0.1.
    assert_ne!(DVec3::from(v.to_f32()).x(), 0.1);
    assert_eq!(
        DVec3::from(Vec3::new(0.5, -2.0, 3.0)),
        DVec3::new(0.5, -2.0, 3.0)
    );
}

#[test]
fn is_finite_refuses_an_infinite_or_nan_component() {
    assert!(DVec3::new(1.0, -2.0, 0.0).is_finite());
    assert!(!DVec3::new(f64::INFINITY, 0.0, 0.0).is_finite());
    assert!(!DVec3::new(0.0, f64::NEG_INFINITY, 0.0).is_finite());
    assert!(!DVec3::new(0.0, 0.0, f64::NAN).is_finite());
}

#[test]
fn midpoint_is_half_the_sum_of_each_pair() {
    let a = DVec3::new(0.0, -4.0, 3.0);
    let b = DVec3::new(8.0, 4.0, 4.0);
    assert_eq!(a.midpoint(b), DVec3::new(4.0, 0.0, 3.5));
    // The sum overflows before it is halved, as the code this replaces did.
    assert_eq!(
        DVec3::splat(f64::MAX).midpoint(DVec3::splat(f64::MAX)).x(),
        f64::INFINITY
    );
}

#[test]
fn min_and_max_take_each_component_apart() {
    let a = DVec3::new(1.0, 8.0, -3.0);
    let b = DVec3::new(4.0, 2.0, -3.5);
    assert_eq!(a.min(b), DVec3::new(1.0, 2.0, -3.5));
    assert_eq!(a.max(b), DVec3::new(4.0, 8.0, -3.0));
    assert_eq!(b.min(a), a.min(b));
    assert_eq!(b.max(a), a.max(b));
}

#[test]
fn mul_each_and_map_work_component_by_component() {
    let a = DVec3::new(2.0, 3.0, 5.0);
    assert_eq!(
        a.mul_each(DVec3::new(7.0, 11.0, 13.0)),
        DVec3::new(14.0, 33.0, 65.0)
    );
    assert_eq!(a.map(|c| c + 1.0), DVec3::new(3.0, 4.0, 6.0));
    let mut seen = Vec::new();
    let _same = a.map(|c| {
        seen.push(c);
        c
    });
    assert_eq!(seen, [2.0, 3.0, 5.0]);
}

#[test]
fn dot_sums_in_index_order() {
    let a = DVec3::new(1.0e17, -1.0e17, 1.0);
    let ones = DVec3::splat(1.0);
    // (1e17 - 1e17) + 1.
    assert_eq!(a.dot(ones), 1.0);
    // Summed from the last component, 1 is lost in -1e17.
    assert_eq!(1.0_f64 * 1.0 + -1.0e17 * 1.0 + 1.0e17 * 1.0, 0.0);
    assert_eq!(
        DVec3::new(2.0, 3.0, 5.0).dot(DVec3::new(7.0, 11.0, 13.0)),
        2.0 * 7.0 + 3.0 * 11.0 + 5.0 * 13.0
    );
}

#[test]
fn cross_of_two_axes_is_the_third() {
    let x = DVec3::along(Axis::X, 1.0);
    let y = DVec3::along(Axis::Y, 1.0);
    let z = DVec3::along(Axis::Z, 1.0);
    assert_eq!(x.cross(y), z);
    assert_eq!(y.cross(z), x);
    assert_eq!(z.cross(x), y);
    assert_eq!(y.cross(x), -z);
    assert_eq!(
        DVec3::new(2.0, 3.0, 5.0).cross(DVec3::new(7.0, 11.0, 13.0)),
        DVec3::new(
            3.0 * 13.0 - 5.0 * 11.0,
            5.0 * 7.0 - 2.0 * 13.0,
            2.0 * 11.0 - 3.0 * 7.0
        )
    );
}

#[test]
fn length_and_distance_are_the_root_of_the_summed_squares() {
    assert_eq!(DVec3::new(3.0, 4.0, 12.0).length(), 13.0);
    assert_eq!(DVec3::ZERO.length(), 0.0);
    let a = DVec3::new(1.0, 1.0, 1.0);
    assert_eq!(a.distance(DVec3::new(4.0, 5.0, 13.0)), 13.0);
    assert_eq!(DVec3::new(4.0, 5.0, 13.0).distance(a), 13.0);
}

#[test]
fn normalize_divides_by_the_length_and_gives_it() {
    let (unit, length) = DVec3::new(3.0, 4.0, 12.0).normalize();
    assert_eq!(length, 13.0);
    assert_eq!(unit, DVec3::new(3.0 / 13.0, 4.0 / 13.0, 12.0 / 13.0));
    // A division, not a multiplication by the reciprocal, which rounds another way.
    let (up, _) = DVec3::new(0.0, 0.0, 49.0).normalize();
    assert_eq!(up.z(), 1.0);
    assert_ne!(49.0 * (1.0 / 49.0), 1.0);
}

#[test]
fn normalize_leaves_a_vector_of_no_length_alone() {
    assert_eq!(DVec3::ZERO.normalize(), (DVec3::ZERO, 0.0));
}

#[test]
fn scaled_add_adds_the_scaled_vector() {
    let from = DVec3::new(1.0, 2.0, 3.0);
    let along = DVec3::new(10.0, 20.0, 30.0);
    assert_eq!(from.scaled_add(0.5, along), DVec3::new(6.0, 12.0, 18.0));
    assert_eq!(from.scaled_add(0.0, along), from);
}

#[test]
fn the_operators_work_component_by_component() {
    let a = DVec3::new(2.0, 3.0, 5.0);
    let b = DVec3::new(7.0, 11.0, 13.0);
    assert_eq!(a + b, DVec3::new(9.0, 14.0, 18.0));
    assert_eq!(b - a, DVec3::new(5.0, 8.0, 8.0));
    assert_eq!(-a, DVec3::new(-2.0, -3.0, -5.0));
    assert_eq!(a * 2.0, DVec3::new(4.0, 6.0, 10.0));
    assert_eq!(a / 2.0, DVec3::new(1.0, 1.5, 2.5));
    let mut c = a;
    c += b;
    assert_eq!(c, a + b);
    c -= b;
    assert_eq!(c, a);
}

#[test]
fn a_vector_prints_and_serializes_as_its_bare_array() {
    let v = DVec3::new(1.0, 2.5, -3.0);
    assert_eq!(format!("{v:?}"), "[1.0, 2.5, -3.0]");
    assert_eq!(
        format!("{:?}", Vec3::new(1.0, 2.5, -3.0)),
        "[1.0, 2.5, -3.0]"
    );
    assert_eq!(serde_json::to_string(&v).unwrap(), "[1.0,2.5,-3.0]");
    assert_eq!(serde_json::from_str::<DVec3>("[1, 2.5, -3]").unwrap(), v);
    assert!(serde_json::from_str::<DVec3>("[1, 2]").is_err());
}

#[test]
fn a_vector_has_the_schema_of_its_bare_array() {
    assert_eq!(
        serde_json::to_value(schemars::schema_for!(DVec3)).unwrap(),
        serde_json::to_value(schemars::schema_for!([f64; 3])).unwrap()
    );
}

#[test]
fn a_vector_in_a_field_is_written_in_place() {
    let mut generator = schemars::SchemaGenerator::default();
    assert_eq!(
        generator.subschema_for::<DVec3>(),
        generator.subschema_for::<[f64; 3]>()
    );
    assert!(generator.definitions().is_empty());
}
