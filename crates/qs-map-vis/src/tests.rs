// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::panic,
    reason = "test code: a failed unwrap or index is a failed test, and the numbers are small \
              and exact"
)]

use qs_bsp::{Bsp, BspLoader};
use qs_map_bsp::Compiler;
use qs_units::{Axis, Vec3};
use qs_wad::write::WadBuilder;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

use crate::flow::{Flow, Leaves};
use crate::lump::{compress, written};
use crate::portals::PortalFile;
use crate::winding::{Flip, Plane, Winding};
use crate::{
    Level, Mode, PortalOutline, Tool, VIS_MAX_MAP_VISIBILITY, Vis, VisError, portal_windings,
};

/// The side of one cell of the snake, in map units.
const CELL: i32 = 128;
/// The snake's width and length in cells.
const WIDE: i32 = 3;
const LONG: i32 = 7;
/// The snake's cells: three rows joined by columns two cells long, at alternate ends, so no
/// straight line goes from the first row to the last; the others are solid.
const OPEN: [[i32; 2]; 13] = [
    [0, 0],
    [1, 0],
    [2, 0],
    [2, 1],
    [2, 2],
    [0, 3],
    [1, 3],
    [2, 3],
    [0, 4],
    [0, 5],
    [0, 6],
    [1, 6],
    [2, 6],
];
/// A point in the first row and one in the last, where the water is.
const START: Vec3 = Vec3::new(64.0, 64.0, 48.0);
const END: Vec3 = Vec3::new(64.0, 832.0, 48.0);

/// A brush, a box from `min` to `max`, faced with `texture`.
fn cuboid(min: [i32; 3], max: [i32; 3], texture: &str) -> String {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    format!(
        "{{\n( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 ) {texture} 0 0 0 1 1\n\
         ( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 ) {texture} 0 0 0 1 1\n\
         ( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 ) {texture} 0 0 0 1 1\n\
         ( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 ) {texture} 0 0 0 1 1\n\
         ( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} ) {texture} 0 0 0 1 1\n\
         ( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} ) {texture} 0 0 0 1 1\n}}\n"
    )
}

/// The solid boxes of the snake: its closed cells, a floor, a ceiling and walls round it.
fn solids() -> Vec<([i32; 3], [i32; 3])> {
    let (lo, hx, hy, top) = (0, WIDE * CELL, LONG * CELL, CELL);
    let mut boxes = vec![
        ([lo - 16, lo - 16, -16], [hx + 16, hy + 16, 0]),
        ([lo - 16, lo - 16, top], [hx + 16, hy + 16, top + 16]),
        ([lo - 16, lo - 16, 0], [lo, hy + 16, top]),
        ([hx, lo - 16, 0], [hx + 16, hy + 16, top]),
        ([lo, lo - 16, 0], [hx, lo, top]),
        ([lo, hy, 0], [hx, hy + 16, top]),
    ];
    for x in 0..WIDE {
        for y in 0..LONG {
            if !OPEN.contains(&[x, y]) {
                boxes.push((
                    [x * CELL, y * CELL, 0],
                    [(x + 1) * CELL, (y + 1) * CELL, top],
                ));
            }
        }
    }
    boxes
}

/// A texture lump `name`, 16 by 16.
fn miptex(name: &str) -> Vec<u8> {
    let mut lump = name.as_bytes().to_vec();
    lump.resize(16, 0);
    for value in [16_u32, 16, 40, 40 + 256, 40 + 256 + 64, 40 + 256 + 64 + 16] {
        lump.extend_from_slice(&value.to_le_bytes());
    }
    lump.resize(40 + 256 + 64 + 16 + 4, 1);
    lump
}

/// The snake compiled: its BSP and its portal file; the last cell's floor is `floor`.
fn snake(floor: &str) -> (Vec<u8>, String) {
    snake_in(floor, qs_map_bsp::Dialect::Extended)
}

/// [`snake`] compiled in `dialect`.
fn snake_in(floor: &str, dialect: qs_map_bsp::Dialect) -> (Vec<u8>, String) {
    let mut world = String::from("{\n\"classname\" \"worldspawn\"\n\"wad\" \"test.wad\"\n");
    for (min, max) in solids() {
        world.push_str(&cuboid(min, max, "wall"));
    }
    world.push_str(&cuboid(
        [0, (LONG - 1) * CELL, 0],
        [CELL, LONG * CELL, 8],
        floor,
    ));
    world.push_str("}\n{\n\"classname\" \"info_player_start\"\n\"origin\" \"64 64 32\"\n}\n");
    let mut wad = WadBuilder::new();
    for name in ["wall", floor] {
        wad.add(name.as_bytes(), qs_wad::WAD_TYP_MIPTEX, miptex(name))
            .unwrap();
    }
    let compiled = Compiler::default()
        .with_dialect(dialect)
        .compile(world.as_bytes(), Some(&wad.to_bytes().unwrap()))
        .unwrap();
    let prt = String::from_utf8(compiled.portal_file.unwrap()).unwrap();
    (compiled.bsp, prt)
}

/// The vis leaf `point` is in, walking the BSP's nodes; none for the solid leaf.
fn leaf_of(bsp: &Bsp<'_>, point: Vec3) -> Option<usize> {
    let mut node = 0_i32;
    while node >= 0 {
        let n = &bsp.nodes[usize::try_from(node).unwrap()];
        let plane = &bsp.planes[n.planenum];
        let d = point.dot(Vec3::from(plane.normal)) - plane.dist;
        node = n.children[usize::from(d < 0.0)];
    }
    let leaf = usize::try_from(-1 - node).unwrap();
    leaf.checked_sub(1)
}

