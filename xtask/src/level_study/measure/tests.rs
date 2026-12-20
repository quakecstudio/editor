// SPDX-License-Identifier: GPL-3.0-or-later

//! The level study's measures on known answers: faces of each heading, centiles, a line's
//! spread, entities on each skill, and small compiled maps whose rooms and passages are known
//! by how they are built.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    reason = "test code: a failed unwrap or index is a failed test, and the answers are exact"
)]

use qs_bsp::BspLoader;
use qs_map::{Brush, Entity, Item, MapFile, Surface, TexDef};
use qs_map_gen::{
    Arch, Door, KIT_WALL, PassageKit, RoomKit, RoomShape, Side, Textures, WallLights,
};
use qs_map_vis::{Mode, Vis};
use qs_units::{DBounds, DVec3};

use super::*;

/// A box of air: its least and its most corner.
type Air = ([f64; 3], [f64; 3]);

/// How thick the rock around the air is.
const ROCK: f64 = 32.0;
/// How high a room is.
const ROOM_HIGH: f64 = 256.0;
/// How high a passage is.
const PASSAGE_HIGH: f64 = 128.0;
/// Half a passage's width: 112 across, as the generator's.
const PASSAGE_HALF: f64 = 56.0;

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

/// The rock around `air`: every box of the grid its corners cut that no air holds, within
/// [`ROCK`] of the air's bounds.
fn hollow(air: &[Air]) -> Vec<Brush> {
    let cuts = |axis: usize| {
        let mut values: Vec<f64> = air
            .iter()
            .flat_map(|(lo, hi)| [lo[axis], hi[axis]])
            .collect();
        let least = values.iter().copied().fold(f64::INFINITY, f64::min);
        let most = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        values.extend([least - ROCK, most + ROCK]);
        values.sort_by(f64::total_cmp);
        values.dedup();
        values
    };
    let [xs, ys, zs] = [cuts(0), cuts(1), cuts(2)];
    let mut brushes = Vec::new();
    for x in xs.windows(2) {
        for y in ys.windows(2) {
            for z in zs.windows(2) {
                let middle = [
                    (x[0] + x[1]) / 2.0,
                    (y[0] + y[1]) / 2.0,
                    (z[0] + z[1]) / 2.0,
                ];
                let open = air.iter().any(|(lo, hi)| {
                    (0..3).all(|axis| lo[axis] < middle[axis] && middle[axis] < hi[axis])
                });
                if !open {
                    let min = [x[0], y[0], z[0]];
                    let max = [x[1], y[1], z[1]];
                    brushes.push(
                        Brush::cuboid(
                            DBounds::new(DVec3::from_array(min), DVec3::from_array(max)),
                            &rock(),
                        )
                        .unwrap(),
                    );
                }
            }
        }
    }
    brushes
}

/// A room [`ROOM_HIGH`] high on the floor at 0, from `min` to `max` on the floor's plane.
fn room(min: [f64; 2], max: [f64; 2]) -> Air {
    ([min[0], min[1], 0.0], [max[0], max[1], ROOM_HIGH])
}

/// A passage [`PASSAGE_HIGH`] high and 112 wide, from `from` to `to` along an axis.
fn passage(from: [f64; 2], to: [f64; 2]) -> Air {
    let [lx, hx] = [from[0].min(to[0]), from[0].max(to[0])];
    let [ly, hy] = [from[1].min(to[1]), from[1].max(to[1])];
    let (x, y) = if ly == hy {
        ([lx, hx], [ly - PASSAGE_HALF, hy + PASSAGE_HALF])
    } else {
        ([lx - PASSAGE_HALF, hx + PASSAGE_HALF], [ly, hy])
    };
    ([x[0], y[0], 0.0], [x[1], y[1], PASSAGE_HIGH])
}

