// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::float_cmp,
    reason = "test code: a failed unwrap, index or comparison is a failed test"
)]

use qs_map::MapFile;
use qs_units::{Axis, DBounds, DVec3};

use super::{
    BspInput, Builder, Cut, Cutter, NodeId, NodeKind, PlaneSides, Tree, TreeSplit, Workers,
};
use crate::Hull;
use crate::extended::brush::{HullBrushes, Loader, SideMarks, VisibleFaces};
use crate::extended::game::{Contents, Game};
use crate::extended::map::{EntityNum, LoadedMap, Texinfos, load};
use crate::extended::vec::{BspPlane, Facing, Plane, PlaneNum, Planes};
use crate::fixtures::{BrushSpec, MapSpec, map_text};

/// A world's brushes for `hull`, sorted, with what they were loaded from.
pub(crate) fn world_brushes(
    brushes: Vec<BrushSpec>,
    hull: Hull,
) -> (LoadedMap, HullBrushes, VisibleFaces) {
    let spec = MapSpec {
        world: brushes,
        entities: Vec::new(),
        ..MapSpec::default()
    };
    let file = MapFile::parse(map_text(&spec).as_bytes()).unwrap();
    let mut map = load(&file, Game::Quake);
    let mut visible = VisibleFaces::default();
    let loaded = Loader {
        file: &file,
        map: &mut map,
        game: Game::Quake,
        visible: &mut visible,
    }
    .load_entity(EntityNum::WORLD, hull)
    .sorted();
    (map, loaded, visible)
}

pub(crate) fn cube(mins: [i32; 3], maxs: [i32; 3]) -> BrushSpec {
    BrushSpec::cube(mins, maxs, "wall")
}

fn bounds(mins: DVec3, maxs: DVec3) -> DBounds {
    DBounds::new(mins, maxs)
}

fn axial(planes: &mut Planes, axis: Axis, dist: f64) -> PlaneNum {
    let normal = DVec3::along(axis, 1.0);
    planes.add_or_find(Plane { normal, dist })
}

/// The leaf `point` falls in.
fn leaf_at(tree: &Tree, map: &LoadedMap, point: DVec3) -> NodeId {
    let mut id = Tree::HEAD;
    loop {
        match &tree.node(id).unwrap().kind {
            NodeKind::Leaf(_) => return id,
            NodeKind::Split {
                planenum, children, ..
            } => {
                let plane = map.planes.get(*planenum).unwrap().plane();
                id = if plane.distance_to(point) >= 0.0 {
                    children[0]
                } else {
                    children[1]
                };
            }
        }
    }
}

fn contents_at(tree: &Tree, map: &LoadedMap, point: DVec3) -> Contents {
    match &tree.node(leaf_at(tree, map, point)).unwrap().kind {
        NodeKind::Leaf(leaf) => leaf.contents,
        NodeKind::Split { .. } => panic!("a leaf"),
    }
}

// spec QBSP-15.25: a box's brush has a third of the tetrahedrons' volume; a brush across a plane
// is cut into two, each with the plane's polygon as a skip side on the node, one reaching less
// than 0.1 past it is whole on its side
#[test]
fn brushes_are_cut_by_planes() {
    let (mut map, loaded, _) = world_brushes(vec![cube([0, 0, 0], [32, 32, 32])], Hull::Draw);
    let extent = map.world_extent;
    let half = axial(&mut map.planes, Axis::X, 16.0);
    let near = axial(&mut map.planes, Axis::X, 31.95);
    let box_brush = Cutter::from_bounds(
        &mut map.planes,
        bounds(DVec3::splat(0.0), DVec3::new(8.0, 4.0, 2.0)),
        extent,
    );
    let cutter = Cutter {
        planes: &map.planes,
        extent,
    };
    assert!((cutter.volume(&box_brush) - 64.0).abs() < 1e-9);
    assert_eq!(box_brush.sides[0].texinfo, Texinfos::SKIP);
    assert_eq!(box_brush.bounds.maxs(), DVec3::new(8.0, 4.0, 2.0));
    let brush = loaded.brushes[0].clone();
    assert!((cutter.volume(&brush) - 32768.0).abs() < 1e-6);
    let [front, back] = cutter.split(brush.clone(), half);
    let (front, back) = (front.unwrap(), back.unwrap());
    assert_eq!((front.sides.len(), back.sides.len()), (6, 6));
    assert!((cutter.volume(&front) - 16384.0).abs() < 1e-6);
    assert_eq!(front.bounds.mins().x(), 16.0);
    assert_eq!(back.bounds.maxs().x(), 16.0);
    let mid = front.sides.last().unwrap();
    assert_eq!(mid.planenum, half.opposite());
    assert!(mid.marks.has(SideMarks::ON_NODE) && mid.source.is_none());
    assert_eq!(mid.texinfo, Texinfos::SKIP);
    assert_eq!(back.sides.last().unwrap().planenum, half);
    assert_eq!(front.original, brush.original);
    let [front, back] = cutter.split(brush.clone(), near);
    assert_eq!((front, back.is_some()), (None, true), "within 0.1");
    let [front, back] = cutter.split(brush, near.opposite());
    assert_eq!((front.is_some(), back), (true, None));
}