/// Whether the segment from `a` to `b` passes through no solid box.
fn clear(a: Vec3, b: Vec3) -> bool {
    const STEPS: u16 = 256;
    let boxes = solids();
    (0..=STEPS).all(|i| {
        let t = f32::from(i) / f32::from(STEPS);
        let p = a + (b - a) * t;
        !boxes.iter().any(|(min, max)| {
            Axis::ALL
                .into_iter()
                .all(|k| (min[k.index()] as f32) < p[k] && p[k] < (max[k.index()] as f32))
        })
    })
}

/// Points in the snake's open cells, on a grid.
fn samples() -> Vec<Vec3> {
    let mut out = Vec::new();
    for &[x, y] in &OPEN {
        for i in [24, 64, 104] {
            for j in [24, 64, 104] {
                out.push(Vec3::new(
                    (x * CELL + i) as f32,
                    (y * CELL + j) as f32,
                    48.0,
                ));
            }
        }
    }
    out
}

// spec VIS-4.2, VIS-4.6: vis is conservative: a leaf sees every leaf a clear line reaches from
// it, in either mode and at every level
#[test]
fn every_clear_line_is_seen() {
    let (bsp, prt) = snake("*water");
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let points = samples();
    for mode in [
        Mode::Fast,
        Mode::Full(Level::Zero),
        Mode::Full(Level::One),
        Mode::Full(Level::Two),
        Mode::Full(Level::Three),
        Mode::Full(Level::Four),
    ] {
        let visible = Vis::new(mode).visible(&prt).unwrap();
        for &a in &points {
            for &b in &points {
                if !clear(a, b) {
                    continue;
                }
                let (Some(from), Some(to)) = (leaf_of(&read, a), leaf_of(&read, b)) else {
                    continue;
                };
                assert!(visible.sees(from, to), "{mode:?}: {a:?} to {b:?}");
            }
        }
    }
}

// spec VIS-1.3, VIS-4.4: the full mode sees no more than the fast one, and round the snake's
// corners it sees less: its two ends do not see each other
#[test]
fn the_flow_narrows_what_might_be_seen() {
    // A water floor is detail in the extended dialect, and its clusters see no less in full.
    let (bsp, prt) = snake("floor");
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let fast = Vis::new(Mode::Fast).visible(&prt).unwrap();
    let full = Vis::new(Mode::default()).visible(&prt).unwrap();
    assert_eq!(fast.leafs(), full.leafs());
    let mut narrower = false;
    for from in 0..full.leafs() {
        for to in 0..full.leafs() {
            assert!(!full.sees(from, to) || fast.sees(from, to));
            narrower |= fast.sees(from, to) && !full.sees(from, to);
        }
    }
    assert!(narrower, "the flow hides some leaf the bound shows");
    let start = leaf_of(&read, START).unwrap();
    let end = leaf_of(&read, END).unwrap();
    assert!(!full.sees(start, end), "round the corners");
    assert!(full.sees(start, start));
}

// spec VIS-5.1, VIS-5.2, VIS-5.6, VIS-6.1, VIS-6.3: run writes each leaf's compressed row at its
// visofs and full water for a leaf that sees the water, none for one that does not, and keeps
// the rest of the file
#[test]
fn run_writes_the_rows_and_ambients() {
    let (bsp, prt) = snake("*water");
    let written = Vis::default().run(&bsp, &prt).unwrap();
    let read = Bsp::read(&written, BspLoader::FitzQuake).unwrap();
    let visible = Vis::default().visible(&prt).unwrap();
    let leafs = visible.leafs();
    for leaf in 0..leafs {
        let row: Vec<u8> = (0..leafs.div_ceil(8))
            .map(|byte| {
                (0..8)
                    .filter(|bit| visible.sees(leaf, byte * 8 + bit))
                    .fold(0_u8, |acc, bit| acc | (1 << bit))
            })
            .collect();
        let at = usize::try_from(read.leafs[leaf + 1].visofs).unwrap();
        let packed = compress(&row);
        assert_eq!(&read.visibility[at..at + packed.len()], packed.as_slice());
    }
    let start = leaf_of(&read, START).unwrap();
    let end = leaf_of(&read, END).unwrap();
    assert_eq!(read.leafs[end + 1].ambient_level, [255, 0, 0, 0]);
    assert_eq!(read.leafs[start + 1].ambient_level, [0, 0, 0, 0]);
    let before = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    assert_eq!(read.entity_lump, before.entity_lump);
    assert_eq!(read.faces, before.faces);
}

// spec VIS-6.1, VIS-6.3: sky is full sky, lava only by its own name, slime and *04water count
// as water; a texture of another name is no emitter
#[test]
fn ambient_kinds_by_name() {
    let level = |name: &str| {
        let (bsp, prt) = snake(name);
        let written = Vis::default().run(&bsp, &prt).unwrap();
        let read = Bsp::read(&written, BspLoader::FitzQuake).unwrap();
        let end = leaf_of(&read, END).unwrap();
        read.leafs[end + 1].ambient_level
    };
    assert_eq!(level("sky1"), [0, 255, 0, 0]);
    assert_eq!(level("*lava"), [0, 0, 0, 255]);
    assert_eq!(level("*lava1"), [0, 0, 0, 0]);
    assert_eq!(level("*SLIME0"), [255, 0, 0, 0]);
    assert_eq!(level("*04water1"), [255, 0, 0, 0]);
    assert_eq!(level("rock"), [0, 0, 0, 0]);
}

// spec VIS-5.1: the test vectors
#[test]
fn rows_compress_as_vis_does() {
    assert_eq!(compress(&[0xff, 0, 0, 1]), [0xff, 0, 2, 1]);
    assert_eq!(compress(&[0]), [0, 1]);
    assert_eq!(compress(&[0; 300]), [0, 0xff, 0, 0x2d]);
    assert_eq!(compress(&[]), Vec::<u8>::new());
    assert_eq!(compress(&[0; 255]), [0, 0xff]);
    assert_eq!(compress(&[0; 256]), [0, 0xff, 0, 1]);
}