/// A test level: its air, its start and the entities listed before the start.
struct Plan {
    /// The boxes of air, hollowed from the rock.
    air: Vec<Air>,
    /// Where the `info_player_start` stands on the floor's plane, if the level has one.
    start: Option<[f64; 2]>,
    /// Entities listed in the lump before the start.
    first: Vec<Entity>,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            air: Vec::new(),
            start: Some([-512.0, 0.0]),
            first: Vec::new(),
        }
    }
}

/// The level of `plan`, with a light in each room's middle, compiled with its visibility.
fn built(plan: Plan) -> Vec<u8> {
    let mut world = Entity::new();
    world.set(b"classname", b"worldspawn").unwrap();
    world
        .items
        .extend(hollow(&plan.air).into_iter().map(Item::Brush));
    let mut file = MapFile::new();
    file.push_entity(world);
    for entity in plan.first {
        file.push_entity(entity);
    }
    let mut point = |class: &[u8], [x, y]: [f64; 2], z: f64| {
        file.push_entity(point_entity(class, [x, y, z]));
    };
    if let Some(start) = plan.start {
        point(b"info_player_start", start, 24.0);
    }
    for (lo, hi) in &plan.air {
        if hi[2] >= ROOM_HIGH {
            point(
                b"light",
                [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0],
                128.0,
            );
        }
    }
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&file.to_bytes(), None)
        .unwrap();
    assert!(compiled.leak_trail.is_empty(), "the test map leaks");
    let portals = String::from_utf8(compiled.portal_file.unwrap()).unwrap();
    Vis::new(Mode::default())
        .run(&compiled.bsp, &portals)
        .unwrap()
}

/// An entity of `class` at `origin`.
fn point_entity(class: &[u8], [x, y, z]: [f64; 3]) -> Entity {
    let mut entity = Entity::new();
    entity.set(b"classname", class).unwrap();
    entity
        .set(b"origin", format!("{x} {y} {z}").as_bytes())
        .unwrap();
    entity
}

/// The level of `air` with its start at `start`.
fn level(air: &[Air], start: [f64; 2]) -> Vec<u8> {
    built(Plan {
        air: air.to_vec(),
        start: Some(start),
        ..Plan::default()
    })
}

/// The air of [`two_rooms`].
fn two_rooms_air() -> Vec<Air> {
    vec![
        room([-768.0, -256.0], [-256.0, 256.0]),
        passage([-256.0, 0.0], [256.0, 0.0]),
        room([256.0, -256.0], [768.0, 256.0]),
    ]
}

/// What the study measures of `bsp`.
fn measured(bsp: &[u8]) -> Level {
    Level::of(&Bsp::read(bsp, BspLoader::default()).unwrap(), Game::Quake)
}

/// Two rooms 512 square, 512 apart, joined by a straight passage 112 wide.
fn two_rooms() -> Vec<u8> {
    level(&two_rooms_air(), [-512.0, 0.0])
}

// No spec statement: L-241, a face is a wall along the axes, at 45 degrees or at another
// heading, or a floor or ceiling flat or sloped, by its normal
#[test]
fn a_face_counts_by_its_heading() {
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let (sin, cos) = 30.0_f64.to_radians().sin_cos();
    let mut walls = Walls::default();
    walls.add([1.0, 0.0, 0.0], 1.0);
    walls.add([0.0, -1.0, 0.0], 2.0);
    walls.add([half, half, 0.0], 4.0);
    walls.add([-half, half, 0.0], 8.0);
    walls.add([cos, sin, 0.0], 16.0);
    walls.add([0.0, 0.0, 1.0], 32.0);
    walls.add([0.6, 0.0, 0.8], 64.0);
    // Past 45 degrees from upright a slope is a wall, at its own heading.
    walls.add([0.8, 0.0, 0.6], 128.0);
    assert_eq!(walls.axis, 131.0);
    assert_eq!(walls.diagonal, 12.0);
    assert_eq!(walls.other, 16.0);
    assert_eq!(walls.flat, 32.0);
    assert_eq!(walls.sloped, 64.0);
    assert_eq!(
        walls.shares().unwrap(),
        [131.0 / 159.0, 12.0 / 159.0, 16.0 / 159.0, 64.0 / 96.0]
    );
}