// spec QBSP-15.26: a box is in front of an axial plane when it reaches past it by more than
// 0.001, behind when below it; for another plane by its leading and trailing corners; a brush
// with a side on the plane is behind it and facing
#[test]
fn boxes_and_brushes_against_planes() {
    let b = bounds(DVec3::splat(0.0), DVec3::splat(32.0));
    let x = |dist| {
        BspPlane::new(
            Plane {
                normal: DVec3::new(1.0, 0.0, 0.0),
                dist,
            },
            Facing::AsGiven,
        )
        .0
    };
    assert_eq!(x(16.0).sides_of(b), PlaneSides::BOTH);
    assert_eq!(x(32.0).sides_of(b), PlaneSides::BACK);
    assert_eq!(x(31.9995).sides_of(b), PlaneSides::BACK);
    assert_eq!(x(31.99).sides_of(b), PlaneSides::BOTH);
    assert_eq!(x(0.0).sides_of(b), PlaneSides::FRONT);
    let diagonal = |dist| {
        BspPlane::new(
            Plane {
                normal: DVec3::new(1.0, 1.0, 0.0).normalize().0,
                dist,
            },
            Facing::AsGiven,
        )
        .0
    };
    assert_eq!(diagonal(20.0).sides_of(b), PlaneSides::BOTH);
    assert_eq!(diagonal(100.0).sides_of(b), PlaneSides::BACK);
    assert_eq!(diagonal(-1.0).sides_of(b), PlaneSides::FRONT);

    let (mut map, loaded, visible) = world_brushes(vec![cube([0, 0, 0], [32, 32, 32])], Hull::Draw);
    let top = axial(&mut map.planes, Axis::Z, 32.0);
    let middle = axial(&mut map.planes, Axis::Z, 16.0);
    let shaved = axial(&mut map.planes, Axis::Z, 31.5);
    let builder = Builder {
        cutter: Cutter {
            planes: &map.planes,
            extent: map.world_extent,
        },
        texinfos: &map.texinfos,
        visible: &visible,
        workers: Workers::None,
    };
    let brush = &loaded.brushes[0];
    let on = builder.test(brush, top);
    assert!(on.sides.is_facing() && on.sides.has(PlaneSides::BACK));
    let under = builder.test(brush, top.opposite());
    assert!(under.sides.is_facing() && under.sides.has(PlaneSides::FRONT));
    let across = builder.test(brush, middle);
    assert_eq!((across.sides, across.splits), (PlaneSides::BOTH, 4));
    assert_eq!(across.epsilon_brushes, 0);
    assert_eq!(builder.test(brush, shaved).epsilon_brushes, 1);
}

// spec QBSP-15.27: an axial plane divides a box at its distance, another narrows the parts to
// where it crosses the box; the even split scores best
#[test]
fn planes_divide_boxes() {
    let b = bounds(DVec3::splat(0.0), DVec3::splat(32.0));
    let plane = |normal, dist| BspPlane::new(Plane { normal, dist }, Facing::AsGiven).0;
    let [front, back] = plane(DVec3::new(0.0, 1.0, 0.0), 8.0).divide(b);
    assert_eq!((front.mins().y(), back.maxs().y()), (8.0, 8.0));
    assert!(plane(DVec3::new(0.0, 1.0, 0.0), 16.0).split_metric(b) < 1e-9);
    assert!(
        (plane(DVec3::new(0.0, 1.0, 0.0), 8.0).split_metric(b) - 32.0 * 32.0 * 16.0).abs() < 1e-9
    );
    let n = DVec3::new(1.0, 1.0, 0.0).normalize().0;
    let [front, back] = plane(n, n.x() * 48.0).divide(b);
    assert!((front.mins().x() - 16.0).abs() < 1e-9 && (front.mins().y() - 16.0).abs() < 1e-9);
    assert_eq!((back.maxs().x(), back.maxs().y()), (32.0, 32.0));
    assert_eq!(front.maxs(), b.maxs());
    let [front, back] = plane(DVec3::new(-1.0, -1.0, 0.0).normalize().0, -n.x() * 48.0).divide(b);
    assert!((back.mins().x() - 16.0).abs() < 1e-9);
    assert_eq!(front.maxs().x(), 32.0);
}

