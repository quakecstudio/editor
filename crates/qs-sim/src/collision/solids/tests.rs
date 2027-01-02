// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the brushes that a map lists, and of the tree that finds what a move meets.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::panic,
    reason = "test code: a failed unwrap is a failed test, and the numbers are small"
)]

use proptest::prelude::*;
use qs_bsp::bspx::Bspx;

use super::*;
use crate::fixtures::listed_brushes;

/// The bytes of a BSP's header, whose lumps are all empty and end where it does.
const HEADER: usize = 124;
/// The bytes of a brush's box, contents and count of planes.
const BRUSH_HEAD: usize = 28;
const SOLID: i16 = -2;
const WATER: i16 = -3;

/// A box that a map lists, with planes of its own.
#[derive(Clone)]
struct Listed {
    low: [f32; 3],
    high: [f32; 3],
    contents: i16,
    planes: Vec<([f32; 3], f32)>,
}

impl Default for Listed {
    fn default() -> Self {
        Self {
            low: [0.0; 3],
            high: [16.0; 3],
            contents: SOLID,
            planes: Vec::new(),
        }
    }
}

impl Listed {
    fn bytes(&self) -> Vec<u8> {
        let numbers = self.low.iter().chain(&self.high);
        let mut bytes: Vec<u8> = numbers.flat_map(|part| part.to_le_bytes()).collect();
        bytes.extend(self.contents.to_le_bytes());
        bytes.extend(u16::try_from(self.planes.len()).unwrap().to_le_bytes());
        for (normal, dist) in &self.planes {
            let numbers = normal.iter().chain([dist]);
            bytes.extend(numbers.flat_map(|part| part.to_le_bytes()));
        }
        bytes
    }
}

/// One list of the lump, for the map's model `model`.
fn list(model: u32, brushes: &[Listed]) -> Vec<u8> {
    let planes = brushes.iter().map(|brush| brush.planes.len()).sum();
    let count = |count: usize| u32::try_from(count).unwrap();
    let head = [1, model, count(brushes.len()), count(planes)];
    let mut bytes: Vec<u8> = head.iter().flat_map(|word| word.to_le_bytes()).collect();
    bytes.extend(brushes.iter().flat_map(Listed::bytes));
    bytes
}

/// What is read of `lump` for a map of two models.
fn read(lump: Vec<u8>) -> BTreeMap<usize, Solids> {
    let around = Bounds::new(Vec3::splat(-512.0), Vec3::splat(512.0));
    Solids::listed(&listed_brushes(lump), &[around; 2])
}

fn one(brush: Listed) -> Solids {
    read(list(0, &[brush])).remove(&0).unwrap()
}

fn moving(start: [f32; 3], end: [f32; 3], size: Bounds) -> Movement {
    Movement {
        start: start.into(),
        end: end.into(),
        size,
        stops: Contents::SOLID,
        hull: 0,
        shape: MoverShape::Box,
    }
}

fn point() -> Bounds {
    Bounds::at(Vec3::ZERO)
}

/// Where the move from 100 along x to 0, as high as `z`, ends.
fn along(solids: &Solids, z: f32, size: Bounds, shape: MoverShape) -> f32 {
    let movement = Movement {
        shape,
        ..moving([100.0, 8.0, z], [0.0, 8.0, z], size)
    };
    solids.stop(&movement, None).trace.endpos.x()
}

fn is_near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.001
}

// spec FTEBI-47.1: each list is for one model, a brush has its contents, and its box is six planes
// more
#[test]
fn a_map_lists_brushes_for_each_model() {
    let wedge = Listed {
        planes: vec![([1.0, 0.0, 0.0], 8.0)],
        contents: WATER,
        ..Listed::default()
    };
    let lump = [list(1, &[wedge]), list(0, &[Listed::default()])].concat();
    let found = read(lump);
    let at = |model: usize, x: f32| found[&model].contents_at(Vec3::new(x, 8.0, 8.0));
    assert_eq!([at(0, 7.0), at(0, 9.0)], [Contents::SOLID; 2]);
    assert_eq!([at(1, 7.0), at(1, 9.0)], [Contents::WATER, Contents::EMPTY]);
    assert_eq!([at(0, 17.0), at(0, -1.0)], [Contents::EMPTY; 2]);
}