// No spec statement: L-241, a polygon counts by its area, either way round, and a level with
// no walls or no floors has no shares
#[test]
fn a_polygon_counts_by_its_area() {
    let mut walls = Walls::default();
    walls.add_polygon(&[
        [0.0, 0.0, 0.0],
        [64.0, 0.0, 0.0],
        [64.0, 32.0, 0.0],
        [0.0, 32.0, 0.0],
    ]);
    walls.add_polygon(&[
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 16.0],
        [16.0, 16.0, 16.0],
        [16.0, 16.0, 0.0],
    ]);
    assert_eq!(walls.flat, 2048.0);
    assert!((walls.diagonal - 16.0 * 16.0 * std::f64::consts::SQRT_2).abs() < 1e-9);
    assert_eq!(walls.shares(), Some([0.0, 1.0, 0.0, 0.0]));
    // A polygon with no area adds nothing.
    walls.add_polygon(&[[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]]);
    walls.add_polygon(&[]);
    assert_eq!(walls.flat, 2048.0);
    assert_eq!(Walls::default().shares(), None);
    let only_walls = Walls {
        axis: 1.0,
        ..Walls::default()
    };
    assert_eq!(only_walls.shares(), None);
}

// No spec statement: L-241, a map source's faces count but those of tool textures
#[test]
fn a_map_source_leaves_out_its_tool_faces() {
    let mut world = Entity::new();
    world.set(b"classname", b"worldspawn").unwrap();
    world.items.push(Item::Brush(
        Brush::cuboid(DBounds::new(DVec3::splat(0.0), DVec3::splat(64.0)), &rock()).unwrap(),
    ));
    let clip = Surface {
        texture: b"CLIP".to_vec(),
        ..rock()
    };
    world.items.push(Item::Brush(
        Brush::cuboid(DBounds::new(DVec3::splat(0.0), DVec3::splat(64.0)), &clip).unwrap(),
    ));
    let mut file = MapFile::new();
    file.push_entity(world);
    let walls = Walls::of_map(&MapFile::parse(&file.to_bytes()).unwrap());
    assert_eq!(walls.axis, 4.0 * 64.0 * 64.0);
    assert_eq!(walls.flat, 2.0 * 64.0 * 64.0);
}

// No spec statement: L-241, a centile is the value that share of the way through, sorted, and
// none of nothing
#[test]
fn a_centile_is_a_value_that_far_through() {
    let mut values: Vec<f64> = (1..=10).rev().map(f64::from).collect();
    assert_eq!(centile(&mut values, 0.0), Some(1.0));
    assert_eq!(centile(&mut values, 0.9), Some(9.0));
    assert_eq!(centile(&mut values, 1.0), Some(10.0));
    assert_eq!(median(&mut [3.0, 1.0, 2.0]), Some(2.0));
    assert_eq!(median(&mut []), None);
}

// No spec statement: L-241, points along a line give its length and no spread, whatever its
// heading; a bend spreads them across
#[test]
fn points_spread_along_their_line() {
    let line: Vec<[f64; 2]> = (0..10).map(|n| [f64::from(n) * 16.0, 7.0]).collect();
    let (length, across) = line_spread(&line);
    assert!((length - 160.0).abs() < 1e-9);
    assert!(across.abs() < 1e-9);
    let diagonal: Vec<[f64; 2]> = (0..10).map(|n| [f64::from(n), f64::from(n)]).collect();
    let (length, across) = line_spread(&diagonal);
    assert!((length - (9.0 * std::f64::consts::SQRT_2 + PACE)).abs() < 1e-9);
    assert!(across.abs() < 1e-9);
    let mut bent = line;
    bent.extend((1..10).map(|n| [144.0, 7.0 + f64::from(n) * 16.0]));
    assert!(line_spread(&bent).1 > 64.0);
    assert_eq!(line_spread(&[[1.0, 2.0]]), (0.0, 0.0));
}

