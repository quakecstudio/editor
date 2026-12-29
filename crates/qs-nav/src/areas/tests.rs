// SPDX-License-Identifier: GPL-3.0-or-later

//! The areas of rooms compiled for each test.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    reason = "test code: a failed unwrap or index is a failed test, and heights are exact"
)]

use std::collections::{BTreeMap, BTreeSet};

use qs_bsp::{Bsp, BspLoader};
use qs_map::{Brush, Entity, Item, MapFile, Surface, TexDef};
use qs_sim::Motion;
use qs_sim::collision::HullSet;
use qs_units::{Axis, Bounds, DBounds, DVec3, Vec3};

use super::{Areas, CONTENTS_SOLID, Floor, NavError, PlaceId};
use crate::moving::ground::{Ground, TOUCH_BELOW};
use crate::reachability::TravelType;

/// Half a room's length and width, its height, and how thick its walls are.
const LONG: f64 = 256.0;
const HIGH: f64 = 256.0;
const WALL: f64 = 16.0;
/// A player's origin over the floor it stands on.
const STANDS: f32 = 24.0;

fn rock() -> Surface {
    Surface {
        texture: b"rock".to_vec(),
        texdef: TexDef::Standard {
            shift: [0.0; 2],
            rotate: 0.0,
            scale: [1.0; 2],
        },
    }
}

pub(crate) fn cuboid(min: [f64; 3], max: [f64; 3]) -> Brush {
    let bounds = DBounds::new(DVec3::from_array(min), DVec3::from_array(max));
    Brush::cuboid(bounds, &rock()).unwrap()
}

/// A sealed room with `floor` in it over a void 256 deep, compiled.
fn room(floor: Vec<Brush>) -> Vec<u8> {
    let (out, low) = (LONG + WALL, -HIGH);
    let mut brushes = vec![
        cuboid([-out, -out, low - WALL], [out, out, low]),
        cuboid([-out, -out, HIGH], [out, out, HIGH + WALL]),
        cuboid([-out, -out, low], [-LONG, out, HIGH]),
        cuboid([LONG, -out, low], [out, out, HIGH]),
        cuboid([-LONG, -out, low], [LONG, -LONG, HIGH]),
        cuboid([-LONG, LONG, low], [LONG, out, HIGH]),
    ];
    brushes.extend(floor);
    let entity = |classname: &str, brushes: Vec<Brush>| {
        let mut entity = Entity::new();
        entity.set(b"classname", classname.as_bytes()).unwrap();
        entity.items.extend(brushes.into_iter().map(Item::Brush));
        entity
    };
    let mut start = entity("info_player_start", Vec::new());
    start.set(b"origin", b"-200 0 64").unwrap();
    let mut map = MapFile::new();
    map.push_entity(entity("worldspawn", brushes));
    map.push_entity(start);
    qs_map_bsp::Compiler::default()
        .compile(&map.to_bytes(), None)
        .unwrap()
        .bsp
}

pub(crate) fn areas(floor: Vec<Brush>) -> Areas {
    Areas::of(&Bsp::read(&room(floor), BspLoader::default()).unwrap()).unwrap()
}

/// A floor from `west` to `east` whose top is at `top`.
pub(crate) fn slab(west: f64, east: f64, top: f64) -> Brush {
    cuboid([west, -LONG, -HIGH], [east, LONG, top])
}

/// The height of the floor under `point`, if one of `floors` is there.
fn stand_point(floors: &[Floor], point: [f64; 2]) -> Vec<f64> {
    let [x, y] = point;
    let mut heights: Vec<f64> = floors
        .iter()
        .filter(|floor| {
            let next = floor.corners.iter().cycle().skip(1);
            let turns: Vec<f64> = floor
                .corners
                .iter()
                .zip(next)
                .map(|(a, b)| (b.x() - a.x()) * (y - a.y()) - (b.y() - a.y()) * (x - a.x()))
                .collect();
            turns.iter().all(|&turn| turn >= 0.0) || turns.iter().all(|&turn| turn <= 0.0)
        })
        .map(|floor| floor.corners[0].z())
        .collect();
    heights.sort_by(f64::total_cmp);
    heights.dedup_by(|a, b| (*a - *b).abs() < 0.1);
    heights
}