// spec FTEBI-47.2: where reading ends
#[test]
fn a_list_that_is_wrong_ends_the_reading() {
    let good = list(0, &[Listed::default()]);
    let models = |lump: Vec<u8>| read(lump).into_keys().collect::<Vec<_>>();
    let none = Vec::<usize>::new();
    let mut versioned = list(1, &[Listed::default()]);
    versioned[0] = 2;
    assert_eq!(models([good.clone(), versioned].concat()), [0]);
    let unknown = list(2, &[Listed::default()]);
    assert_eq!(models([unknown, good.clone()].concat()), none);
    let mut long = good.clone();
    long[12] = 9;
    assert_eq!(models(long), none);
    assert_eq!(models([good.as_slice(), &[1, 0, 0]].concat()), [0]);
    assert_eq!(models(Vec::new()), none);
    assert_eq!(models(list(0, &[])), [0], "a list may be empty");

    // The brush has more planes than its list says.
    let mut broken = list(
        0,
        &[Listed {
            planes: vec![([1.0, 0.0, 0.0], 8.0)],
            ..Listed::default()
        }],
    );
    broken[LIST_HEAD + BRUSH_HEAD - 2] = 2;
    let found = read([broken, list(1, &[Listed::default()])].concat());
    assert_eq!(found.keys().collect::<Vec<_>>(), [&0]);
    assert_eq!(
        found[&0].contents_at(Vec3::splat(8.0)),
        Contents::EMPTY,
        "a list that breaks off has no brushes"
    );
}

// spec FTEBI-47.1: the lump is of the map's extended part
#[test]
fn a_map_without_the_lump_lists_nothing() {
    let around = [Bounds::at(Vec3::ZERO)];
    assert!(Solids::listed(&[], &around).is_empty());
    assert!(Solids::listed(&[0; HEADER], &around).is_empty());
    let other = Bspx::read(&listed_brushes(vec![1]));
    assert_eq!(other.names().collect::<Vec<_>>(), [b"BRUSHLIST"]);
}

// spec FTEBI-47.3: a mover of any size stops where its box meets the brush, a 32nd before it
#[test]
fn a_mover_of_any_size_is_stopped() {
    let solids = one(Listed::default());
    let gap = 1.0 / 32.0;
    let ends = |size, expected: f32| {
        let end = along(&solids, 8.0, size, MoverShape::Box);
        assert!(is_near(end, expected + gap), "{end} and not {expected}");
    };
    ends(point(), 16.0);
    ends(Bounds::new(Vec3::splat(-3.0), Vec3::splat(5.0)), 19.0);
    ends(Bounds::new(Vec3::splat(-40.0), Vec3::splat(40.0)), 56.0);
    // Past its top and its side.
    assert!(is_near(along(&solids, 17.0, point(), MoverShape::Box), 0.0));
    let small = Bounds::new(Vec3::splat(-3.0), Vec3::splat(3.0));
    assert!(is_near(along(&solids, 20.0, small, MoverShape::Box), 0.0));
}

// spec FTEBI-47.3: a capsule's round end meets a slope sooner than its box does not
#[test]
fn a_capsule_has_round_ends() {
    let slope = 0.5_f32.sqrt();
    let solids = one(Listed {
        planes: vec![([slope, 0.0, slope], 16.0 * slope)],
        ..Listed::default()
    });
    let size = Bounds::new(Vec3::new(-4.0, -4.0, -12.0), Vec3::new(4.0, 4.0, 12.0));
    let boxed = along(&solids, 20.0, size, MoverShape::Box);
    let round = along(&solids, 20.0, size, MoverShape::Capsule);
    assert!(round < boxed, "{round} is not past {boxed}");
    // The middle of its lower end is 8 down and has to be 4 from the slope, a 32nd more away.
    let expected = 16.0 - 20.0 + 8.0 + (4.0 + 1.0 / 32.0) / slope;
    assert!(is_near(round, expected), "{round} and not {expected}");
}