// spec EDICT-8.4: monsters count on each skill their spawnflags leave them in; with them,
// ambushers and items on normal, keys, secrets, doors, plats, buttons, and lights by brightness
// and style (L-241)
#[test]
fn entities_count_on_each_skill() {
    let lump = br#"
{ "classname" "worldspawn" }
{ "classname" "monster_army" }
{ "classname" "monster_dog" "spawnflags" "256" }
{ "classname" "monster_ogre" "spawnflags" "512" }
{ "classname" "monster_shambler" "spawnflags" "1024" }
{ "classname" "monster_knight" "spawnflags" "1" }
{ "classname" "monster_zombie" "spawnflags" "2048" }
{ "classname" "monster_zombie" "spawnflags" "1" }
{ "classname" "item_health" }
{ "classname" "weapon_nailgun" }
{ "classname" "item_shells" "spawnflags" "512" }
{ "classname" "item_key1" }
{ "classname" "trigger_secret" }
{ "classname" "func_door" }
{ "classname" "func_door_secret" }
{ "classname" "func_plat" }
{ "classname" "func_button" }
{ "classname" "light" "light" "100" }
{ "classname" "light_torch_small_walltorch" }
{ "classname" "light" "light" "250" "style" "5" }
{ "classname" "light_fluoro" "light" "150" "style" "0" }
"#;
    let found = Entities::of(lump, Game::Quake).unwrap();
    // 256 is not on easy, 512 not on normal and 1024 not on hard; 2048 inhibits only in
    // deathmatch, so the zombie counts on every skill. The crucified zombie (spawnflags 1)
    // hangs on a wall and counts nowhere, not even as an ambusher.
    assert_eq!(found.monsters.easy, 5.0);
    assert_eq!(found.monsters.normal, 5.0);
    assert_eq!(found.monsters.hard, 5.0);
    assert_eq!(found.ambush, 0.2);
    assert_eq!(found.items_per_monster, 0.4);
    assert_eq!(found.keys, 1.0);
    assert_eq!(found.secrets, 1.0);
    assert_eq!(found.doors, 2.0);
    assert_eq!(found.plats, 1.0);
    assert_eq!(found.buttons, 1.0);
    assert_eq!(found.lights, 4.0);
    assert_eq!(found.dim, 0.5);
    assert_eq!(found.styled, 0.25);
    assert!(Entities::of(b"{ \"classname\"", Game::Quake).is_none());
}

// No spec statement: L-241, two rooms joined by a straight passage 112 wide are two rooms and
// one passage of about that width and the length between them, which does not bend, with no
// loop, each room a dead end on one storey; and every place counts its faces in view
#[test]
fn two_rooms_and_a_passage_measure_as_built() {
    let level = measured(&two_rooms());
    let layout = level.layout.unwrap();
    assert_eq!(layout.rooms, 2.0);
    assert_eq!(layout.passages, 1.0);
    assert!(
        (layout.passage_width - 112.0).abs() <= PACE / 2.0,
        "{}",
        layout.passage_width
    );
    assert!(
        (layout.passage_length - 512.0).abs() <= 2.0 * PACE,
        "{}",
        layout.passage_length
    );
    assert_eq!(layout.bends, 0.0);
    assert_eq!(layout.loops, 0.0);
    assert_eq!(layout.dead_ends, 1.0);
    assert_eq!(layout.storeys, 1.0);
    assert_eq!(layout.rise, 0.0);
    // A room's area is what a disc NARROW across reaches on its floor, which leaves out its
    // corners: under a tenth of the places a player stands on in it.
    let floor = 496.0 * 496.0;
    assert!(
        layout.room_area <= floor && layout.room_area >= 0.9 * floor,
        "{}",
        layout.room_area
    );
    let sight = level.sight.unwrap();
    assert!(!sight.faces.is_empty());
    assert!(sight.faces.iter().all(|&faces| faces > 0.0));
    let shares = level.walls.shares().unwrap();
    assert_eq!(shares, [1.0, 0.0, 0.0, 0.0]);
}