/// A portal file of `leafs` leaves and these portals, each its points and two leaves.
fn prt(leafs: usize, portals: &[(&[Vec3], i64, i64)]) -> String {
    let mut text = format!("PRT1\n{leafs}\n{}\n", portals.len());
    for (points, a, b) in portals {
        _ = write!(text, "{} {a} {b} ", points.len());
        for p in *points {
            _ = write!(text, "({} {} {} ) ", p.x(), p.y(), p.z());
        }
        text.push('\n');
    }
    text
}

const SQUARE: [Vec3; 4] = [
    Vec3::new(0.0, 0.0, 0.0),
    Vec3::new(0.0, 64.0, 0.0),
    Vec3::new(0.0, 64.0, 64.0),
    Vec3::new(0.0, 0.0, 64.0),
];

// spec VIS-2.2: each portal of the file is drawn once, its points in order, though vis reads it
// as two one-way portals; a file vis refuses is refused
#[test]
fn portal_windings_are_each_portal_once() {
    let moved = SQUARE.map(|p| p + Vec3::new(64.0, 0.0, 0.0));
    let text = prt(3, &[(&SQUARE, 0, 1), (&moved, 1, 2)]);
    assert_eq!(
        portal_windings(&text),
        Ok(vec![
            PortalOutline(SQUARE.to_vec()),
            PortalOutline(moved.to_vec())
        ])
    );
    assert_eq!(portal_windings(&prt(1, &[])), Ok(Vec::new()));
    assert_eq!(
        portal_windings("PRT3\n1\n0\n"),
        Err(VisError::NotPortalFile)
    );
}

// spec VIS-2.8, VIS-2.2, VIS-2.4, VIS-2.6: a bad header, another first word, a short or bad
// portal, a leaf out of range, too many points and too many portals on a leaf stop the run
#[test]
fn bad_portal_files_stop_the_run() {
    let read = |text: &str| PortalFile::read(text).map(|_| ());
    assert_eq!(read("PRT1\n2\n"), Err(VisError::Header));
    assert_eq!(read(""), Err(VisError::Header));
    assert_eq!(read("PRT3\n2\n0\n"), Err(VisError::NotPortalFile));
    assert_eq!(read("PRT3\n2\n"), Err(VisError::Header));
    assert_eq!(read(&prt(2, &[(&SQUARE, 0, 1)])), Ok(()));
    assert_eq!(read("PRT1\n2\n1\n4 0"), Err(VisError::Portal { number: 0 }));
    assert_eq!(
        read(&prt(2, &[(&SQUARE, 0, 2)])),
        Err(VisError::Portal { number: 0 })
    );
    assert_eq!(
        read(&prt(2, &[(&SQUARE, -1, 1)])),
        Err(VisError::Portal { number: 0 })
    );
    let most = [Vec3::ZERO; 64];
    assert_eq!(read(&prt(2, &[(&most, 0, 1)])), Ok(()));
    let many = [Vec3::ZERO; 65];
    assert_eq!(
        read(&prt(2, &[(&many, 0, 1)])),
        Err(VisError::TooManyPoints { number: 0 })
    );
    let bad_point = "PRT1\n2\n1\n4 0 1 (0 0 0 ) (0 64 0 ) (0 64 64 ) 0 0 64 )\n";
    assert_eq!(read(bad_point), Err(VisError::Portal { number: 0 }));
    let crowded: Vec<(&[Vec3], i64, i64)> = (0..129).map(|_| (&SQUARE[..], 0, 1)).collect();
    assert_eq!(read(&prt(2, &crowded)), Err(VisError::TooManyLeafPortals));
}

/// A `PRT2` file: `real` vis leaves, the portals between `clusters` clusters, and each cluster's
/// leaves.
fn prt2(real: usize, clusters: &[&[usize]], portals: &[(&[Vec3], i64, i64)]) -> String {
    let leaves = prt(clusters.len(), portals);
    let mut text = format!("PRT2\n{real}\n{}", leaves.strip_prefix("PRT1\n").unwrap());
    for leaves in clusters {
        for leaf in *leaves {
            _ = write!(text, "{leaf} ");
        }
        text.push_str("-1\n");
    }
    text
}

// spec VIS-7.1, VIS-7.2: a PRT2 file numbers its portals by cluster and maps each vis leaf to its
// cluster, one no cluster lists to cluster 0; a cluster may have more than 128 portals
#[test]
fn a_prt2_file_maps_leaves_to_clusters() {
    let text = prt2(4, &[&[1], &[0, 3]], &[(&SQUARE, 0, 1)]);
    let file = PortalFile::read(&text).unwrap();
    assert_eq!(file.leafs, 2);
    assert_eq!(file.clusters, [1, 0, 0, 1]);
    assert_eq!(file.leaf_portals, [vec![0], vec![1]]);
    let crowded: Vec<(&[Vec3], i64, i64)> = (0..129).map(|_| (&SQUARE[..], 0, 1)).collect();
    assert!(PortalFile::read(&prt2(2, &[&[0], &[1]], &crowded)).is_ok());
}

// spec VIS-7.2: a leaf number past the vis leaves, or a file that ends before every cluster's
// leaves, stops the run
#[test]
fn a_bad_cluster_map_stops_the_run() {
    let read = |text: &str| PortalFile::read(text).map(|_| ());
    let portal = [(&SQUARE[..], 0, 1)];
    assert_eq!(
        read(&prt2(2, &[&[0], &[2]], &portal)),
        Err(VisError::ClusterLeaf { leaf: 2, leafs: 2 })
    );
    let short = prt2(2, &[&[0], &[1]], &portal);
    let short = short.strip_suffix("1 -1\n").unwrap();
    assert_eq!(
        read(short),
        Err(VisError::ClusterMap {
            cluster: 1,
            clusters: 2
        })
    );
    assert_eq!(
        read("PRT2\n3\n0\n0\n"),
        Err(VisError::ClusterMap {
            cluster: 0,
            clusters: 0
        })
    );
    assert_eq!(read("PRT2\n2\n1\n"), Err(VisError::Header));
}

