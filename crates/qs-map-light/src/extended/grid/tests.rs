// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap or index is a failed test"
)]

use super::*;
use crate::Vec3;
use crate::extended::shade::StyleAtPoint;

/// A light of one style, `flat` taken whole and `sides` on the cube.
fn light(style: i32, flat: Vec3, sides: [Vec3; 6]) -> PointLight {
    PointLight {
        styles: vec![StyleAtPoint { style, sides, flat }],
    }
}

/// A grid of `size` points, those for which `open` holds lit by style 0, the rest in solid.
fn grid(size: [i32; AXES], open: impl Fn([i32; AXES]) -> bool) -> Grid {
    let mut samples = Vec::new();
    for z in 0..size[2] {
        for y in 0..size[1] {
            for x in 0..size[0] {
                samples.push(open([x, y, z]).then(|| light(0, Vec3::splat(10.0), [Vec3::ZERO; 6])));
            }
        }
    }
    Grid::new(
        Vec3::splat(32.0),
        (Vec3::new(-16.0, 0.0, 8.0), size),
        samples,
    )
}

// spec LIGHT-21.3: octant i of a block takes, on x, y and z for bits 4, 2 and 1, the part past
// the division when the bit is set and the part before it when not.
#[test]
fn octants_split_at_the_division() {
    let block = Block {
        mins: [0; 3],
        size: [2; 3],
    };
    let at = |mins, size| Block { mins, size };
    assert_eq!(Grid::octant(0, block, [1; 3]), at([0; 3], [1; 3]));
    assert_eq!(Grid::octant(7, block, [1; 3]), at([1; 3], [1; 3]));
    let wide = at([2, 0, 0], [5, 4, 4]);
    assert_eq!(Grid::octant(4, wide, [4, 2, 2]), at([4, 0, 0], [3, 2, 2]));
    assert_eq!(Grid::octant(3, wide, [4, 2, 2]), at([2, 2, 2], [2, 2, 2]));
}

// spec LIGHT-21.3: a block all in solid is FLAG_OCCLUDED; one under four points on an axis, or
// with fewer than eight in solid, is a leaf; any other is a node whose children are made
// before it, so the root is the last node.
#[test]
fn the_octree_splits_only_blocks_with_solid() {
    assert_eq!(grid([2; 3], |_| false).octree().root, FLAG_OCCLUDED);
    let open = grid([8; 3], |_| true).octree();
    assert_eq!(open.root, FLAG_LEAF);
    assert_eq!(open.leaves.len(), 1);
    let thin = grid([8, 8, 3], |[x, ..]| x > 0).octree();
    assert_eq!(thin.root, FLAG_LEAF, "under four points on z");
    let half = grid([8; 3], |[_, _, z]| z >= 4).octree();
    assert_eq!(half.nodes.len(), 1);
    assert_eq!(half.root, 0);
    assert_eq!(half.nodes[0].division, [4; 3]);
    let children = half.nodes[0].children;
    for (octant, child) in children.iter().enumerate() {
        if octant & 1 == 0 {
            assert_eq!(*child, FLAG_OCCLUDED, "octant {octant}");
        }
    }
    let leaves: Vec<u32> = children
        .iter()
        .copied()
        .filter(|c| c & FLAG_LEAF != 0)
        .collect();
    assert_eq!(
        leaves,
        [FLAG_LEAF, FLAG_LEAF | 1, FLAG_LEAF | 2, FLAG_LEAF | 3]
    );
    // Seven points in solid of 512 are too few to split; eight are enough.
    let few = grid([8; 3], |[x, y, z]| !(x == 0 && y == 0 && z < 7)).octree();
    assert_eq!(few.root, FLAG_LEAF);
    let enough = grid([8; 3], |[x, y, _]| !(x == 0 && y == 0)).octree();
    assert_eq!(enough.root, 0);
}

// spec LIGHT-21.3: a node at depth 5 is not split again.
#[test]
fn the_octree_is_at_most_five_deep() {
    // Every other point in solid: each block of four or more on each axis has solid in it.
    let checked = grid([128; 3], |[x, y, z]| (x + y + z) % 2 == 0).octree();
    let smallest = checked
        .leaves
        .iter()
        .map(|leaf| leaf.size[0])
        .min()
        .unwrap();
    assert_eq!(smallest, 4, "128 halved five times");
}

// spec LIGHT-21.3: a channel is rounded half away from 0, converted to int as x86 converts
// (INT_MIN for NaN or past int's range), and held to 0 to 255.
#[test]
fn a_channel_is_rounded_and_held_to_a_byte() {
    assert_eq!(Grid::bytes(Vec3::new(254.5, 300.0, -3.0)), [255, 255, 0]);
    assert_eq!(Grid::bytes(Vec3::new(1.49, f32::NAN, 3.0e9)), [1, 0, 0]);
    assert_eq!(Grid::bytes(Vec3::new(0.5, -0.4, 2.5)), [1, 0, 3]);
}