// spec FTEBI-47.3: what starts in a solid starts solid; what does not move is tested
#[test]
fn a_move_can_start_in_a_solid() {
    let solids = one(Listed::default());
    let stop = |start, end| {
        let impact = solids.stop(&moving(start, end, point()), None);
        (impact.trace.startsolid, impact.trace.allsolid)
    };
    let (inside, far) = ([8.0; 3], [8.0, 8.0, 100.0]);
    assert_eq!(stop(inside, far), (true, false));
    assert_eq!(stop(inside, [9.0; 3]), (true, true));
    assert_eq!(stop(inside, inside), (true, true));
    assert_eq!(stop(far, far), (false, false));
    let water = one(Listed {
        contents: WATER,
        ..Listed::default()
    });
    let impact = water.stop(&moving(far, inside, point()), None);
    assert!(is_near(impact.trace.fraction, 1.0), "water stops nothing");
}

// spec FTEBI-47.4: a triangle is solid behind its face and nowhere for a point; the sides of its box
// stop a box at its sharp edge
#[test]
fn a_triangle_is_solid_behind_its_face() {
    let corners = [[0.0, 0.0, 0.0], [16.0, 0.0, 0.0], [0.0, 16.0, 0.0]].map(Vec3::from);
    let triangle = Triangle(corners);
    let bounds = Bounds::around(&corners).unwrap();
    let solid = Solid {
        bounds,
        contents: Contents::SOLID,
        form: Form::Triangle(triangle),
    };
    let up = triangle.planes()[0].normal.z();
    let solids = Solids::new(vec![solid], bounds);
    let is_in = |depth: f32| {
        let place = [4.0, 4.0, -up * depth];
        let impact = solids.stop(&moving(place, place, point()), None);
        impact.trace.startsolid
    };
    assert_eq!([is_in(-0.5), is_in(0.5), is_in(4.5)], [false, true, false]);
    let behind = Vec3::new(4.0, 4.0, -up);
    assert_eq!(solids.contents_at(behind), Contents::EMPTY);

    // Along the diagonal at the corner on the x axis, whose planes meet far outside of its box.
    let small = Bounds::new(Vec3::splat(-4.0), Vec3::splat(4.0));
    let height = -up * 2.0;
    let impact = solids.stop(
        &moving([60.0, -3.0, height], [0.0, -3.0, height], small),
        None,
    );
    let end = impact.trace.endpos.x();
    assert!(is_near(end, 20.0 + 1.0 / 32.0), "{end}");
}

/// A box of 8 at each of `places`.
fn boxes(places: &[[f32; 3]]) -> Vec<Listed> {
    let brush = |low: &[f32; 3]| Listed {
        low: *low,
        high: low.map(|part| part + 8.0),
        ..Listed::default()
    };
    places.iter().map(brush).collect()
}

/// The root of the tree of boxes at `places`, and along its axis the boxes' least corners in the
/// order that a search looks at them.
fn tree_of(places: &[[f32; 3]]) -> (Option<Axis>, Vec<f32>) {
    fn order(tree: &Solids, at: usize, axis: Axis, found: &mut Vec<f32>) {
        match &tree.nodes[at] {
            Node::Solid(solid) => found.push(solid.bounds.mins()[axis]),
            Node::List(children) => children.clone().for_each(|n| order(tree, n, axis, found)),
            Node::Halves { first, .. } => {
                order(tree, *first, axis, found);
                order(tree, *first + 1, axis, found);
            }
        }
    }
    let tree = read(list(0, &boxes(places))).remove(&0).unwrap();
    let axis = match &tree.nodes[0] {
        Node::Halves { axis, .. } => Some(*axis),
        Node::Solid(_) | Node::List(_) => None,
    };
    let mut found = Vec::new();
    order(&tree, 0, axis.unwrap_or(Axis::X), &mut found);
    (axis, found)
}