// spec VIS-7.3: each vis leaf sees the leaves of the clusters its cluster sees, and a cluster
// whose portals see it is only warned of
#[test]
fn leaves_see_what_their_cluster_sees() {
    let moved = SQUARE.map(|p| p + Vec3::new(64.0, 0.0, 0.0));
    // Clusters 0, 1 and 2 in a row; leaves 0 and 3 in cluster 0, 1 in 1, 2 in 2.
    let text = prt2(
        4,
        &[&[0, 3], &[1], &[2]],
        &[(&SQUARE, 0, 1), (&moved, 1, 2)],
    );
    for mode in [Mode::Fast, Mode::default()] {
        let seen = Vis::new(mode).visible(&text).unwrap();
        assert_eq!(seen.leafs(), 4);
        for from in 0..4 {
            for to in 0..4 {
                assert!(seen.sees(from, to), "{mode:?}: {from} sees {to}");
            }
        }
    }
    let apart = prt2(3, &[&[0, 2], &[1]], &[]);
    let seen = Vis::new(Mode::Fast).visible(&apart).unwrap();
    assert!(seen.sees(0, 2) && seen.sees(2, 0) && !seen.sees(0, 1) && !seen.sees(1, 2));
    let looped = prt2(1, &[&[0]], &[(&SQUARE, 0, 0)]);
    assert!(Vis::new(Mode::Fast).visible(&looped).is_ok());
}

// spec VIS-2.3: each file portal is two one-way portals: the forward one in the first leaf on
// the winding's plane reversed, looking into the second; the backward one the other way
#[test]
fn a_portal_is_two_one_way_portals() {
    let file = PortalFile::read(&prt(2, &[(&SQUARE, 0, 1)])).unwrap();
    assert_eq!(file.portals.len(), 2);
    let (forward, backward) = (&file.portals[0], &file.portals[1]);
    assert_eq!((forward.leaf, backward.leaf), (1, 0));
    assert_eq!(file.leaf_portals, [vec![0], vec![1]]);
    // cross(p0 - p1, p2 - p1) for the square in the x = 0 plane points along -x.
    assert_eq!(backward.plane.normal, Vec3::new(-1.0, 0.0, 0.0));
    assert_eq!(forward.plane.normal, Vec3::new(1.0, 0.0, 0.0));
    assert_eq!(forward.plane.dist, 0.0);
}

// spec VIS-4.6: a leaf whose portals see it stops the run
#[test]
fn a_leaf_seeing_itself_through_its_portals_stops_the_run() {
    let text = prt(1, &[(&SQUARE, 0, 0)]);
    assert_eq!(
        Vis::new(Mode::Fast).visible(&text),
        Err(VisError::SawIntoLeaf { leaf: 0 })
    );
}

// spec VIS-4.3: a clip keeps the front and the points on the plane, puts a split point exactly
// on an axial plane, and keeps nothing when no point is in front
#[test]
fn windings_clip_to_the_front() {
    let square = Winding::new(SQUARE.to_vec());
    let across = Plane {
        normal: Vec3::new(0.0, 1.0, 0.0),
        dist: 32.0,
    };
    let half = square.clipped(across).unwrap();
    assert_eq!(
        half.points(),
        [
            Vec3::new(0.0, 32.0, 0.0),
            Vec3::new(0.0, 64.0, 0.0),
            Vec3::new(0.0, 64.0, 64.0),
            Vec3::new(0.0, 32.0, 64.0)
        ]
    );
    let behind = Plane {
        normal: Vec3::new(0.0, 1.0, 0.0),
        dist: 100.0,
    };
    assert_eq!(square.clipped(behind), None);
    let on = Plane {
        normal: Vec3::new(1.0, 0.0, 0.0),
        dist: 0.0,
    };
    assert_eq!(
        square.clipped(on),
        None,
        "a winding on the plane is clipped away"
    );
    let all = Plane {
        normal: Vec3::new(0.0, 1.0, 0.0),
        dist: -10.0,
    };
    assert_eq!(square.clipped(all), Some(square));
}

// spec VIS-3.1, VIS-3.2, VIS-4.1: a portal might see the leaf it looks into and what a flood
// through facing portals reaches; the flow goes fewest first, the earlier of equal ones
#[test]
fn might_see_floods_through_facing_portals() {
    let at = |x: f32| -> Vec<Vec3> { SQUARE.iter().map(|p| Vec3::new(x, p.y(), p.z())).collect() };
    let (a, b) = (at(0.0), at(64.0));
    let text = prt(3, &[(&a, 0, 1), (&b, 1, 2)]);
    let file = PortalFile::read(&text).unwrap();
    let flow = Flow::new(&file, Level::Two);
    let fast: Vec<Leaves> = Flow::new(&file, Level::Two).fast();
    let counts: Vec<usize> = fast.iter().map(Leaves::count).collect();
    // Leaf 0's portal looks into leaf 1 and through the next into leaf 2; the way back from
    // leaf 2 reaches leaf 1 and leaf 0; the others each one leaf.
    assert_eq!(counts, [2, 1, 1, 2]);
    assert!(fast[0].has(1) && fast[0].has(2) && !fast[0].has(0));
    let order = flow.order();
    let mut sorted = order.clone();
    sorted.sort_by_key(|&p| (counts[p], p));
    assert_eq!(order, sorted);
}

// spec VIS-4.7, VIS-4.8: the full mode gives the same sets and counts on one thread as on several
#[test]
fn threads_do_not_change_the_result() {
    let (_, prt) = snake("floor");
    assert!(prt.starts_with("PRT1"));
    let file = PortalFile::read(&prt).unwrap();
    let one = Flow::new(&file, Level::Two).full(1).unwrap();
    let many = Flow::new(&file, Level::Two).full(8).unwrap();
    assert_eq!(one, many);
}