// spec LIGHT-21.3: LIGHTGRID_OCTREE's sample is 255 in solid, else its count of styles, then
// each style's low byte and its light taken whole; LIGHTGRIDS' adds a bit for each side of the
// cube that is not black and only those sides' light.
#[test]
fn samples_are_written_as_the_lumps_hold_them() {
    let mut sides = [Vec3::ZERO; 6];
    sides[0] = Vec3::splat(4.0);
    sides[5] = Vec3::new(5.0, 0.0, 0.0);
    let lit = light(258, Vec3::new(1.0, 2.0, 3.0), sides);
    let mut body = Vec::new();
    Grid::flat_sample(&mut body, None);
    Grid::flat_sample(&mut body, Some(&lit));
    assert_eq!(body, [255, 1, 2, 1, 2, 3]);
    let mut body = Vec::new();
    Grid::cube_sample(&mut body, None);
    Grid::cube_sample(&mut body, Some(&lit));
    assert_eq!(body, [255, 1, 2, 0b10_0001, 4, 4, 4, 5, 0, 0]);
}

/// The header of a 2 by 1 by 1 grid from `(-16, 0, 8)`, 32 apart, of one style, whose root is
/// its first leaf, then its no nodes and its one leaf.
fn small_head() -> Vec<u8> {
    let mut out = Vec::new();
    for step in [32.0_f32; 3] {
        out.extend_from_slice(&step.to_le_bytes());
    }
    for n in [2_i32, 1, 1] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    for c in [-16.0_f32, 0.0, 8.0] {
        out.extend_from_slice(&c.to_le_bytes());
    }
    out.push(1);
    out.extend_from_slice(&FLAG_LEAF.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&1_u32.to_le_bytes());
    for n in [0_i32, 0, 0, 2, 1, 1] {
        out.extend_from_slice(&n.to_le_bytes());
    }
    out
}

// spec LIGHT-21.3: the lump is the header (the spacing, the size and the first point as three
// numbers each, the most styles in a byte and the root), the nodes, then the leaves, each its
// first point and size and its samples z, then y, then x; LIGHTGRIDS puts the most styles of a
// leaf after its size and the subgrid's size before it; a format of another number writes none.
#[test]
fn the_lump_holds_the_header_nodes_and_leaves() {
    let small = grid([2, 1, 1], |[x, ..]| x == 1);
    let (name, lump, _) = small.lump(LightgridFormat::Octree).unwrap();
    assert_eq!(name, b"LIGHTGRID_OCTREE");
    let mut expected = small_head();
    expected.extend_from_slice(&[255, 1, 0, 10, 10, 10]);
    assert_eq!(lump, expected);
    let (name, lump, _) = small.lump(LightgridFormat::Lightgrids).unwrap();
    assert_eq!(name, b"LIGHTGRIDS");
    let mut body = small_head();
    body.push(1);
    body.extend_from_slice(&[255, 1, 0, 0]);
    let mut expected = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
    expected.extend_from_slice(&body);
    assert_eq!(lump, expected);
    assert!(small.lump(LightgridFormat::Unwritten).is_none());
}

// spec LIGHT-21.4: -debug_lightgrid_octree draws each leaf as a box from its first point to its
// last, in the world; a face that a cut leaves nothing of, as a box of no thickness has, is
// written with no points.
#[test]
fn the_debug_portals_draw_each_leaf() {
    let cube = grid([2; 3], |[x, y, z]| x + y + z == 0);
    let (_, _, portals) = cube.lump(LightgridFormat::Octree).unwrap();
    let mut lines = portals.lines();
    assert_eq!(lines.next(), Some("PRT1"));
    assert_eq!(lines.next(), Some("0"));
    assert_eq!(lines.next(), Some("6"));
    let faces: Vec<&str> = lines.collect();
    assert!(
        faces.iter().all(|face| face.starts_with("4 0 0 ")),
        "{portals}"
    );
    assert!(faces[0].contains("(16 32 40)"), "{portals}");
    assert!(!portals.contains("(48 "), "{portals}");
    let flat = grid([2, 1, 1], |[x, ..]| x == 1);
    let (_, _, portals) = flat.lump(LightgridFormat::Octree).unwrap();
    assert!(
        portals.lines().skip(3).all(|face| face == "0 0 0 "),
        "{portals}"
    );
}

// spec LIGHT-21.1: a point's place is z over the plane, then y over the row, then x, and it lies
// at the first point plus its place times the spacing.
#[test]
fn a_points_place_is_z_then_y_then_x() {
    let point = GridPoint::new(11).in_world(
        Vec3::new(-16.0, 0.0, 8.0),
        [3, 2, 2],
        Vec3::new(32.0, 16.0, 8.0),
    );
    assert_eq!(point, Vec3::new(48.0, 16.0, 16.0));
}

// spec LIGHT-21.1: a count of points converted from a float past int's range or NaN is
// INT_MIN, as x86 converts.
#[test]
fn a_count_past_ints_range_is_int_min() {
    assert_eq!(WholeCount(2.1).ceil(), 3);
    assert_eq!(WholeCount(f32::NAN).ceil(), i32::MIN);
    assert_eq!(WholeCount(3.0e9).ceil(), i32::MIN);
}