// spec FTEBI-47.5: fewer than 8 stay as they are listed, and 8 are divided in halves by the middles
// of their boxes, along the axis that has the most of them wholly before the middle
#[test]
fn eight_solids_are_divided_along_an_axis() {
    let listed = [48.0, 0.0, 32.0, 16.0, 56.0, 8.0, 40.0, 24.0];
    let along = |parts: [f32; 3]| listed.map(|at| parts.map(|part| part * at - 20.0));
    let (axis, found) = tree_of(&along([1.0, 0.0, 0.0])[..7]);
    assert_eq!(axis, None);
    assert_eq!(
        found,
        listed[..7].iter().map(|at| at - 20.0).collect::<Vec<_>>()
    );
    for (parts, expected) in [
        ([1.0, 0.0, 0.0], Axis::X),
        ([0.0, 1.0, 0.0], Axis::Y),
        ([0.0, 0.0, 1.0], Axis::Z),
        // Of two that are as good, the later.
        ([1.0, 1.0, 0.0], Axis::Y),
        ([0.0, 1.0, 1.0], Axis::Z),
        ([1.0, 0.0, 1.0], Axis::Z),
    ] {
        let (axis, found) = tree_of(&along(parts));
        assert_eq!(axis, Some(expected), "{parts:?}");
        let halves = found.split_at(4);
        let most = halves.0.iter().copied().fold(f32::MIN, f32::max);
        let least = halves.1.iter().copied().fold(f32::MAX, f32::min);
        assert_eq!((most, least), (4.0, 12.0), "{parts:?}");
    }
    // A box that ends at the middle is not before it, so x has 3 as y does.
    let x = [0.0, 8.0, 16.0, 24.0, 40.0, 48.0, 56.0, 56.0];
    let y = [0.0, 8.0, 16.0, 40.0, 40.0, 48.0, 56.0, 56.0];
    let places = core::array::from_fn::<_, 8, _>(|n| [x[n], y[n], 0.0]);
    assert_eq!(tree_of(&places).0, Some(Axis::Y));
}

// spec FTEBI-47.5: boxes of different sizes are in the order of their middles
#[test]
fn solids_are_divided_by_their_middles() {
    // The wide one starts first and has the fifth middle, so it goes to the second half.
    let mut brushes = boxes(&[10.0, 20.0, 30.0, 40.0, 60.0, 70.0, 80.0].map(|x| [x, 0.0, 0.0]));
    brushes.push(Listed {
        low: [0.0; 3],
        high: [100.0, 8.0, 8.0],
        ..Listed::default()
    });
    let tree = read(list(0, &brushes)).remove(&0).unwrap();
    let Node::Halves { axis, reach, .. } = &tree.nodes[0] else {
        panic!("eight are divided");
    };
    assert_eq!((*axis, *reach), (Axis::X, [(9.0, 49.0), (-1.0, 101.0)]));
}

fn place() -> impl Strategy<Value = [f32; 3]> {
    let part = (-100_i16..100).prop_map(f32::from);
    [part.clone(), part.clone(), part]
}

/// Moves past boxes at `places`, in a tree, end as the nearest of them alone ends each: a box's, a
/// capsule's, and those of both that stand still. Two can be as far off with different fractions,
/// since each is a 32nd short along its own plane: the move then has the fraction of one of them.
fn check_tree(places: &[[f32; 3]], start: [f32; 3], end: [f32; 3], wide: f32) {
    let brushes = boxes(places);
    let tree = read(list(0, &brushes)).remove(&0).unwrap();
    let each: Vec<_> = brushes.into_iter().map(one).collect();
    let boxed = (MoverShape::Box, Vec3::splat(wide));
    let round = (MoverShape::Capsule, Vec3::new(wide, wide, wide * 2.0));
    for ((shape, half), end) in [(boxed, end), (round, end), (boxed, start), (round, start)] {
        let movement = Movement {
            shape,
            ..moving(start, end, Bounds::new(-half, half))
        };
        let all = tree.passage(&movement, None);
        let each = each.iter().map(|one| one.passage(&movement, None));
        let each: Vec<_> = each.collect();
        let starts_solid = |passage: &Passage| passage.impact.trace.startsolid;
        assert_eq!(starts_solid(&all), each.iter().any(starts_solid));
        let truth = each.iter().map(|one| one.truth).fold(1.0, f32::min);
        assert!(is_near(all.truth, truth), "{} and not {truth}", all.truth);
        assert!(
            (each.iter()).any(|one| is_near(one.truth, truth) && is_near(one.near, all.near)),
            "no solid at {truth} stops the move at {}",
            all.near
        );
    }
    let is_in = places
        .iter()
        .any(|low| (low.iter().zip(start)).all(|(low, at)| (*low..=*low + 8.0).contains(&at)));
    assert_eq!(tree.contents_at(start.into()) == Contents::SOLID, is_in);
}