/// The bytes of an `xxd` hex dump.
fn unxxd(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((_, rest)) = line.split_once(": ") else {
            continue;
        };
        let hex: String = rest
            .get(..40)
            .unwrap_or(rest)
            .chars()
            .filter(char::is_ascii_hexdigit)
            .collect();
        for pair in hex.as_bytes().chunks(2) {
            out.push(u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap());
        }
    }
    out
}

/// A vector file of `docs/spec/vectors/vis/`.
fn vector(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/spec/vectors/vis")
        .join(name);
    std::fs::read_to_string(path).unwrap()
}

// spec VIS-4.2, VIS-4.4, VIS-4.7, VIS-4.8, VIS-5.2, VIS-5.6, VIS-6.2: every map of the vectors
// gives id's vis's visibility lump, visofs, ambient levels, flow counts and whole file, in the
// fast mode and at every level, on every thread
#[test]
fn every_vector_matches_id_vis() {
    let results = vector("results.tsv");
    let mut checked = 0;
    for line in results.lines().skip(1) {
        let [map, mode, visibility, visofs, ambients, counts, file] =
            line.split('\t').collect::<Vec<_>>()[..]
        else {
            panic!("a bad row: {line}");
        };
        let bsp = unxxd(&vector(&format!("{map}.bsp.txt")));
        let prt = vector(&format!("{map}.prt.txt"));
        let mode = match mode {
            "fast" => Mode::Fast,
            "0" => Mode::Full(Level::Zero),
            "1" => Mode::Full(Level::One),
            "2" => Mode::Full(Level::Two),
            "3" => Mode::Full(Level::Three),
            _ => Mode::Full(Level::Four),
        };
        let written = Vis::new(mode).run(&bsp, &prt).unwrap();
        let read = Bsp::read(&written, BspLoader::FitzQuake).unwrap();
        let hex = |bytes: &[u8]| {
            bytes.iter().fold(String::new(), |mut joined, b| {
                _ = write!(joined, "{b:02x}");
                joined
            })
        };
        assert_eq!(hex(read.visibility), visibility, "{map} {mode:?}");
        let leafs = read.models[0].visleafs;
        let leaves = &read.leafs[1..=usize::try_from(leafs).unwrap()];
        let ours: Vec<String> = leaves.iter().map(|l| l.visofs.to_string()).collect();
        assert_eq!(ours.join(","), visofs, "{map} {mode:?}");
        let levels: Vec<u8> = leaves.iter().flat_map(|l| l.ambient_level).collect();
        assert_eq!(hex(&levels), ambients, "{map} {mode:?}");
        let c = Vis::new(mode).visible(&prt).unwrap().counts();
        let ours = [
            c.chains,
            c.vis_tests,
            c.might_tests,
            c.checks,
            c.tests,
            c.passes,
        ];
        let ours: Vec<String> = ours.iter().map(ToString::to_string).collect();
        assert_eq!(ours.join(","), counts, "{map} {mode:?}");
        assert_eq!(
            hex(&Sha256::digest(&written)),
            file,
            "{map} {mode:?}: the whole file"
        );
        checked += 1;
    }
    assert_eq!(checked, 18, "three maps, six modes each");
}

// spec VIS-2.8, VIS-2.2, VIS-2.4, VIS-4.5, VIS-4.6, VIS-5.2, VIS-7.2: each error reads as vis's
// message
#[test]
fn errors_read_as_vis_writes_them() {
    let cases = [
        (VisError::Header, "LoadPortals: failed to read header"),
        (VisError::NotPortalFile, "LoadPortals: not a portal file"),
        (
            VisError::Portal { number: 3 },
            "LoadPortals: reading portal 3",
        ),
        (
            VisError::TooManyPoints { number: 4 },
            "LoadPortals: portal 4 has too many points",
        ),
        (VisError::TooManyLeafPortals, "Leaf with too many portals"),
        (VisError::LeafRecursion, "CheckStack: leaf recursion"),
        (
            VisError::SawIntoLeaf { leaf: 5 },
            "Leaf portals saw into leaf 5",
        ),
        (VisError::VismapOverflow, "Vismap expansion overflow"),
        (VisError::Format, "the BSP cannot be given visibility"),
        (VisError::Thread, "a vis thread could not be run"),
        (
            VisError::ClusterMap {
                cluster: 2,
                clusters: 5,
            },
            "Couldn't read cluster map (2 / 5)",
        ),
        (
            VisError::ClusterLeaf { leaf: 7, leafs: 7 },
            "Invalid leaf number in cluster map (7 >= 7)",
        ),
    ];
    for (error, text) in cases {
        assert_eq!(error.to_string(), text);
    }
}

/// A winding of these points in the z = 0 plane.
fn flat(points: &[[f32; 2]]) -> Winding {
    Winding::new(points.iter().map(|&[x, y]| Vec3::new(x, y, 0.0)).collect())
}

/// The plane x = 0, facing +x.
const X0: Plane = Plane {
    normal: Vec3::new(1.0, 0.0, 0.0),
    dist: 0.0,
};