// spec QBSP-15.28: the precise choice takes the plane that splits fewest sides, axial first; the
// fast one the plane that halves the node best; a plane is never one already on a node
// spec QBSP-15.29: the tree's leaves hold the combined contents of the brushes in them, and its
// head covers the brushes and the side space
#[test]
fn trees_of_brushes() {
    let (mut map, loaded, visible) = world_brushes(
        vec![
            cube([0, 0, 0], [32, 32, 32]),
            BrushSpec::cube([64, 0, 0], [96, 32, 32], "*water"),
        ],
        Hull::Draw,
    );
    let extent = map.world_extent;
    for split in [TreeSplit::Precise, TreeSplit::Fast, TreeSplit::Auto] {
        let tree = BspInput {
            planes: &mut map.planes,
            texinfos: &map.texinfos,
            visible: &visible,
            extent,
        }
        .brush_bsp(loaded.bounds, &loaded.brushes, split);
        let head = tree.node(Tree::HEAD).unwrap();
        assert_eq!(head.bounds.mins(), DVec3::splat(-24.0));
        assert_eq!(head.bounds.maxs(), DVec3::new(120.0, 56.0, 56.0));
        assert!(head.volume.is_none());
        assert!(contents_at(&tree, &map, DVec3::new(16.0, 16.0, 16.0)).is_solid());
        assert!(contents_at(&tree, &map, DVec3::new(80.0, 16.0, 16.0)).is_liquid());
        assert!(contents_at(&tree, &map, DVec3::new(48.0, 16.0, 16.0)).is_empty());
        assert!(contents_at(&tree, &map, DVec3::new(16.0, 16.0, 40.0)).is_empty());
        let mut planes = Vec::new();
        for node in &tree.nodes {
            if let NodeKind::Split { planenum, .. } = node.kind {
                assert_eq!(planenum, planenum.positive());
                assert!(!planes.contains(&planenum) || split != TreeSplit::Precise);
                planes.push(planenum);
            }
        }
        assert!(planes.len() >= 6, "{split:?}");
    }
    let empty = BspInput {
        planes: &mut map.planes,
        texinfos: &map.texinfos,
        visible: &visible,
        extent,
    }
    .brush_bsp(loaded.bounds, &[], TreeSplit::Fast);
    assert_eq!(empty.nodes.len(), 3);
    let NodeKind::Split { planenum, .. } = empty.node(Tree::HEAD).unwrap().kind else {
        panic!("a split head");
    };
    assert_eq!(planenum.get(), 0);
}

// spec QBSP-15.29: a node's children's boxes are cut at its plane when it faces along an axis
#[test]
fn children_bounds_follow_the_plane() {
    let (mut map, loaded, visible) = world_brushes(vec![cube([0, 0, 0], [32, 32, 32])], Hull::Draw);
    let extent = map.world_extent;
    let tree = BspInput {
        planes: &mut map.planes,
        texinfos: &map.texinfos,
        visible: &visible,
        extent,
    }
    .brush_bsp(loaded.bounds, &loaded.brushes, TreeSplit::Precise);
    let NodeKind::Split {
        planenum, children, ..
    } = tree.node(Tree::HEAD).unwrap().kind
    else {
        panic!("a split head");
    };
    let plane = map.planes.get(planenum).unwrap().plane();
    let axis = plane.normal.get().iter().position(|n| *n == 1.0).unwrap();
    let front = tree.node(children[0]).unwrap();
    let back = tree.node(children[1]).unwrap();
    assert_eq!(front.bounds.mins().get()[axis], plane.dist);
    assert_eq!(back.bounds.maxs().get()[axis], plane.dist);
    assert_eq!(front.parent, Some(Tree::HEAD));
    let leaves = tree
        .nodes
        .iter()
        .filter(|n| matches!(n.kind, NodeKind::Leaf(_)))
        .count();
    assert_eq!(leaves, 7, "the cube and an empty leaf beyond each side");
}