// spec FTEBI-47.3: a mover is where its box's middle is, whatever the box's corners are
#[test]
fn a_mover_is_around_the_middle_of_its_box() {
    let solids = one(Listed::default());
    let half = Vec3::new(4.0, 4.0, 12.0);
    for shape in [MoverShape::Box, MoverShape::Capsule] {
        let centred = along(&solids, 26.0, Bounds::new(-half, half), shape);
        let up = Vec3::new(0.0, 0.0, 30.0);
        let raised = along(&solids, -4.0, Bounds::new(up - half, up + half), shape);
        assert!(
            centred > 16.0 && is_near(centred, raised),
            "{centred} {raised}"
        );
    }
}

// spec FTEBI-47.3: what touches a face is in the solid, unless it goes away from another
#[test]
fn a_move_along_a_face() {
    let solids = one(Listed::default());
    let trace = |start, end| solids.stop(&moving(start, end, point()), None).trace;
    let on_top = [8.0, 8.0, 16.0];
    let up = trace(on_top, [8.0, 8.0, 32.0]);
    assert!(
        up.startsolid && !up.allsolid,
        "it starts on the face: {up:?}"
    );
    let out = trace([8.0; 3], on_top);
    assert!(
        out.startsolid && out.allsolid,
        "it ends on the face: {out:?}"
    );
    let still = trace(on_top, on_top);
    assert!(
        still.startsolid && still.allsolid,
        "it stays on the face: {still:?}"
    );
}

// spec FTEBI-47.3: a capsule that rises meets what is above it with its upper end
#[test]
fn a_capsule_meets_a_ceiling_with_its_top() {
    let solids = one(Listed::default());
    // 20 above its middle and 12 below it, which its box's own middle makes 16 each way.
    let size = Bounds::new(Vec3::new(-4.0, -4.0, -12.0), Vec3::new(4.0, 4.0, 20.0));
    let movement = Movement {
        shape: MoverShape::Capsule,
        ..moving([8.0, 8.0, -100.0], [8.0, 8.0, 0.0], size)
    };
    let end = solids.stop(&movement, None).trace.endpos.z();
    assert!(is_near(end, -20.0 - 1.0 / 32.0), "{end}");
}

// spec FTEBI-47.1: a point in two brushes has the contents of both
#[test]
fn a_point_in_two_brushes_has_both_contents() {
    let water = Listed {
        contents: WATER,
        high: [32.0; 3],
        ..Listed::default()
    };
    let solids = read(list(0, &[Listed::default(), water]))
        .remove(&0)
        .unwrap();
    let at = |x: f32| solids.contents_at(Vec3::new(x, 8.0, 8.0));
    assert_eq!(at(8.0), Contents::SOLID | Contents::WATER);
    assert_eq!(at(20.0), Contents::WATER);
}

// spec FTEBI-47.3: a move into an edge stops at the first of its two planes
#[test]
fn a_move_into_an_edge_meets_its_first_plane() {
    let slopes = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    for (first, second) in [(slopes[0], slopes[1]), (slopes[1], slopes[0])] {
        let solids = one(Listed {
            planes: vec![(first, 12.0), (second, 12.0)],
            ..Listed::default()
        });
        let movement = moving([20.0, 8.0, 20.0], [4.0, 8.0, 4.0], point());
        let trace = solids.stop(&movement, None).trace;
        assert!(is_near(trace.endpos.x(), 12.0 + 1.0 / 32.0));
        assert_eq!(trace.plane.normal.get(), first);
    }
}

// spec FTEBI-47.5: two brushes that are as far off, whose fractions differ
#[test]
fn brushes_as_far_off_as_each_other() {
    let places = [
        [-42.0, 12.0, -26.0],
        [-42.0, 0.0, -68.0],
        [0.0, -2.0, 0.0],
        [0.0, 0.0, 0.0],
        [-54.0, -2.0, 0.0],
        [0.0, 0.0, 0.0],
        [0.0, -2.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, -53.0],
        [0.0, -1.0, 0.0],
    ];
    check_tree(&places, [-74.0, 12.0, -40.0], [-29.0, 0.0, -49.0], 17.0);
}

proptest! {
    // spec FTEBI-47.5: the tree finds what each solid on its own does
    #[test]
    fn the_tree_misses_nothing(
        places in prop::collection::vec(place(), 1..60),
        (start, end) in (place(), place()),
        wide in 0_u8..20,
    ) {
        check_tree(&places, start, end, f32::from(wide));
    }
}