// spec VIS-2.7, VIS-4.3: ON_EPSILON is a double, so a point exactly 0.1f in front or behind,
// a little over 0.1, is off the plane, and the float below it is on it; a split point on a
// plane facing -x is at minus its distance
#[test]
fn clip_epsilon_is_a_double() {
    let under = 0.1_f32.next_down();
    let only_on = flat(&[[under, 0.0], [-10.0, 0.0], [-10.0, 64.0]]);
    assert_eq!(only_on.clipped(X0), None, "just under 0.1 in front is on");
    let front = flat(&[[0.1, 0.0], [-10.0, 0.0], [-10.0, 64.0]]);
    assert!(front.clipped(X0).is_some(), "0.1f in front is in front");
    let back_on = flat(&[[-under, 0.0], [10.0, 0.0], [10.0, 64.0]]);
    assert_eq!(
        back_on.clipped(X0),
        Some(back_on),
        "just under 0.1 behind is on"
    );
    let back = flat(&[[-0.1, 0.0], [10.0, 0.0], [10.0, 64.0]]);
    assert_ne!(back.clipped(X0), Some(back), "0.1f behind is behind");
    let near = flat(&[[0.05, 0.0], [10.0, 0.0], [10.0, 64.0]]);
    assert_eq!(near.clipped(X0), Some(near));
    let wide = flat(&[[0.0, 0.0], [64.0, 0.0], [64.0, 64.0], [0.0, 64.0]]);
    let below_32 = Plane {
        normal: Vec3::new(-1.0, 0.0, 0.0),
        dist: -32.0,
    };
    assert_eq!(
        wide.clipped(below_32),
        Some(flat(&[[0.0, 0.0], [32.0, 0.0], [32.0, 64.0], [0.0, 64.0]]))
    );
}

/// A straight tube of `cells` leaves along x, each joined to the next by a 64-unit square.
fn tube(cells: usize) -> String {
    let squares: Vec<Vec<Vec3>> = (1..cells)
        .map(|i| {
            SQUARE
                .iter()
                .map(|p| Vec3::new(64.0 * i as f32, p.y(), p.z()))
                .collect()
        })
        .collect();
    let portals: Vec<(&[Vec3], i64, i64)> = squares
        .iter()
        .enumerate()
        .map(|(i, s)| {
            (
                s.as_slice(),
                i64::try_from(i).unwrap(),
                i64::try_from(i + 1).unwrap(),
            )
        })
        .collect();
    prt(cells, &portals)
}

// spec VIS-4.2, VIS-4.4: down a straight tube every leaf sees every other, however long the
// path of leaves a flow walks
#[test]
fn a_long_tube_sees_end_to_end() {
    const CELLS: usize = 300;
    let visible = Vis::new(Mode::Full(Level::Four))
        .visible(&tube(CELLS))
        .unwrap();
    assert_eq!(visible.leafs(), CELLS);
    for from in [0, 1, CELLS.div_euclid(2), CELLS - 1] {
        assert!((0..CELLS).all(|to| visible.sees(from, to)), "{from}");
    }
    assert_eq!(
        visible.counts().chains,
        CELLS * (CELLS - 1),
        "each portal walks to the end"
    );
}

// spec VIS-5.2: a lump of exactly MAX_MAP_VISIBILITY bytes is written; one byte more stops the
// run
#[test]
fn the_lump_may_fill_max_map_visibility() {
    const LEAFS: usize = 2900;
    let width = LEAFS.div_ceil(8);
    // A row whose first `bytes` bytes are full, the rest empty.
    let row = |bytes: usize| {
        let mut row = Leaves::none(LEAFS);
        for leaf in 0..(bytes * 8).min(LEAFS) {
            row.add(leaf);
        }
        row
    };
    let size = |bytes: usize| compress(&row(bytes).row(LEAFS)).len();
    let rows_of = |target: usize| {
        let empty = size(0);
        let full = size(width);
        let spare = target - empty * LEAFS;
        let fulls = spare.div_euclid(full - empty);
        let rest = spare.rem_euclid(full - empty);
        let mut rows: Vec<Leaves> = (0..fulls).map(|_| row(width)).collect();
        let partial = (0..width).find(|&k| size(k) == empty + rest).unwrap();
        rows.push(row(partial));
        rows.extend((rows.len()..LEAFS).map(|_| row(0)));
        let total: usize = rows.iter().map(|r| compress(&r.row(LEAFS)).len()).sum();
        assert_eq!(total, target);
        rows
    };
    let (bsp, _) = snake("*water");
    let read = Bsp::read(&bsp, BspLoader::FitzQuake).unwrap();
    let each: Vec<usize> = (0..LEAFS).collect();
    let at_most = written(&bsp, &read, &rows_of(VIS_MAX_MAP_VISIBILITY), &each);
    assert_ne!(at_most, Err(VisError::VismapOverflow));
    let over = written(&bsp, &read, &rows_of(VIS_MAX_MAP_VISIBILITY + 1), &each);
    assert_eq!(over, Err(VisError::VismapOverflow));
}

// spec VIS-5.5, VIS-5.6: the file is laid out as WriteBSPFile writes it: each lump in its order, from
// a four-byte boundary, the padding zeros, and every lump but the leaves and visibility kept
#[test]
fn the_file_is_laid_out_as_write_bsp_file() {
    use qs_bsp::LumpId;
    let (bsp, prt) = snake("*water");
    let mut longer = bsp.clone();
    longer.push(7);
    for input in [&bsp, &longer] {
        let written = Vis::default().run(input, &prt).unwrap();
        let read = Bsp::read(&written, BspLoader::FitzQuake).unwrap();
        let before = Bsp::read(input, BspLoader::FitzQuake).unwrap();
        let order = [
            LumpId::Planes,
            LumpId::Leafs,
            LumpId::Vertexes,
            LumpId::Nodes,
            LumpId::Texinfo,
            LumpId::Faces,
            LumpId::Clipnodes,
            LumpId::Marksurfaces,
            LumpId::Surfedges,
            LumpId::Edges,
            LumpId::Models,
            LumpId::Lighting,
            LumpId::Visibility,
            LumpId::Entities,
            LumpId::Textures,
        ];
        let mut at = 124;
        for id in order {
            let lump = read.lumps[id.index()];
            let (start, len) = (
                usize::try_from(lump.fileofs).unwrap(),
                usize::try_from(lump.filelen).unwrap(),
            );
            assert_eq!(start, at, "{id:?}");
            let padded = len.div_ceil(4) * 4;
            assert!(written[start + len..start + padded].iter().all(|&b| b == 0));
            at = start + padded;
            if !matches!(id, LumpId::Leafs | LumpId::Visibility) {
                let old = before.lumps[id.index()];
                let old_start = usize::try_from(old.fileofs).unwrap();
                let old_len = usize::try_from(old.filelen).unwrap();
                assert_eq!(
                    &written[start..start + len],
                    &input[old_start..old_start + old_len],
                    "{id:?}"
                );
            }
        }
        assert_eq!(written.len(), at);
        assert_eq!(&written[..4], &input[..4]);
    }
}