// spec NAV-2.11: two floors that share a part of an edge are joined by a walk each way, though none of
// the points along either edge is on that part. The two floors are those of id's `e2m7` at a gate, moved
// to the middle of a room.
#[test]
fn floors_that_share_a_part_of_an_edge_are_joined_by_walks() {
    let mut level = areas(vec![slab(-LONG, LONG, 0.0)]);
    let height = f64::from(STANDS);
    let area = level.floors[0].area;
    let floor = |corners: [[f64; 2]; 3]| Floor {
        area,
        corners: corners.map(|[x, y]| DVec3::new(x, y, height)).to_vec(),
    };
    level.floors = vec![
        floor([[68.0, -88.0], [68.0, 0.0], [-20.0, 0.0]]),
        floor([[-68.0, 88.0], [-68.0, 0.0], [20.0, 0.0]]),
    ];
    level.floors_of = vec![Vec::new(); level.areas.count];
    level.floors_of[area.index()] = vec![PlaceId(0), PlaceId(1)];
    let walks: Vec<_> = level
        .reachabilities(&Motion::DECLARED)
        .into_iter()
        .filter(|reach| reach.travel_type == TravelType::Walk)
        .collect();
    for (from, to) in [(PlaceId(0), PlaceId(1)), (PlaceId(1), PlaceId(0))] {
        let walk = walks.iter().find(|walk| (walk.from, walk.to) == (from, to));
        assert!(
            walk.is_some_and(|walk| walk.start.x().abs() < 20.0),
            "{from:?} to {to:?}: {walks:?}"
        );
    }
}

// spec NAV-1.1, NAV-1.2: a point where a player's box fits is in an area, one where it would be in
// the floor or a wall in none, though the point itself is in the open
#[test]
fn a_point_is_in_an_area_where_the_player_fits() {
    let areas = areas(vec![slab(-LONG, LONG, 0.0)]);
    assert!(!areas.is_empty() && areas.len() < 40, "{}", areas.len());
    assert!(areas.at(Vec3::new(0.0, 0.0, STANDS + 1.0)).is_some());
    assert_eq!(areas.at(Vec3::new(0.0, 0.0, STANDS - 1.0)), None, "feet");
    assert_eq!(areas.at(Vec3::new(250.0, 0.0, 64.0)), None, "by a wall");
    assert_eq!(areas.at(Vec3::new(0.0, 0.0, 250.0)), None, "head");
}

// spec NAV-1.1: each area is convex, so the middle of any two points of one is in it too, and the
// areas agree with `SV_HullPointContents` on what is solid
#[test]
fn an_area_is_convex_and_solid_is_the_hulls() {
    let bytes = room(vec![slab(-LONG, 0.0, 0.0), slab(64.0, LONG, 40.0)]);
    let bsp = Bsp::read(&bytes, BspLoader::default()).unwrap();
    let areas = Areas::of(&bsp).unwrap();
    let hulls = HullSet::new(&bsp);
    let heads: Vec<i32> = bsp.models[0].headnode.to_vec();
    let mut points = Vec::new();
    for x in (-240..=240).step_by(24) {
        for y in (-240..=240).step_by(48) {
            for z in (-240..=240).step_by(20) {
                let [x, y, z] = [x, y, z].map(|part: i16| f32::from(part) + 0.5);
                points.push(Vec3::new(x, y, z));
            }
        }
    }
    let mut inside = 0;
    for &point in &points {
        let contents = hulls
            .hull(1, &heads)
            .point_contents(heads[1], point)
            .unwrap();
        assert_eq!(
            areas.at(point).is_none(),
            contents == CONTENTS_SOLID,
            "{point:?}"
        );
        inside += usize::from(areas.at(point).is_some());
    }
    assert!(inside > 500 && inside < points.len(), "{inside}");
    for (a, b) in points.iter().zip(points.iter().skip(7)) {
        if areas.at(*a).is_some() && areas.at(*a) == areas.at(*b) {
            assert_eq!(areas.at(a.midpoint(*b)), areas.at(*a), "{a:?} {b:?}");
        }
    }
}

// spec NAV-1.3: a floor is where a player's origin is as it stands: 24 over the ground, on a step
// and at the bottom of a pit too, and there is none on a wall's top that the player cannot get to
#[test]
fn a_floor_is_where_the_player_stands() {
    let areas = areas(vec![slab(-LONG, 0.0, 0.0), slab(100.0, LONG, 16.0)]);
    let floors = areas.floors();
    assert_eq!(stand_point(floors, [-100.0, 0.0]), [24.0]);
    assert_eq!(stand_point(floors, [200.0, 0.0]), [40.0], "on the step");
    assert_eq!(
        stand_point(floors, [50.0, 0.0]),
        [24.0 - HIGH],
        "in the pit"
    );
    for floor in floors {
        assert!(floor.area.index() < areas.len());
        assert!(floor.corners.len() >= 3);
        assert!(
            floor.corners.iter().all(|corner| corner.x().abs() <= LONG),
            "{floor:?}"
        );
    }
}