/// A world of `side` by `side` cubes in two layers, each a little larger than the last, apart
/// enough that its tree is many nodes deep.
pub(crate) fn grid_brushes(side: i32) -> (LoadedMap, HullBrushes, VisibleFaces) {
    let mut cubes = Vec::new();
    for x in 0..side {
        for y in 0..side {
            for z in 0..2 {
                let at = [x, y, z].map(|c| c.saturating_mul(48));
                cubes.push(cube(at, at.map(|c| c.saturating_add(16).saturating_add(x))));
            }
        }
    }
    world_brushes(cubes, Hull::Draw)
}

// spec QBSP-15.29: work shared out over the pool's threads is given back in its order, as one
// thread gives it
#[test]
fn the_pool_gives_what_one_thread_gives() {
    let squares = |workers: Workers| workers.each(1000, |at| at * at);
    assert_eq!(squares(Workers::Pool), squares(Workers::None));
    assert_eq!(squares(Workers::Pool)[999], 999 * 999);
    assert!(Workers::Pool.each(0, |at| at).is_empty());
    for workers in [Workers::Pool, Workers::None] {
        assert_eq!(workers.both(|| "first", || 2), ("first", 2));
    }
}

// spec QBSP-15.27: whether a plane cuts a brush into two sound parts is found without the parts
// made, and is what cutting it finds: across a brush, at and just inside its sides, beyond it
// and aslant through it
#[test]
fn a_plane_that_cuts_a_brush_in_two_is_found_without_the_parts() {
    let (mut map, loaded, _) = grid_brushes(3);
    let mut planes = Vec::new();
    for axis in Axis::ALL {
        for dist in [
            -8.0, 0.0, 0.05, 0.5, 1.0, 8.0, 15.5, 16.0, 17.0, 48.0, 56.0, 64.5, 200.0,
        ] {
            planes.push(axial(&mut map.planes, axis, dist));
        }
    }
    for (normal, dist) in [
        (DVec3::new(1.0, 1.0, 0.0), 12.0),
        (DVec3::new(1.0, 0.0, 1.0), 40.0),
        (DVec3::new(1.0, 1.0, 1.0), 70.0),
    ] {
        let normal = normal.normalize().0;
        planes.push(map.planes.add_or_find(Plane { normal, dist }));
    }
    let cutter = Cutter {
        planes: &map.planes,
        extent: map.world_extent,
    };
    let (mut two, mut not) = (0, 0);
    for brush in &loaded.brushes {
        for planenum in planes.iter().flat_map(|p| [*p, p.opposite()]) {
            let cut = matches!(
                cutter.cut(brush, planenum),
                Cut::Parts(parts) if parts.iter().all(Option::is_some)
            );
            assert_eq!(cutter.splits_in_two(brush, planenum), cut, "{planenum:?}");
            if cut {
                two += 1;
            } else {
                not += 1;
            }
        }
    }
    assert!(two > 50 && not > 50, "{two} {not}");
}

// spec QBSP-15.29: the children built on threads of their own give the tree built front first
// on one thread, node for node and in the same order; so do a node's planes scored, and its
// brushes cut, on the pool's threads
#[test]
fn a_tree_built_on_threads_is_the_tree_built_on_one() {
    let (mut map, loaded, visible) = grid_brushes(20);
    let extent = map.world_extent;
    let mut build = |workers: Workers| {
        BspInput {
            planes: &mut map.planes,
            texinfos: &map.texinfos,
            visible: &visible,
            extent,
        }
        .brush_bsp_with(loaded.bounds, &loaded.brushes, TreeSplit::Auto, workers)
    };
    let threaded = build(Workers::Pool);
    let alone = build(Workers::None);
    let deepest = threaded
        .leaves_below(Tree::HEAD)
        .into_iter()
        .map(|leaf| {
            std::iter::successors(Some(leaf), |&n| threaded.node(n).unwrap().parent).count()
        })
        .max()
        .unwrap();
    assert!(deepest > 6, "{deepest}");
    assert!(loaded.brushes.len() >= 2 * super::PARALLEL_BRUSHES);
    // The head's planes are scored, and its brushes cut, on the pool.
    assert!(loaded.brushes.len() * loaded.brushes.len() >= super::PARALLEL_TESTS);
    assert_eq!(threaded, alone);
}