// spec VIS-4.3: two normals are one when each component is within EQUAL_EPSILON, and not when
// one differs by more
#[test]
fn normals_compare_within_equal_epsilon() {
    let plane = |normal| Plane { normal, dist: 0.0 };
    let tilted = plane(Vec3::new(0.6, 0.8, 0.0));
    assert!(tilted.same_normal(tilted));
    assert!(tilted.same_normal(plane(Vec3::new(0.6005, 0.8, 0.0))));
    assert!(!tilted.same_normal(plane(Vec3::new(0.602, 0.8, 0.0))));
    assert!(!plane(Vec3::new(1.0, 0.0, 0.0)).same_normal(plane(Vec3::new(0.0, 1.0, 0.0))));
}

// spec VIS-4.3: a split on a plane facing -x is put at minus its distance exactly, where the
// interpolation between the points would round elsewhere
#[test]
fn a_split_on_a_negative_axial_plane_is_exact() {
    let edge = flat(&[[0.1, 0.0], [10.0, 0.0], [10.0, 64.0], [0.1, 64.0]]);
    let below = Plane {
        normal: Vec3::new(-1.0, 0.0, 0.0),
        dist: -3.3,
    };
    let kept = edge.clipped(below).unwrap();
    let xs: Vec<f32> = kept.points().iter().map(|p| p.x()).collect();
    assert_eq!(xs, [0.1, 3.3, 3.3, 0.1]);
}

// spec VIS-5.5: the padding after the new visibility lump is the input's visibility bytes there
#[test]
fn padding_keeps_the_input_visibility() {
    use qs_bsp::LumpId;
    // id's qbsp's tree for the snake gives a lump that ends off a 4-byte boundary.
    let (bsp, prt) = snake_in("*water", qs_map_bsp::Dialect::Id);
    let mut old = bsp.clone();
    let at = i32::try_from(old.len()).unwrap();
    old.extend_from_slice(&[0xab; 12]);
    let entry = 4 + LumpId::Visibility.index() * 8;
    old[entry..entry + 4].copy_from_slice(&at.to_le_bytes());
    old[entry + 4..entry + 8].copy_from_slice(&12_i32.to_le_bytes());
    let written = Vis::default().run(&old, &prt).unwrap();
    let read = Bsp::read(&written, BspLoader::FitzQuake).unwrap();
    let lump = read.lumps[LumpId::Visibility.index()];
    let end = usize::try_from(lump.fileofs).unwrap() + usize::try_from(lump.filelen).unwrap();
    assert!(end % 4 != 0, "the lump needs padding");
    assert!(
        written[end..end.next_multiple_of(4)]
            .iter()
            .all(|&b| b == 0xab)
    );
    let fresh = Vis::default().run(&bsp, &prt).unwrap();
    assert!(fresh[end..end.next_multiple_of(4)].iter().all(|&b| b == 0));
}

// spec VIS-7.3: the snake with a water floor, which is detail, flows by cluster, and its rows,
// the leaves' shared offsets into them and their ambient levels are those ericw-tools' vis
// writes at levels 2 and 4 (`ericw-vis -level <n>` on ericw-tools' qbsp's BSP and PRT2, which
// match ours byte for byte)
#[test]
fn clusters_vis_as_ericw_tools_does() {
    let (bsp, prt) = snake("*water");
    assert!(prt.starts_with("PRT2\n9\n7\n"));
    for level in [crate::Level::Two, crate::Level::Four] {
        let vised = Vis::new(Mode::Full(level)).run(&bsp, &prt).unwrap();
        let read = Bsp::read(&vised, BspLoader::FitzQuake).unwrap();
        assert_eq!(
            read.visibility,
            [
                0xe5, 0x00, 0x01, 0xfa, 0x01, 0xe5, 0x00, 0x01, 0xea, 0x00, 0x01, 0x12, 0x01, 0xef,
                0x00, 0x01, 0x12, 0x01
            ]
        );
        let offsets: Vec<i32> = read.leafs.iter().map(|leaf| leaf.visofs).collect();
        assert_eq!(offsets, [0, 0, 3, 5, 8, 11, 13, 13, 13, 16]);
        let water: Vec<u8> = read
            .leafs
            .iter()
            .map(|leaf| leaf.ambient_level[0])
            .collect();
        assert_eq!(water, [0, 255, 255, 255, 255, 0, 255, 255, 255, 0]);
    }
}

// spec VIS-7.7: a PRT2 file's flows are not flowed again in a single thread's order, so their
// counts are not a single thread's; the result is still the same on any number of threads
#[test]
fn a_prt2_flow_is_the_same_on_any_number_of_threads() {
    const CELLS: usize = 40;
    let leaves = tube(CELLS);
    let each: Vec<usize> = (0..CELLS).collect();
    let mut clusters = format!("PRT2\n{CELLS}\n{}", leaves.strip_prefix("PRT1\n").unwrap());
    for leaf in &each {
        _ = writeln!(clusters, "{leaf} -1");
    }
    let by_leaf = PortalFile::read(&leaves).unwrap();
    let by_cluster = PortalFile::read(&clusters).unwrap();
    assert_eq!(by_cluster.clusters, each);
    let single = Flow::new(&by_leaf, Level::Two).full(8).unwrap();
    let one = Flow::new(&by_cluster, Level::Two).full(1).unwrap();
    let many = Flow::new(&by_cluster, Level::Two).full(8).unwrap();
    assert_eq!(one, many);
    assert_eq!(one.0, single.0, "a tube is seen end to end either way");
    assert_ne!(
        one.1, single.1,
        "the flows saw later portals' might-see sets"
    );
}