/// A ramp from x 0 at height 0 up to `height` at x 128, as wide as the room.
fn ramp(height: f64) -> Brush {
    let mut brush = cuboid([0.0, -LONG, -HIGH], [128.0, LONG, height]);
    for face in &mut brush.faces {
        let [a, b, c] = face.points();
        if [a, b, c].iter().all(|point| point.z() == height) {
            // The top, its points in the order they were in, brought down to 0 at x 0.
            let points = [a, b, c].map(|at| at.with(Axis::Z, at.x() / 128.0 * height));
            face.set(points, b"rock", rock().texdef).unwrap();
        }
    }
    brush
}

// spec NAV-1.3: a slope of 45 degrees, whose normal points up by 0.71, is a floor, and one of 50,
// by 0.64, is none
#[test]
fn a_slope_too_steep_to_stand_on_is_no_floor() {
    for (height, stands) in [(127.0, true), (152.5, false)] {
        let areas = areas(vec![
            slab(-LONG, 0.0, 0.0),
            ramp(height),
            slab(128.0, LONG, height),
        ]);
        let sloped = areas.floors().iter().any(|floor| {
            let heights = floor.corners.iter().map(|corner| corner.z());
            let (low, high) = heights.fold((f64::MAX, f64::MIN), |(low, high), z| {
                (low.min(z), high.max(z))
            });
            high - low > 60.0
        });
        assert_eq!(sloped, stands, "{height} up in 128");
    }
}

// spec NAV-1.6, NAV-1.7: the floors on the two sides of a pit are two, though the air over both is
// one area; a player stands on the one under it, and on none over the pit
#[test]
fn a_player_place_at_the_floor_under_it() {
    let areas = areas(vec![slab(-LONG, -40.0, 0.0), slab(60.0, LONG, 0.0)]);
    let point = |x: f32| Vec3::new(x, 0.0, STANDS + 8.0);
    assert_eq!(areas.at(point(-100.0)), areas.at(point(100.0)), "one area");
    let (west, east) = (areas.place_at(point(-100.0)), areas.place_at(point(100.0)));
    assert!(west.is_some() && east.is_some() && west != east);
    assert_eq!(areas.place_at(point(10.0)), None, "over the pit");
    assert_eq!(areas.place_at(point(-200.0)), west, "all along it");
    let high = Vec3::new(-100.0, 0.0, STANDS + 30.0);
    assert_eq!(areas.place_at(high), None, "in the air");
    let floor = areas.floor(west.unwrap()).unwrap();
    assert!(floor.corners.iter().all(|corner| corner.x() < 0.0));
    let named = areas.named_floors().find(|(id, _)| Some(*id) == west);
    assert_eq!(named.map(|(_, named)| named), Some(floor));
}

// spec NAV-1.4: a player falls to the first solid under it, and nowhere from a point in solid or
// when that is farther down than asked
#[test]
fn a_player_falls_to_the_first_solid_under_it() {
    let areas = areas(vec![slab(-LONG, 0.0, 0.0)]);
    let lands = |x: f32, most: f32| areas.floor_under(Vec3::new(x, 0.0, 200.0), most);
    assert_eq!(lands(-100.0, 1000.0), Some(STANDS));
    assert_eq!(lands(-100.0, 100.0), None, "too far down");
    assert_eq!(lands(100.0, 1000.0), Some(STANDS - 256.0), "in the pit");
    let inside = Vec3::new(-100.0, 0.0, 0.0);
    assert_eq!(areas.floor_under(inside, 1000.0), None, "in the floor");
}

// spec NAV-1.5: a map with no model has no areas, nor one whose clipnodes come round again or name
// a plane that is not there
#[test]
fn a_map_whose_clipnodes_are_no_tree_is_refused() {
    let bytes = room(vec![slab(-LONG, LONG, 0.0)]);
    let read = || Bsp::read(&bytes, BspLoader::default()).unwrap();
    let head = usize::try_from(read().models[0].headnode[1]).unwrap();
    let mut empty = read();
    empty.models.clear();
    assert_eq!(Areas::of(&empty).unwrap_err(), NavError::NoHull);
    let mut round = read();
    round.clipnodes[head].children = [i32::try_from(head).unwrap(); 2];
    assert_eq!(Areas::of(&round).unwrap_err(), NavError::BadNode);
    let mut lost = read();
    lost.clipnodes[head].planenum = i32::MAX;
    assert_eq!(Areas::of(&lost).unwrap_err(), NavError::BadNode);
    let mut past = read();
    past.clipnodes[head].children = [i32::MAX; 2];
    assert_eq!(Areas::of(&past).unwrap_err(), NavError::BadNode);
}