/// Two halls of `qs-map-gen`'s kit, 1024 apart, joined by its passage between their doorways.
fn kit_rooms() -> Vec<u8> {
    let paints = Textures {
        wall: "wall".to_owned(),
        floor: "floor".to_owned(),
        ceiling: "ceiling".to_owned(),
        trim: "trim".to_owned(),
        door: "door".to_owned(),
        liquid: None,
        sky: None,
        wall_lights: WallLights::Torches,
    };
    let hall = |middle: [f64; 2], door: Side| {
        let least = RoomShape::Hall.least_half();
        RoomKit {
            shape: RoomShape::Hall,
            middle,
            floor: 0.0,
            half: [least + 32.0, least],
            height: RoomShape::Hall.least_height(),
            turned: Side::North,
            doors: vec![door],
            arch: Arch::Cut,
            wall: KIT_WALL,
            parts: Vec::new(),
        }
        .build(&paints)
        .unwrap()
    };
    let west = hall([-512.0, 0.0], Side::East);
    let east = hall([512.0, 0.0], Side::West);
    let passage = PassageKit {
        from: west.openings[0].at,
        to: east.openings[0].at,
        arch: Arch::Cut,
        door: Door::None,
        wall: KIT_WALL,
    }
    .build(&paints)
    .unwrap();
    let mut world = Entity::new();
    world.set(b"classname", b"worldspawn").unwrap();
    world.items.extend(
        [west.brushes, east.brushes, passage.brushes]
            .into_iter()
            .flatten()
            .map(Item::Brush),
    );
    let mut start = Entity::new();
    start.set(b"classname", b"info_player_start").unwrap();
    let [x, y, z] = west.stand.get();
    start
        .set(b"origin", format!("{x} {y} {z}").as_bytes())
        .unwrap();
    let mut file = MapFile::new();
    file.push_entity(world);
    file.push_entity(start);
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&file.to_bytes(), None)
        .unwrap();
    assert!(compiled.leak_trail.is_empty(), "the kit's map leaks");
    let portals = String::from_utf8(compiled.portal_file.unwrap()).unwrap();
    Vis::new(Mode::default())
        .run(&compiled.bsp, &portals)
        .unwrap()
}

// No spec statement: L-241, two of the generator's halls joined by its passage are two rooms,
// their pillars no walls, and one straight passage 112 wide, the generator's width, with no
// loop
#[test]
fn the_kits_rooms_measure_as_built() {
    let level = measured(&kit_rooms());
    let layout = level.layout.unwrap();
    assert_eq!(layout.rooms, 2.0);
    assert_eq!(layout.passages, 1.0);
    assert!(
        (layout.passage_width - 112.0).abs() <= PACE / 2.0,
        "{}",
        layout.passage_width
    );
    assert_eq!(layout.bends, 0.0);
    assert_eq!(layout.loops, 0.0);
    assert_eq!(layout.dead_ends, 1.0);
    assert!(level.sight.is_some());
}

// No spec statement: L-241, a passage that turns a corner bends
#[test]
fn a_passage_round_a_corner_bends() {
    let bent = level(
        &[
            room([-768.0, -256.0], [-256.0, 256.0]),
            passage([-256.0, 0.0], [256.0, 0.0]),
            passage([200.0, 0.0], [200.0, 512.0]),
            room([-56.0, 512.0], [456.0, 1024.0]),
        ],
        [-512.0, 0.0],
    );
    let layout = measured(&bent).layout.unwrap();
    assert_eq!(layout.rooms, 2.0);
    assert_eq!(layout.passages, 1.0);
    assert_eq!(layout.bends, 1.0);
}

