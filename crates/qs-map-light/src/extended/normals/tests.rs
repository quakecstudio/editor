// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::indexing_slicing,
    reason = "test code: a failed index is a failed test"
)]

use super::*;
use crate::Vec3;
use crate::extended::phong::Shape;

// spec LIGHT-18.17: qv::Snap makes a vector within 0.000001 of an axis, the first component
// that is, exactly that axis; any other is kept.
#[test]
fn a_vector_near_an_axis_is_snapped_to_it() {
    assert_eq!(
        Ordered::snapped(Vec3::new(0.0, 0.999_999_9, 0.001)).0,
        Vec3::new(0.0, 1.0, 0.0)
    );
    assert_eq!(
        Ordered::snapped(Vec3::new(-0.999_999_9, 1.0, 0.0)).0,
        Vec3::new(-1.0, 0.0, 0.0)
    );
    assert_eq!(
        Ordered::snapped(Vec3::new(0.6, 0.8, 0.0)).0,
        Vec3::new(0.6, 0.8, 0.0)
    );
    assert_eq!(
        Ordered::snapped(Vec3::new(0.999_99, 0.0, 0.0)).0,
        Vec3::new(0.999_99, 0.0, 0.0)
    );
}

// spec LIGHT-18.17: vectors are ordered component by component, 0 and -0 the same.
#[test]
fn vectors_are_ordered_component_by_component() {
    let order = |a: Vec3, b: Vec3| Ordered(a).cmp(&Ordered(b));
    assert_eq!(
        order(Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 0.0, 0.0)),
        Ordering::Less
    );
    assert_eq!(
        order(Vec3::new(1.0, 0.0, -1.0), Vec3::new(1.0, 0.0, 0.0)),
        Ordering::Less
    );
    assert_eq!(
        order(Vec3::new(-0.0, 0.0, 1.0), Vec3::new(0.0, -0.0, 1.0)),
        Ordering::Equal
    );
}

/// A face of `corners` corners.
fn face(corners: usize) -> Face {
    Face {
        planenum: 0,
        side: 0,
        firstedge: 0,
        numedges: corners,
        texinfo: 0,
        styles: [255; 4],
        lightofs: -1,
        texturemins: [0; 2],
        extents: [0; 2],
        flags: 0,
        lightmap_size: [0; 2],
    }
}

// spec LIGHT-18.17: FACENORMALS is the count of distinct vectors, each as three floats in
// their order, then three places for each corner of each face; a face with no normals gives
// each corner nothing, (0, 0, 0).
#[test]
fn face_normals_index_a_table_of_distinct_vectors() {
    let up = Vec3::new(0.0, 0.0, 1.0);
    let (x, y) = (Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
    let mut smoothing = Smoothing::default();
    smoothing.shapes = vec![
        Shape {
            normals: vec![up; 3],
            tangents: vec![[x, y]; 3],
            ..Shape::default()
        },
        Shape::default(),
    ];
    let lump = smoothing.face_normals(&[face(3), face(2)]);
    let words: Vec<u32> = lump
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect();
    // Nothing, then y, then x, then up, in their order.
    assert_eq!(words[0], 4);
    let floats: Vec<f32> = words[1..13].iter().map(|&w| f32::from_bits(w)).collect();
    assert_eq!(
        floats,
        [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0]
    );
    assert_eq!(&words[13..], [1, 3, 2, 1, 3, 2, 1, 3, 2, 0, 0, 0, 0, 0, 0]);
    assert_eq!(lump.len(), 4 + 4 * 12 + 4 * 3 * 5);
}