/// A hall of `side` by `side` open cells, each a leaf joined to its neighbours along x and y,
/// as a `PRT1` file.
fn hall(side: usize) -> String {
    let at = |i: usize| 64.0 * i as f32;
    let mut squares: Vec<(Vec<Vec3>, usize, usize)> = Vec::new();
    for j in 0..side {
        for i in 0..side {
            let leaf = j * side + i;
            if i + 1 < side {
                let points = SQUARE
                    .iter()
                    .map(|p| Vec3::new(at(i + 1), at(j) + p.y(), p.z()));
                squares.push((points.collect(), leaf, leaf + 1));
            }
            if j + 1 < side {
                // The same square turned a quarter round z, to face along y.
                let points = SQUARE
                    .iter()
                    .map(|p| Vec3::new(at(i + 1) - p.y(), at(j + 1), p.z()));
                squares.push((points.collect(), leaf, leaf + side));
            }
        }
    }
    let portals: Vec<(&[Vec3], i64, i64)> = squares
        .iter()
        .map(|(points, a, b)| {
            (
                points.as_slice(),
                i64::try_from(*a).unwrap(),
                i64::try_from(*b).unwrap(),
            )
        })
        .collect();
    prt(side * side, &portals)
}

// spec VIS-7.5, VIS-7.6, VIS-7.7, VIS-7.8: in an open hall every leaf sees every other, with a
// PRT2 file's target checks made and its separating planes ericw-tools', on one thread as on
// several; a PRT1 file's flow makes no target check
#[test]
fn a_prt2_flow_of_an_open_hall_sees_it_all() {
    const SIDE: usize = 6;
    let leaves = hall(SIDE);
    let mut clusters = format!(
        "PRT2\n{}\n{}",
        SIDE * SIDE,
        leaves.strip_prefix("PRT1\n").unwrap()
    );
    for leaf in 0..SIDE * SIDE {
        clusters.push_str(&leaf.to_string());
        clusters.push_str(" -1\n");
    }
    let by_leaf = PortalFile::read(&leaves).unwrap();
    let by_cluster = PortalFile::read(&clusters).unwrap();
    let id = Flow::new(&by_leaf, Level::Two).full(8).unwrap();
    let one = Flow::new(&by_cluster, Level::Two).full(1).unwrap();
    let many = Flow::new(&by_cluster, Level::Two).full(8).unwrap();
    assert_eq!(one, many);
    assert_eq!(id.1.target_checks, 0);
    assert!(one.1.target_checks > 0, "{:?}", one.1);
    let rows = Flow::rows(&by_cluster, &one.0).unwrap();
    for (leaf, row) in rows.iter().enumerate() {
        assert_eq!(row.count(), SIDE * SIDE, "leaf {leaf}");
    }
    assert_eq!(rows, Flow::rows(&by_leaf, &id.0).unwrap());
    // spec VIS-7.9: asked for, ericw-tools' flow is made of the PRT1 file too
    let asked = Flow::new(&by_leaf, Level::Two)
        .of(Tool::EricwTools)
        .full(8)
        .unwrap();
    assert_eq!(asked, one);
    let through = Vis::new(Mode::Full(Level::Two)).flowing_as(Tool::EricwTools);
    assert_eq!(through.visible(&leaves).unwrap().counts(), one.1);
    assert_eq!(
        Vis::new(Mode::Full(Level::Two))
            .visible(&leaves)
            .unwrap()
            .counts(),
        id.1
    );
}

// spec VIS-7.6: ericw-tools' separating planes are one for each edge of the source, each with
// the source behind it and the pass in front, whichever way the source's points go round its
// plane; id's are those and more
#[test]
fn ericw_separating_planes_are_one_an_edge() {
    let source = Winding::new(SQUARE.to_vec());
    let pass = Winding::new(
        SQUARE
            .iter()
            .map(|p| Vec3::new(64.0, p.y() + 16.0, p.z() + 16.0))
            .collect(),
    );
    let toward = Plane {
        normal: Vec3::new(1.0, 0.0, 0.0),
        dist: 0.0,
    };
    let planes_of = |source: &Winding| {
        let mut planes = Vec::new();
        source.separators_from(toward, &pass, Flip::Front, |plane| {
            planes.push(plane);
            true
        });
        planes
    };
    let planes = planes_of(&source);
    assert_eq!(planes.len(), 4);
    let side = |plane: &Plane, p: &Vec3| p.dot(plane.normal) - plane.dist;
    for plane in &planes {
        assert!(
            source.points().iter().all(|p| side(plane, p) < 0.2),
            "{plane:?}"
        );
        assert!(
            pass.points().iter().all(|p| side(plane, p) > -0.2),
            "{plane:?}"
        );
        assert!(
            pass.points().iter().any(|p| side(plane, p) > 1.0),
            "{plane:?}"
        );
    }
    let mut reversed = SQUARE.to_vec();
    reversed.reverse();
    let turned = planes_of(&Winding::new(reversed));
    assert_eq!(turned.len(), 4);
    for plane in &turned {
        assert!(
            source.points().iter().all(|p| side(plane, p) < 0.2),
            "{plane:?}"
        );
        assert!(
            pass.points().iter().all(|p| side(plane, p) > -0.2),
            "{plane:?}"
        );
    }
    let mut ids = Vec::new();
    source.separators(&pass, Flip::Front, |plane| {
        ids.push(plane);
        true
    });
    assert!(ids.len() >= planes.len());
    assert!(planes.iter().all(|plane| ids.contains(plane)));
}