// spec NAV-6.4: a button flush with a wall is pressed from where it stops the player, not the wall,
// though that is no more than 4 units wide
#[test]
fn a_button_flush_with_a_wall_is_pressed_from_before_its_middle() {
    for half in [18.0_f32, 20.0, 22.0, 24.0, 40.0] {
        // A niche in the face of a wall at y 0, with the button in it up to that face.
        let wide = f64::from(half);
        let areas = areas(vec![
            slab(-LONG, LONG, 0.0),
            cuboid([-LONG, 0.0, 0.0], [-wide, 32.0, 128.0]),
            cuboid([wide, 0.0, 0.0], [LONG, 32.0, 128.0]),
            cuboid([-wide, 24.0, 0.0], [wide, 32.0, 128.0]),
        ]);
        let button = Bounds::new(Vec3::new(-half, 0.0, 16.0), Vec3::new(half, 24.0, 64.0));
        let before = |x: f32| areas.is_open_into(button, Vec3::new(x, -17.0, STANDS));
        let free = half - 16.0;
        assert!(before(0.0) && before(1.0 - free) && before(free - 1.0));
        assert!(!before(-free - 1.0) && !before(free + 1.0), "{half}");

        let from = Ground::new(&areas, Vec::new()).push_points(button, TOUCH_BELOW);
        let is_before = |at: &Vec3| at.x().abs() <= 2.0;
        assert!(!from.is_empty() && from.values().all(is_before), "{half}");
    }
}

// spec NAV-6.4: the step up to a door is no wall, so the door is pressed from before the step
#[test]
fn a_door_over_a_step_is_pressed_from_before_the_step() {
    let areas = areas(vec![
        slab(-LONG, LONG, 0.0),
        cuboid([-LONG, 0.0, 0.0], [LONG, 32.0, 18.0]),
    ]);
    let door = Bounds::new(Vec3::new(-32.0, 1.0, 18.0), Vec3::new(32.0, 9.0, 128.0));
    // A floor's height may be a rounding error under what the map says.
    for height in [STANDS, STANDS - 0.001] {
        assert!(areas.is_open_into(door, Vec3::new(0.0, -17.0, height)));
    }
}

// spec NAV-6.4: a panel over a sill that no player steps on is pressed as well as may be: from
// before its middle, though the wall under it stops the player at every point
#[test]
fn an_entity_that_the_wall_is_before_everywhere_is_pressed_from_its_middle() {
    let areas = areas(vec![
        slab(-LONG, LONG, 0.0),
        cuboid([-LONG, 0.0, 0.0], [LONG, 32.0, 128.0]),
    ]);
    let ground = Ground::new(&areas, Vec::new());
    let panel = Bounds::new(Vec3::new(-128.0, 0.0, 16.0), Vec3::new(128.0, 16.0, 64.0));
    let from = ground.push_points(panel, TOUCH_BELOW);
    assert_eq!(from, ground.touch_points(panel, TOUCH_BELOW));
    assert!(from.values().any(|at| at.x().abs() < 12.0), "{from:?}");
}

// spec NAV-6.3: an item on a ledge is taken from the floor below too, where its wall stops a player
#[test]
fn an_item_on_a_ledge_is_touched_from_below_too() {
    let areas = areas(vec![
        slab(-LONG, LONG, 0.0),
        cuboid([-LONG, 0.0, 0.0], [LONG, LONG, 40.0]),
    ]);
    let ground = Ground::new(&areas, Vec::new());
    let item = Bounds::new(Vec3::new(-16.0, 0.0, 40.0), Vec3::new(16.0, 32.0, 96.0));
    let heights = |from: BTreeMap<PlaceId, Vec3>| {
        from.into_values()
            .map(|at| at.z() > 40.0)
            .collect::<BTreeSet<_>>()
    };
    let both = BTreeSet::from([false, true]);
    assert_eq!(heights(ground.touch_points(item, TOUCH_BELOW)), both);
    assert_eq!(
        heights(ground.push_points(item, TOUCH_BELOW)),
        BTreeSet::from([true])
    );
}