// No spec statement: L-241, four rooms joined in a ring make one loop and no dead end
#[test]
fn four_rooms_in_a_ring_make_a_loop() {
    let ring = level(
        &[
            room([-768.0, -768.0], [-256.0, -256.0]),
            room([256.0, -768.0], [768.0, -256.0]),
            room([-768.0, 256.0], [-256.0, 768.0]),
            room([256.0, 256.0], [768.0, 768.0]),
            passage([-256.0, -512.0], [256.0, -512.0]),
            passage([-256.0, 512.0], [256.0, 512.0]),
            passage([-512.0, -256.0], [-512.0, 256.0]),
            passage([512.0, -256.0], [512.0, 256.0]),
        ],
        [-512.0, -512.0],
    );
    let layout = measured(&ring).layout.unwrap();
    assert_eq!(layout.rooms, 4.0);
    assert_eq!(layout.passages, 4.0);
    assert_eq!(layout.loops, 1.0);
    assert_eq!(layout.dead_ends, 0.0);
    assert_eq!(layout.bends, 0.0);
}

// No spec statement: L-241, a level compiled with no visibility has no faces in view
#[test]
fn a_level_with_no_visibility_has_no_sight() {
    let mut world = Entity::new();
    world.set(b"classname", b"worldspawn").unwrap();
    world.items.extend(
        hollow(&[room([0.0, 0.0], [256.0, 256.0])])
            .into_iter()
            .map(Item::Brush),
    );
    let mut start = Entity::new();
    start.set(b"classname", b"info_player_start").unwrap();
    start.set(b"origin", b"128 128 24").unwrap();
    let mut file = MapFile::new();
    file.push_entity(world);
    file.push_entity(start);
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&file.to_bytes(), None)
        .unwrap();
    let level = measured(&compiled.bsp);
    assert!(level.sight.is_none());
    assert!(!level.single_player());
}

// No spec statement: L-241, the rooms are those the single player start reaches: an arena only
// a deathmatch spawn listed before it stands in is left out, and the route starts from it
#[test]
fn the_layout_is_measured_from_the_single_player_start() {
    let mut air = two_rooms_air();
    air.push(room([-256.0, 1024.0], [256.0, 1536.0]));
    let arena = built(Plan {
        air,
        first: vec![point_entity(b"info_player_deathmatch", [0.0, 1280.0, 24.0])],
        ..Plan::default()
    });
    let layout = measured(&arena).layout.unwrap();
    assert_eq!(layout.rooms, 2.0);
    assert_eq!(layout.passages, 1.0);
}

// No spec statement: L-241, an exit in a passage is in the first room a player walking out of
// it comes to, so the route to it is measured
#[test]
fn an_exit_in_a_passage_is_in_the_room_beyond() {
    let mut exit = Entity::new();
    exit.set(b"classname", b"trigger_changelevel").unwrap();
    exit.set(b"map", b"e1m2").unwrap();
    let trigger = Surface {
        texture: b"trigger".to_vec(),
        ..rock()
    };
    exit.items.push(Item::Brush(
        Brush::cuboid(
            DBounds::new(DVec3::new(200.0, -48.0, 0.0), DVec3::new(248.0, 48.0, 96.0)),
            &trigger,
        )
        .unwrap(),
    ));
    let level = built(Plan {
        air: two_rooms_air(),
        first: vec![exit],
        ..Plan::default()
    });
    let layout = measured(&level).layout.unwrap();
    // Both rooms are on the way: the start's and the exit's.
    assert_eq!(layout.main_route, Some(1.0));
    let without = measured(&two_rooms()).layout.unwrap();
    assert_eq!(without.main_route, None);
}

// No spec statement: L-241, a level with no start has no graph, and so neither rooms nor faces
// in view
#[test]
fn a_level_with_no_start_has_no_layout_or_sight() {
    let level = measured(&built(Plan {
        air: two_rooms_air(),
        start: None,
        ..Plan::default()
    }));
    assert!(level.layout.is_none());
    assert!(level.sight.is_none());
}
