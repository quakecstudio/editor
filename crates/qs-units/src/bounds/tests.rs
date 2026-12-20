// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use schemars::schema_for;

use super::{Bounds, DBounds, DVec3, Vec3};

/// Every test of a box, once on each corner type.
macro_rules! bounds_tests {
    ($name:ident, $vec:ident, $scalar:ident) => {
        mod $name {
            use super::super::Bounds;
            use crate::$vec;

            /// The box from (0, 0, 0) to (8, 4, 2).
            fn slab() -> Bounds<$vec> {
                Bounds::new($vec::ZERO, $vec::new(8.0, 4.0, 2.0))
            }

            /// The box a loop starts from that widens a box to each point: it holds nothing.
            fn empty() -> Bounds<$vec> {
                Bounds::new($vec::splat($scalar::MAX), $vec::splat($scalar::MIN))
            }

            #[test]
            fn new_keeps_the_corners_as_given() {
                let bounds = slab();
                assert_eq!(bounds.mins(), $vec::ZERO);
                assert_eq!(bounds.maxs(), $vec::new(8.0, 4.0, 2.0));
                let turned = Bounds::new($vec::splat(1.0), $vec::splat(-1.0));
                assert_eq!(turned.mins(), $vec::splat(1.0));
                assert_eq!(turned.maxs(), $vec::splat(-1.0));
            }

            #[test]
            fn at_is_the_box_of_one_point() {
                let point = $vec::new(1.0, 2.0, 3.0);
                let bounds = Bounds::at(point);
                assert_eq!((bounds.mins(), bounds.maxs()), (point, point));
                assert_eq!(bounds.size(), $vec::ZERO);
                assert!(bounds.holds(point));
            }

            #[test]
            fn between_orders_each_component() {
                let a = $vec::new(8.0, 0.0, 2.0);
                let b = $vec::new(0.0, 4.0, 0.0);
                assert_eq!(Bounds::between(a, b), slab());
                assert_eq!(Bounds::between(b, a), slab());
            }

            #[test]
            fn around_is_the_smallest_box_of_the_points() {
                let points = [
                    $vec::new(8.0, 1.0, 1.0),
                    $vec::new(0.0, 4.0, 0.0),
                    $vec::new(3.0, 0.0, 2.0),
                ];
                assert_eq!(Bounds::around(&points), Some(slab()));
                assert_eq!(
                    Bounds::around(&points[..1]),
                    Some(Bounds::at($vec::new(8.0, 1.0, 1.0)))
                );
                assert_eq!(Bounds::<$vec>::around(&[]), None);
            }

            #[test]
            fn with_widens_to_hold_a_point() {
                let wider = slab().with($vec::new(-1.0, 2.0, 5.0));
                assert_eq!(wider.mins(), $vec::new(-1.0, 0.0, 0.0));
                assert_eq!(wider.maxs(), $vec::new(8.0, 4.0, 5.0));
                assert_eq!(slab().with($vec::new(1.0, 1.0, 1.0)), slab());
            }

            #[test]
            fn an_empty_box_holds_nothing_and_widens_to_its_first_point() {
                let point = $vec::new(1.0, -2.0, 3.0);
                assert!(!empty().holds(point));
                assert!(!empty().holds($vec::ZERO));
                assert!(!empty().overlaps(slab()));
                assert!(!empty().touches(slab()));
                assert_eq!(empty().with(point), Bounds::at(point));
                assert_eq!(empty().joined(slab()), slab());
                assert_eq!(slab().joined(empty()), slab());
            }

            #[test]
            fn joined_holds_both_boxes() {
                let other = Bounds::new($vec::new(-2.0, 1.0, 1.0), $vec::new(4.0, 9.0, 1.5));
                let both = slab().joined(other);
                assert_eq!(both.mins(), $vec::new(-2.0, 0.0, 0.0));
                assert_eq!(both.maxs(), $vec::new(8.0, 9.0, 2.0));
                assert_eq!(other.joined(slab()), both);
            }

            #[test]
            fn moved_adds_the_offset_to_both_corners() {
                let moved = slab().moved($vec::new(1.0, -2.0, 3.0));
                assert_eq!(moved.mins(), $vec::new(1.0, -2.0, 3.0));
                assert_eq!(moved.maxs(), $vec::new(9.0, 2.0, 5.0));
                assert_eq!(moved.size(), slab().size());
            }

            #[test]
            fn grown_widens_each_side() {
                let grown = slab().grown($vec::new(1.0, 2.0, 0.0));
                assert_eq!(grown.mins(), $vec::new(-1.0, -2.0, 0.0));
                assert_eq!(grown.maxs(), $vec::new(9.0, 6.0, 2.0));
                let shrunk = slab().grown($vec::splat(-1.0));
                assert_eq!(shrunk.mins(), $vec::splat(1.0));
                assert_eq!(shrunk.maxs(), $vec::new(7.0, 3.0, 1.0));
            }

            #[test]
            fn size_and_centre_come_from_the_corners() {
                assert_eq!(slab().size(), $vec::new(8.0, 4.0, 2.0));
                assert_eq!(slab().centre(), $vec::new(4.0, 2.0, 1.0));
                let off = slab().moved($vec::new(-10.0, 0.0, 1.0));
                assert_eq!(off.centre(), $vec::new(-6.0, 2.0, 2.0));
            }

            #[test]
            fn holds_counts_the_faces() {
                assert!(slab().holds($vec::new(4.0, 2.0, 1.0)));
                assert!(slab().holds($vec::ZERO));
                assert!(slab().holds($vec::new(8.0, 4.0, 2.0)));
                assert!(!slab().holds($vec::new(8.5, 2.0, 1.0)));
                assert!(!slab().holds($vec::new(4.0, -0.5, 1.0)));
                assert!(!slab().holds($vec::new(4.0, 2.0, 2.5)));
            }

            #[test]
            fn overlaps_needs_a_shared_volume_and_touches_only_a_shared_point() {
                let beside = slab().moved($vec::new(8.0, 0.0, 0.0));
                assert!(!slab().overlaps(beside));
                assert!(!beside.overlaps(slab()));
                assert!(slab().touches(beside));
                assert!(beside.touches(slab()));
                let into = slab().moved($vec::new(7.0, 3.0, 1.0));
                assert!(slab().overlaps(into));
                assert!(into.overlaps(slab()));
                assert!(slab().touches(into));
                // Apart on one axis only.
                for apart in [
                    $vec::new(9.0, 0.0, 0.0),
                    $vec::new(0.0, 5.0, 0.0),
                    $vec::new(0.0, 0.0, 3.0),
                    $vec::new(-9.0, 0.0, 0.0),
                    $vec::new(0.0, -5.0, 0.0),
                    $vec::new(0.0, 0.0, -3.0),
                ] {
                    let away = slab().moved(apart);
                    assert!(!slab().overlaps(away));
                    assert!(!slab().touches(away));
                }
                assert!(slab().overlaps(slab()));
            }

            #[test]
            fn a_box_and_its_two_corners_convert_both_ways() {
                let corners = [$vec::ZERO, $vec::new(8.0, 4.0, 2.0)];
                assert_eq!(Bounds::from(corners), slab());
                assert_eq!(<[$vec; 2]>::from(slab()), corners);
            }

            #[test]
            fn a_box_is_written_as_its_two_corners() {
                let text = serde_json::to_string(&slab()).unwrap();
                assert_eq!(text, "[[0.0,0.0,0.0],[8.0,4.0,2.0]]");
                assert_eq!(serde_json::from_str::<Bounds<$vec>>(&text).unwrap(), slab());
                assert!(serde_json::from_str::<Bounds<$vec>>("[[0,0,0]]").is_err());
            }
        }
    };
}

bounds_tests!(floats, Vec3, f32);
bounds_tests!(doubles, DVec3, f64);

#[test]
fn a_float_box_widens_to_the_same_box_in_doubles() {
    let bounds = Bounds::new(Vec3::new(-0.5, 1.0, 2.0), Vec3::new(4.0, 8.5, 16.0));
    assert_eq!(
        DBounds::from(bounds),
        DBounds::new(DVec3::new(-0.5, 1.0, 2.0), DVec3::new(4.0, 8.5, 16.0))
    );
}

#[test]
fn a_box_has_the_schema_of_two_corners() {
    assert_eq!(
        serde_json::to_value(schema_for!(DBounds)).unwrap(),
        serde_json::to_value(schema_for!([DVec3; 2])).unwrap()
    );
    assert_eq!(
        serde_json::to_value(schema_for!(Bounds)).unwrap(),
        serde_json::to_value(schema_for!([Vec3; 2])).unwrap()
    );
}

#[test]
fn a_box_in_a_field_is_written_in_place() {
    let mut generator = schemars::SchemaGenerator::default();
    assert_eq!(
        generator.subschema_for::<DBounds>(),
        generator.subschema_for::<[DVec3; 2]>()
    );
    assert!(generator.definitions().is_empty());
}
