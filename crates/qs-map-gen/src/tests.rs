// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::panic,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap, index or panic is the test's failure"
)]

use super::*;
use crate::DBounds;
use crate::passage::Passage;
use qs_units::Axis;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

fn id_names() -> Vec<String> {
    names(&[
        "tech04_1",
        "tech06_1",
        "tech01_1",
        "sfloor4_1",
        "ceiling4",
        "tech03_1",
        "adoor01_2",
        "wbrick1_5",
        "city4_7",
        "ground1_6",
        "wizwood1_8",
        "wizmet1_2",
        "door02_2",
        "*lava1",
        "*water1",
        "sky1",
        "trigger",
    ])
}

fn level(seed: u64, size: Size) -> Level {
    let textures = id_names();
    Request {
        seed,
        size,
        textures: &textures,
        classes: &Classes::Any,
        name: "random",
        roster: Roster::Quake,
    }
    .generate()
    .unwrap()
}

// No spec statement: L-48, one seed gives one level, byte for byte, and another seed another
#[test]
fn one_seed_is_one_level() {
    let a = level(7, Size::Medium).map.to_bytes();
    let b = level(7, Size::Medium).map.to_bytes();
    let c = level(8, Size::Medium).map.to_bytes();
    assert_eq!(a, b);
    assert_ne!(a, c);
}

// No spec statement: L-48, every brush of a level is a valid solid whose faces' points are whole
// (MAP-3.3), within 4096 units of the map's middle (NET-1.1)
#[test]
fn every_brush_is_valid_and_on_the_grid() {
    for seed in 0..40 {
        for size in [Size::Small, Size::Medium, Size::Large] {
            let level = level(seed, size);
            for entity in &level.map.entities {
                for brush in entity.brushes() {
                    assert!(brush.is_valid(), "seed {seed}");
                    // Within what the game can send of a position (NET-1.1).
                    for corner in brush.vertices() {
                        assert!(
                            corner.get().iter().all(|at| at.abs() < 4096.0),
                            "seed {seed}"
                        );
                    }
                    for face in &brush.faces {
                        for point in face.points() {
                            for at in point.get() {
                                assert!((at - at.round()).abs() < 1e-6, "seed {seed}: {at}");
                            }
                        }
                    }
                }
            }
        }
    }
}

// No spec statement: L-48 and L-74, a level has its size's rooms on its path and more off it,
// one start, one exit in a chamber, hall or vault, and each key its locks need
#[test]
fn a_level_has_a_start_an_exit_and_its_rooms() {
    for (size, rooms) in [(Size::Small, 5), (Size::Medium, 8), (Size::Large, 12)] {
        let level = level(3, size);
        assert!(level.rooms.len() > rooms, "{size:?}: {}", level.rooms.len());
        let count = |classname: &[u8]| {
            level
                .map
                .entities
                .iter()
                .filter(|entity| entity.classname() == Some(classname))
                .count()
        };
        assert_eq!(count(b"worldspawn"), 1);
        assert_eq!(count(b"info_player_start"), 1);
        assert_eq!(count(b"trigger_changelevel"), 1);
        let locks = &level.report.locks;
        assert_eq!(
            count(b"item_key1"),
            usize::from(locks.contains(&LockKind::SilverKey))
        );
        assert_eq!(
            count(b"item_key2"),
            usize::from(locks.contains(&LockKind::GoldKey))
        );
        assert_eq!(
            count(b"func_button"),
            usize::from(locks.contains(&LockKind::Button))
        );
        assert_eq!(
            count(b"trigger_counter"),
            usize::from(locks.contains(&LockKind::Arena))
        );
        assert!(level.monsters > 0);
        assert!(matches!(
            level.rooms[level.exit].shape,
            RoomShape::Chamber | RoomShape::Hall | RoomShape::Vault
        ));
    }
}

// No spec statement: L-48 and L-74, only classes the game defines are placed: a lock whose
// classes the game lacks is an open door or an opening, and no door class leaves none
#[test]
fn only_the_classes_there_are_placed() {
    let textures = id_names();
    let named =
        |names: &[&str]| Classes::Named(names.iter().map(|name| (*name).to_owned()).collect());
    let level = |classes: &Classes| {
        Request {
            seed: 1,
            size: Size::Large,
            textures: &textures,
            classes,
            name: "random",
            roster: Roster::Quake,
        }
        .generate()
        .unwrap()
    };
    let always: &[&[u8]] = &[
        b"worldspawn",
        b"info_player_start",
        b"trigger_changelevel",
        b"light",
    ];
    let holds = |level: &Level, classname: &[u8]| {
        level
            .map
            .entities
            .iter()
            .any(|entity| entity.classname() == Some(classname))
    };
    // With every class, a large level has locked doors and torches.
    let whole = level(&Classes::Any);
    assert_eq!(whole.report.locks.len(), 3);
    assert!(holds(&whole, b"func_door"));
    assert!(holds(&whole, b"light_torch_small_walltorch"));

    // A game with doors and no key locks none; one with neither has no door.
    let keyless = level(&named(&["monster_dog", "item_health", "func_door"]));
    assert!(!keyless.locked);
    assert!(holds(&keyless, b"func_door") && !holds(&keyless, b"item_key1"));
    assert!(keyless.monsters > 0);
    for entity in &keyless.map.entities {
        let classname = entity.classname().unwrap();
        let named: &[&[u8]] = &[b"monster_dog", b"item_health", b"func_door"];
        assert!(always.contains(&classname) || named.contains(&classname));
        // No lock is left on a door, and no door waits for a button or an arena; a monster's
        // flags are the skills it is on.
        if classname != b"monster_dog" {
            assert_eq!(entity.value(b"spawnflags"), None);
        }
        assert_eq!(entity.value(b"targetname"), None);
    }
    let doorless = level(&named(&["monster_dog", "item_key1"]));
    assert!(!doorless.locked);
    assert!(!holds(&doorless, b"func_door") && !holds(&doorless, b"item_key1"));
}

// No spec statement: L-48, a game with no plain texture makes no level
#[test]
fn no_textures_is_an_error() {
    let request = Request {
        seed: 1,
        size: Size::Small,
        textures: &names(&["*lava1", "sky1", "trigger"]),
        classes: &Classes::Any,
        name: "random",
        roster: Roster::Quake,
    };
    assert!(matches!(request.generate(), Err(GenError::NoTextures)));
}

// No spec statement: L-48, a game with no theme's textures is painted from what it has, with no pit and no courtyard when it has no liquid and no sky
#[test]
fn a_game_with_no_theme_is_painted_plain() {
    let textures = names(&["brick", "stone", "wood"]);
    let level = Request {
        seed: 1,
        size: Size::Small,
        textures: &textures,
        classes: &Classes::Any,
        name: "random",
        roster: Roster::Quake,
    }
    .generate()
    .unwrap();
    assert_eq!(level.theme, "plain");
    // Every face is painted with a texture the game has: its trigger's too, with no
    // `trigger` texture to give it.
    for entity in &level.map.entities {
        for brush in entity.brushes() {
            for face in &brush.faces {
                let name = String::from_utf8_lossy(face.texture()).into_owned();
                assert!(textures.contains(&name), "{name}");
            }
        }
    }
    // Neither a pit nor a courtyard without a liquid and a sky to paint them.
    for seed in 0..20 {
        let level = Request {
            seed,
            size: Size::Large,
            textures: &textures,
            classes: &Classes::Any,
            name: "random",
            roster: Roster::Quake,
        }
        .generate()
        .unwrap();
        for room in &level.rooms {
            assert!(!matches!(room.shape, RoomShape::Pit | RoomShape::Court));
        }
    }
}

// No spec statement: L-74, a liquid's hazard is read from its texture's name: lava is deadly,
// slime survivable, any other liquid harmless
#[test]
fn a_liquid_is_as_hazardous_as_its_name() {
    let of = |name: &str| theme::Hazard::of(&theme::surface(name));
    assert_eq!(of("*lava1"), theme::Hazard::Deadly);
    assert_eq!(of("*LAVA1"), theme::Hazard::Deadly);
    assert_eq!(of("*slime0"), theme::Hazard::Survivable);
    assert_eq!(of("*water1"), theme::Hazard::Harmless);
    assert_eq!(of("*04water"), theme::Hazard::Harmless);
}

/// The solids a pit room of `liquid` builds in a room of half-width 256.
fn pit_solids(liquid: &str) -> usize {
    let plan = layout::RoomPlan {
        middle: [0.0, 0.0],
        shape: RoomShape::Pit,
        floor: 0.0,
        half: [256.0, 256.0],
        height: 256.0,
        turned: Side::East,
        depth: 0,
        role: mission::Role::Way,
        tower: None,
    };
    let wall = theme::surface("wall");
    let paints = theme::Paints::named(
        wall.clone(),
        wall.clone(),
        wall.clone(),
        wall.clone(),
        wall.clone(),
        Some(theme::surface(liquid)),
        None,
    );
    let mut mass = mass::Mass::of_blocks(
        &[DBounds::new(
            DVec3::new(-384.0, -384.0, -384.0),
            DVec3::new(384.0, 384.0, 704.0),
        )],
        &wall,
    )
    .unwrap();
    rooms::Room::new(&plan, rooms::Part::Way)
        .build(&mut mass, &paints)
        .unwrap()
        .solids
        .len()
}

/// The solids a hall turned east, dressed with `dress`, builds with a doorway on its north wall
/// at `offset`.
fn hall_solids(offset: f64, dress: &[RoomPart]) -> usize {
    let plan = layout::RoomPlan {
        middle: [0.0, 0.0],
        shape: RoomShape::Hall,
        floor: 0.0,
        half: [256.0, 192.0],
        height: 192.0,
        turned: Side::East,
        depth: 0,
        role: mission::Role::Way,
        tower: None,
    };
    let wall = theme::surface("wall");
    let paints = theme::Paints::named(
        wall.clone(),
        wall.clone(),
        wall.clone(),
        wall.clone(),
        wall.clone(),
        None,
        None,
    );
    let mut mass = mass::Mass::of_blocks(
        &[DBounds::new(
            DVec3::new(-384.0, -384.0, -64.0),
            DVec3::new(384.0, 384.0, 320.0),
        )],
        &wall,
    )
    .unwrap();
    let doors = [layout::WallDoor {
        side: Side::North,
        offset,
    }];
    rooms::Room::new(&plan, rooms::Part::Way)
        .dressed(dress, &doors)
        .build(&mut mass, &paints)
        .unwrap()
        .solids
        .len()
}

// No spec statement: L-243, a hall's arches spring from its side walls at 96 from its middle:
// an arch is left out where a doorway off the middle of a side wall would be under it
#[test]
fn an_arch_keeps_clear_of_a_side_doorway() {
    let arches = |offset| hall_solids(offset, &[RoomPart::Arches]) - hall_solids(offset, &[]);
    // One arch is left out, the other kept.
    let both = arches(0.0);
    assert!(both > 0);
    assert_eq!(arches(128.0) * 2, both);
    assert_eq!(arches(-128.0) * 2, both);
}

// No spec statement: L-74, a pit of lava has a rail along its edge and its bridges, which a pit
// of water or slime does not need: sixteen rails
#[test]
fn only_a_pit_of_lava_is_railed() {
    let water = pit_solids("*water1");
    assert_eq!(pit_solids("*slime0"), water);
    assert_eq!(pit_solids("*lava1"), water + 16);
}

// No spec statement: L-74, every medium and large level is on two floors or more, has a loop,
// two kinds of lock, a space seen before it is reached and a secret, by its report
#[test]
fn a_level_is_designed() {
    let mut shortcuts = 0;
    for seed in 0..64 {
        for size in [Size::Medium, Size::Large] {
            let report = level(seed, size).report;
            let what = format!("seed {seed} {size:?}: {report:?}");
            assert!(report.floors >= 2, "{what}");
            assert!(report.loops >= 1, "{what}");
            let mut kinds = report.locks.clone();
            kinds.sort_unstable();
            kinds.dedup();
            assert!(kinds.len() >= 2, "{what}");
            assert!(report.teasers >= 1, "{what}");
            assert_eq!(report.secrets, 1, "{what}");
            shortcuts += report.shortcuts;
        }
    }
    assert!(shortcuts > 0, "no level has a teleporter back to its start");
}

// No spec statement: L-74, the plan kept is the best of those drawn: it scores at least the
// first, which a level of one candidate would have been
#[test]
fn the_best_plan_is_kept() {
    let textures = id_names();
    let mut better = 0;
    for seed in 0..16 {
        let request = Request {
            seed,
            size: Size::Large,
            textures: &textures,
            classes: &Classes::Any,
            name: "random",
            roster: Roster::Quake,
        };
        let has = layout::Has {
            liquid: layout::Liquid::Water,
            sky: layout::Sky::There,
            exit: layout::ExitBy::Room,
        };
        let mut rng = Rng::new(seed);
        let mut first = Plan::draw(Size::Large, has, &mut rng).unwrap();
        let first_report = Mission::arrange(&mut first, Size::Large, &Classes::Any, &mut rng);
        let first = Score::of(&first, &first_report);
        let (kept, kept_report) = request.best(has, &mut Rng::new(seed)).unwrap();
        let kept = Score::of(&kept, &kept_report);
        assert!(kept >= first, "seed {seed}");
        if kept > first {
            better += 1;
        }
    }
    assert!(better > 0, "no seed's first plan was bettered");
}

// No spec statement: L-74, a lock or a reward whose classes the game lacks is not reported or
// placed: an arena with no monster to fire its counter is a plain door, and a secret room has
// no megahealth where the game has no item_health
#[test]
fn what_the_game_lacks_is_not_reported_or_placed() {
    let textures = id_names();
    let named =
        |names: &[&str]| Classes::Named(names.iter().map(|name| (*name).to_owned()).collect());
    let classes = named(&[
        "func_door",
        "trigger_counter",
        "func_door_secret",
        "trigger_secret",
    ]);
    for seed in 0..8 {
        let level = Request {
            seed,
            size: Size::Large,
            textures: &textures,
            classes: &classes,
            name: "random",
            roster: Roster::Quake,
        }
        .generate()
        .unwrap();
        assert!(
            !level.report.locks.contains(&LockKind::Arena),
            "seed {seed}"
        );
        assert_eq!(level.report.secrets, 1, "seed {seed}");
        let holds = |classname: &[u8]| {
            level
                .map
                .entities
                .iter()
                .any(|entity| entity.classname() == Some(classname))
        };
        assert!(
            !holds(b"trigger_counter") && !holds(b"item_health"),
            "seed {seed}"
        );
        assert!(
            holds(b"func_door_secret") && holds(b"trigger_secret"),
            "seed {seed}"
        );
    }
}

// No spec statement: L-74, bays asked of a shape that takes none are passed over, whatever its
// wall, and asked of one that takes them need a wall that holds them
#[test]
fn bays_need_a_wall_only_where_they_fit() {
    let kit = |shape: RoomShape| RoomKit {
        shape,
        middle: [0.0, 0.0],
        floor: 0.0,
        half: [shape.least_half(), shape.least_half()],
        height: shape.least_height(),
        turned: Side::North,
        doors: Vec::new(),
        arch: Arch::Cut,
        wall: KIT_WALL,
        parts: vec![RoomPart::Bays],
    };
    let textures = Textures {
        wall: "wall".to_owned(),
        floor: "floor".to_owned(),
        ceiling: "ceiling".to_owned(),
        trim: "trim".to_owned(),
        door: "door".to_owned(),
        liquid: None,
        sky: None,
        wall_lights: WallLights::Lamps,
    };
    assert!(kit(RoomShape::Chamber).build(&textures).is_ok());
    assert!(matches!(
        kit(RoomShape::Hall).build(&textures),
        Err(GenError::Kit(KitError::BayWall { .. }))
    ));
}

// No spec statement: L-243, each shape built alone with a doorway on every wall it takes one
// on and dressed with every part is valid brushes whose faces' points are whole (MAP-3.3): the
// corridor's turn, the stair tower, the arcade, the diamond and the gallery among them
#[test]
fn each_shape_alone_is_on_the_grid() {
    let textures = Textures {
        wall: "wall".to_owned(),
        floor: "floor".to_owned(),
        ceiling: "ceiling".to_owned(),
        trim: "trim".to_owned(),
        door: "door".to_owned(),
        liquid: Some("*water1".to_owned()),
        sky: Some("sky1".to_owned()),
        wall_lights: WallLights::Lamps,
    };
    for shape in RoomShape::ALL {
        let least = shape.least_half();
        let doors = match shape.door_walls(Side::North) {
            Some(walls) => walls.to_vec(),
            None => Side::ALL.to_vec(),
        };
        let room = RoomKit {
            shape,
            middle: [0.0, 0.0],
            floor: 0.0,
            half: [least, least],
            height: shape.least_height(),
            turned: Side::North,
            doors,
            arch: Arch::Cut,
            wall: RoomPart::BAY_DEPTH + KIT_MIN_WALL,
            parts: RoomPart::ALL.to_vec(),
        }
        .build(&textures)
        .unwrap();
        assert!(!room.brushes.is_empty());
        for brush in &room.brushes {
            assert!(brush.is_valid(), "{}", shape.name());
            for face in &brush.faces {
                for point in face.points() {
                    for at in point.get() {
                        assert!((at - at.round()).abs() < 1e-6, "{}: {at}", shape.name());
                    }
                }
            }
        }
    }
}

// No spec statement: L-243, the layout draws each new shape: a corridor's turn, a stair tower,
// an arcade, a diamond and a gallery; and a stair tower climbs a storey or two
#[test]
fn every_new_shape_is_drawn() {
    let mut shapes = Vec::new();
    let mut rises = Vec::new();
    for seed in 0..64 {
        for size in [Size::Small, Size::Medium, Size::Large] {
            let level = level(seed, size);
            for room in &level.rooms {
                if !shapes.contains(&room.shape) {
                    shapes.push(room.shape);
                }
                if let Some([_, _, top]) = room.landing.map(|v| v.get()) {
                    let rise = top - room.stand.z();
                    if !rises.contains(&rise) {
                        rises.push(rise);
                    }
                }
            }
        }
    }
    for shape in [
        RoomShape::Turn,
        RoomShape::Tower,
        RoomShape::Arcade,
        RoomShape::Diamond,
        RoomShape::Gallery,
    ] {
        assert!(shapes.contains(&shape), "no {}", shape.name());
    }
    rises.sort_by(f64::total_cmp);
    assert_eq!(rises, [layout::STOREY, layout::STOREY + layout::STOREY]);
}

// No spec statement: L-243, a stair tower's head is as high over its upper doorway as over a
// one-storey tower's, whether it climbs one storey or two
#[test]
fn a_towers_head_is_over_its_upper_doorway() {
    let has = layout::Has {
        liquid: layout::Liquid::Water,
        sky: layout::Sky::There,
        exit: layout::ExitBy::Room,
    };
    let mut rises = Vec::new();
    for seed in 0..64 {
        let plan = Plan::draw(Size::Large, has, &mut Rng::new(seed)).unwrap();
        for room in plan.rooms.iter().filter(|room| room.tower.is_some()) {
            let rise = room.tower().rise;
            assert_eq!(room.height - rise, 192.0, "seed {seed}");
            if !rises.contains(&rise) {
                rises.push(rise);
            }
        }
    }
    rises.sort_by(f64::total_cmp);
    assert_eq!(rises, [layout::STOREY, layout::STOREY + layout::STOREY]);
}

/// A stair tower `half` in each half-width, its lower doorway south and its upper one a storey up
/// in the north.
fn tower_plan(half: f64) -> layout::RoomPlan {
    layout::RoomPlan {
        middle: [0.0, 0.0],
        shape: RoomShape::Tower,
        floor: 0.0,
        half: [half, half],
        height: layout::STOREY + 192.0,
        turned: Side::North,
        depth: 0,
        role: mission::Role::Way,
        tower: Some(layout::Tower {
            foot: Side::South,
            rise: layout::STOREY,
        }),
    }
}

/// What the stair tower of `plan` is built of, standing in rock painted `wall`.
fn built_tower(plan: &layout::RoomPlan, wall: &qs_map::Surface) -> rooms::Built {
    let paints = theme::Paints::named(
        wall.clone(),
        theme::surface("floor"),
        theme::surface("ceiling"),
        theme::surface("trim"),
        wall.clone(),
        None,
        None,
    );
    let mut mass = mass::Mass::of_blocks(
        &[DBounds::new(
            DVec3::new(-1152.0, -1152.0, -64.0),
            DVec3::new(1152.0, 1152.0, 640.0),
        )],
        wall,
    )
    .unwrap();
    rooms::Room::new(plan, rooms::Part::Way)
        .build(&mut mass, &paints)
        .unwrap()
}

/// Whether `at` is inside `brush`.
fn holds(brush: &qs_map::Brush, at: DVec3) -> bool {
    brush.faces.iter().all(|face| {
        let plane = face.plane().unwrap();
        plane.normal.dot(at) < plane.dist
    })
}

// No spec statement: L-286, a player on the landing or in a doorway of a stair tower cannot fall
// behind its ring wall: along the box's wall there is floor under all of the upper doorway, and past
// both doorways the corners are closed off, however wide the tower
#[test]
fn a_towers_ring_has_no_way_behind_it() {
    let wall = theme::surface("wall");
    for half in [192.0, 256.0, 320.0, 512.0, 1024.0] {
        let plan = tower_plan(half);
        let built = built_tower(&plan, &wall);
        let is_solid = |at| built.solids.iter().any(|brush| holds(brush, at));
        let mut across = 6.0 - half;
        while across < half {
            let floor = DVec3::new(across, half - 4.0, layout::STOREY - 4.0);
            assert!(
                is_solid(floor),
                "a tower {half} wide has no floor at {floor:?}"
            );
            if across.abs() > half / 2.0 {
                for at in [
                    [across, 4.0 - half, 32.0],
                    [across, half - 4.0, layout::STOREY + 32.0],
                ] {
                    let at = DVec3::from_array(at);
                    assert!(is_solid(at), "a tower {half} wide is open at {at:?}");
                }
            }
            across += 16.0;
        }
    }
}

// No spec statement: L-244, a stair tower's sill under its upper doorway is walked over, so
// every face of the tower that looks up below its top is floor, none of it wall
#[test]
fn a_towers_sill_is_floor_on_top() {
    let wall = theme::surface("wall");
    let plan = tower_plan(192.0);
    let built = built_tower(&plan, &wall);
    let mut tops = 0;
    for brush in &built.solids {
        for face in &brush.faces {
            let up = face.plane().unwrap().normal.z();
            let height = face.points()[0].z();
            if up > 0.8 && height < plan.height {
                tops += 1;
                assert_ne!(face.texture(), wall.texture.as_slice(), "a top at {height}");
            }
        }
    }
    assert!(tops > 0);
}

// No spec statement: L-244, a tall room's walls are banded as id's rooms are: another wall up
// to 64 over its floor, a strip of trim to 80, its own wall above; the rock under its floor
// keeps its paint
#[test]
fn a_rooms_walls_are_banded() {
    let rock = theme::surface("rock");
    let wall = theme::surface("wall");
    let lower = theme::surface("lower");
    let strip = theme::surface("strip");
    let floor = theme::surface("floor");
    let mut mass = mass::Mass::of_blocks(
        &[DBounds::new(
            DVec3::new(-384.0, -384.0, -128.0),
            DVec3::new(384.0, 384.0, 384.0),
        )],
        &rock,
    )
    .unwrap();
    let space = mass::Coat::space(&floor, &floor, &wall)
        .boxed(DBounds::new(
            DVec3::new(-256.0, -256.0, 0.0),
            DVec3::new(256.0, 256.0, 192.0),
        ))
        .unwrap();
    mass.carve(&space).unwrap();
    mass.band([0.0, 0.0], [0.0, 64.0, 80.0], [&lower, &strip])
        .unwrap();
    let mut seen = Vec::new();
    for brush in mass.into_brushes() {
        let polygons = brush.polygons();
        for (face, points) in brush.faces.iter().zip(&polygons) {
            let normal = face.plane().unwrap().normal;
            let corners = f64::from(u32::try_from(points.len()).unwrap());
            let middle: Vec<f64> = (0..3)
                .map(|axis| points.iter().map(|p| p.get()[axis]).sum::<f64>() / corners)
                .collect();
            // Only the faces that look into the room, on its walls.
            let into = normal.x() * middle[0] + normal.y() * middle[1] < 0.0;
            if normal.z().abs() > 0.1 || !into || middle[0].abs() > 257.0 || middle[1].abs() > 257.0
            {
                continue;
            }
            let top = points.iter().map(|p| p.z()).fold(f64::MIN, f64::max);
            let bottom = points.iter().map(|p| p.z()).fold(f64::MAX, f64::min);
            let want = if top <= 64.0 {
                &lower
            } else if bottom >= 64.0 && top <= 80.0 {
                &strip
            } else {
                &wall
            };
            assert_eq!(face.texture(), want.texture.as_slice(), "{bottom} to {top}");
            seen.push(face.texture().to_vec());
        }
    }
    seen.sort();
    seen.dedup();
    assert_eq!(seen.len(), 3);
}

// spec WORLD-8.5: an item's drop to the floor that starts inside a monster's box hits nothing
// and the item is removed, so no generated item stands where a monster stands
#[test]
fn no_item_stands_where_a_monster_stands() {
    const APART: f64 = 32.0;
    const TALL: f64 = 96.0;
    let textures = id_names();
    let mut items = 0_u32;
    for seed in 0..16 {
        let level = Request {
            seed,
            size: Size::Medium,
            textures: &textures,
            classes: &Classes::Any,
            name: "random",
            roster: Roster::Quake,
        }
        .generate()
        .unwrap();
        let origins = |prefix: &[u8]| -> Vec<DVec3> {
            level
                .map
                .entities
                .iter()
                .filter(|entity| {
                    entity
                        .classname()
                        .is_some_and(|name| name.starts_with(prefix))
                })
                .map(qs_map::Entity::origin)
                .collect()
        };
        let monsters = origins(b"monster_");
        for item in origins(b"item_") {
            items += 1;
            for monster in &monsters {
                // A monster on another floor, its box well above or below the item's.
                if (item.z() - monster.z()).abs() >= TALL {
                    continue;
                }
                let apart = (item.x() - monster.x()).hypot(item.y() - monster.y());
                assert!(apart >= APART, "seed {seed}: {item:?} by {monster:?}");
            }
        }
    }
    assert!(items > 0);
}

// No spec statement: L-244, a room's spare item stands beside a monster only where its floor
// says a box is clear and has floor under it: with no box clear, or no floor anywhere, a room
// holds only as many items as it has free places,
// and the rock's own checks find a box in rock and one in the space carved out of it, and a
// line that passes through rock
#[test]
fn a_spare_item_stands_only_where_the_floor_is_clear() {
    let mut rng = rng::Rng::new(1);
    let spots: Vec<DVec3> = (0..6)
        .map(|i| DVec3::new(f64::from(i) * 256.0, 0.0, 24.0))
        .collect();
    // Nothing clear: every box is in rock. All clear: no floor under any box, as over a pit.
    let closed: &dyn Fn(&DBounds) -> bool = &|_| false;
    let open: &dyn Fn(&DBounds) -> bool = &|_| true;
    let depth = populate::Depth {
        rooms: 4,
        deepest: 4,
    };
    for clear in [closed, open] {
        let floor = populate::Floor {
            spots: &spots,
            clear,
        };
        for _ in 0..32 {
            let mut muster = populate::Muster::default();
            let filled =
                Classes::Any.fill(Roster::Quake, depth, &floor, None, &mut muster, &mut rng);
            let taken = filled.items.len() + filled.monsters.len();
            assert!(taken <= spots.len(), "{filled:?}");
        }
    }
    let block = DBounds::new(DVec3::new(0.0, 0.0, 0.0), DVec3::new(512.0, 512.0, 256.0));
    let wall = theme::surface("wall");
    let mut mass = mass::Mass::of_blocks(&[block], &wall).unwrap();
    let space = DBounds::new(
        DVec3::new(64.0, 64.0, 64.0),
        DVec3::new(448.0, 448.0, 192.0),
    );
    mass.carve(&mass::Coat::all(&wall).boxed(space).unwrap())
        .unwrap();
    let inside = DBounds::new(
        DVec3::new(128.0, 128.0, 80.0),
        DVec3::new(160.0, 160.0, 128.0),
    );
    let in_rock = DBounds::new(
        DVec3::new(16.0, 128.0, 80.0),
        DVec3::new(48.0, 160.0, 128.0),
    );
    assert!(mass.clear(&inside));
    assert!(!mass.clear(&in_rock));
    // A line across the carved space sees; one into the rock, or through it into the space
    // from outside, does not; one that ends on the space's face does.
    let rock = mass.piece_bounds();
    let sees = |from: DVec3, to: DVec3| rock.iter().all(|piece| !mass::crosses(*piece, from, to));
    assert!(sees(
        DVec3::new(100.0, 100.0, 100.0),
        DVec3::new(400.0, 400.0, 150.0)
    ));
    assert!(!sees(
        DVec3::new(100.0, 100.0, 100.0),
        DVec3::new(32.0, 100.0, 100.0)
    ));
    assert!(!sees(
        DVec3::new(-64.0, 100.0, 100.0),
        DVec3::new(100.0, 100.0, 100.0)
    ));
    assert!(sees(
        DVec3::new(100.0, 100.0, 100.0),
        DVec3::new(100.0, 100.0, 64.0)
    ));
}

// No spec statement: L-244, a secret door is flush with walls of its own texture: the room it is
// hidden in keeps the level's paints and no band, so every upright face beside the door is
// painted as the door is
#[test]
fn a_secret_door_is_painted_as_the_walls_beside_it() {
    let textures = id_names();
    let mut checked = 0_u32;
    for seed in 0..8 {
        let level = Request {
            seed,
            size: Size::Large,
            textures: &textures,
            classes: &Classes::Any,
            name: "random",
            roster: Roster::Quake,
        }
        .generate()
        .unwrap();
        let Some(door) = level
            .map
            .entities
            .iter()
            .find(|entity| entity.classname() == Some(b"func_door_secret".as_slice()))
            .and_then(|entity| entity.brushes().next())
        else {
            continue;
        };
        let texture = door.faces.first().unwrap().texture().to_vec();
        let corners = door.vertices();
        let [min, max] = [f64::INFINITY, f64::NEG_INFINITY].map(|start| {
            [0, 1, 2].map(|axis| {
                corners
                    .iter()
                    .map(|c| c.get()[axis])
                    .fold(start, |a, b| if start < 0.0 { a.max(b) } else { a.min(b) })
            })
        });
        let sides: Vec<_> = door
            .faces
            .iter()
            .filter_map(|face| face.plane())
            .filter(|plane| plane.normal.z().abs() < 0.1)
            .collect();
        let world = level.map.world().unwrap();
        for brush in world.brushes() {
            for (face, points) in brush.faces.iter().zip(&brush.polygons()) {
                let Some(plane) = face.plane() else {
                    continue;
                };
                // A face in the plane of one of the door's upright faces, touching the door.
                let flush = sides.iter().any(|side| {
                    let along: f64 = (0..3)
                        .map(|axis| side.normal.get()[axis] * plane.normal.get()[axis])
                        .sum();
                    along.abs() > 0.999 && (plane.dist - along * side.dist).abs() < 0.5
                });
                let touches = (0..3).all(|axis| {
                    let lo = points
                        .iter()
                        .map(|p| p.get()[axis])
                        .fold(f64::INFINITY, f64::min);
                    let hi = points
                        .iter()
                        .map(|p| p.get()[axis])
                        .fold(f64::NEG_INFINITY, f64::max);
                    lo <= max[axis] + 0.5 && hi >= min[axis] - 0.5
                });
                if !flush || !touches {
                    continue;
                }
                assert_eq!(
                    face.texture(),
                    texture.as_slice(),
                    "seed {seed} at {points:?}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 0);
}

// No spec statement: L-244, a level's rooms differ in their walls, floors and ceilings, drawn
// from its theme, its own wall still painting about half of them, and a room's lower band is
// never its own wall
#[test]
fn rooms_are_painted_from_their_theme() {
    let names: Vec<String> = [
        "tech06_1",
        "tech08_2",
        "twall2_3",
        "tech05_1",
        "sfloor4_1",
        "sfloor4_2",
        "ceiling5",
        "tech01_6",
        "tech04_1",
        "comp1_1",
        "metal1_4",
        "tech08_4",
        "adoor01_2",
        "tlight02",
    ]
    .map(str::to_owned)
    .to_vec();
    let mut walls = 0_u32;
    let mut own = 0_u32;
    let mut textures = std::collections::BTreeSet::new();
    for seed in 0..8 {
        let mut rng = Rng::new(seed);
        let paints = theme::Paints::choose(&names, &mut rng).unwrap();
        for _ in 0..64 {
            let room = paints.for_room(&mut rng);
            walls += 1;
            if room.wall.texture == paints.wall.texture {
                own += 1;
            }
            assert_ne!(room.lower.texture, room.wall.texture);
            for surface in [
                &room.wall,
                &room.floor,
                &room.ceiling,
                &room.trim,
                &room.support,
            ] {
                textures.insert(surface.texture.clone());
            }
        }
    }
    let share = f64::from(own) / f64::from(walls);
    assert!((0.4..0.7).contains(&share), "{share}");
    assert_eq!(textures.len(), 12);
}

// No spec statement: L-244, a space's faces that slope up, the ceiling over a stair, paint the
// rock with its ceiling, and those that slope down, a ramp, with its floor
#[test]
fn a_sloping_ceiling_is_ceiling_and_a_ramp_floor() {
    let wall = theme::surface("wall");
    let floor = theme::surface("floor");
    let ceiling = theme::surface("ceiling");
    let space = mass::Coat::space(&floor, &ceiling, &wall)
        .hull(&[
            DVec3::new(0.0, 0.0, -64.0),
            DVec3::new(0.0, 64.0, -64.0),
            DVec3::new(0.0, 0.0, 64.0),
            DVec3::new(0.0, 64.0, 64.0),
            DVec3::new(64.0, 0.0, 0.0),
            DVec3::new(64.0, 64.0, 0.0),
            DVec3::new(64.0, 0.0, 128.0),
            DVec3::new(64.0, 64.0, 128.0),
        ])
        .unwrap();
    let mut seen = [0, 0];
    for face in &space.faces {
        let up = face.plane().unwrap().normal.z();
        if up > 0.3 && up < 0.8 {
            assert_eq!(face.texture(), ceiling.texture.as_slice());
            seen[0] += 1;
        }
        if up < -0.3 && up > -0.8 {
            assert_eq!(face.texture(), floor.texture.as_slice());
            seen[1] += 1;
        }
    }
    assert_eq!(seen, [1, 1]);
}

// No spec statement: L-74, every monster faces a way set by the level, not the default east;
// the world names a music track of id's, 2 to 11, which the server sends as the CD track; and
// no light is brighter than a room's main light
#[test]
fn monsters_face_in_and_the_level_has_music() {
    for seed in 0..8 {
        let level = level(seed, Size::Large);
        let mut faced = Vec::new();
        for entity in &level.map.entities {
            let classname = entity.classname().unwrap();
            if classname.starts_with(b"monster_") {
                let angle = entity.value(b"angle").unwrap();
                faced.push(angle.to_vec());
            }
            if classname == b"worldspawn" {
                let track: usize = std::str::from_utf8(entity.value(b"sounds").unwrap())
                    .unwrap()
                    .parse()
                    .unwrap();
                assert!((2..=11).contains(&track), "seed {seed}: track {track}");
            }
            if classname == b"light" {
                let light: f64 = std::str::from_utf8(entity.value(b"light").unwrap())
                    .unwrap()
                    .parse()
                    .unwrap();
                assert!(light <= 450.0, "seed {seed}: light {light}");
            }
        }
        faced.sort();
        faced.dedup();
        assert!(faced.len() > 1, "seed {seed}: every monster faces one way");
    }
}

// No spec statement: L-74, a level's lamps are of its theme's light texture, as id's levels
// mount their lights: a base's tlight, a city's light1
#[test]
fn lamps_are_of_the_themes_light_texture() {
    let lamps = |names: &[&str], prefix: &[u8]| {
        let textures = self::names(names);
        (0..8).any(|seed| {
            let level = Request {
                seed,
                size: Size::Medium,
                textures: &textures,
                classes: &Classes::Any,
                name: "random",
                roster: Roster::Quake,
            }
            .generate()
            .unwrap();
            level.map.entities[0].brushes().any(|brush| {
                brush
                    .faces
                    .iter()
                    .any(|face| face.texture().starts_with(prefix))
            })
        })
    };
    // Only a base's names: tech walls, and its lamps.
    let base = &[
        "tech01_1",
        "tech04_1",
        "sfloor4_1",
        "ceiling4",
        "tech03_1",
        "adoor01_2",
        "tlight01",
    ];
    assert!(lamps(base, b"tlight"));
    let city = &[
        "wbrick1_5",
        "city4_7",
        "wizwood1_8",
        "wizmet1_2",
        "door02_2",
        "light1_4",
    ];
    assert!(lamps(city, b"light1"));
}

// No spec statement: L-74, a lamp's light texture is scaled to the lamp and shifted so the
// lamp's corner is a corner of the texture, wherever the lamp is: s from its start, and t from
// its far edge (a face's t runs down it)
#[test]
fn a_lamp_shows_its_light_whole() {
    let lamp = theme::Lamp::sized(theme::surface("tlight02"), 64.0);
    for [s, t] in [
        [-784.0, 100.0],
        [0.0, 0.0],
        [1040.0, -2312.0],
        [-16.0, 48.0],
    ] {
        let surface = lamp.on([s, t]);
        let qs_map::TexDef::Standard { shift, scale, .. } = surface.texdef else {
            panic!("a standard texture")
        };
        assert_eq!(scale, [0.5, 0.5]);
        let [ss, st] = shift;
        assert_eq!((s / scale[0] + ss).rem_euclid(64.0), 0.0, "s at {s}");
        let far = t + theme::LAMP_SIZE;
        assert_eq!((-far / scale[1] + st).rem_euclid(64.0), 0.0, "t at {t}");
    }
    // A lamp of no light of the theme's is painted as it comes.
    let plain = theme::Lamp::plain(theme::surface("trim"));
    assert_eq!(plain.on([5.0, 7.0]), theme::surface("trim"));
}

// No spec statement: L-74, levels differ in their make: great rooms beside ordinary ones and
// junctions where corridors turn, the exit in rooms of more than one shape, and the hook at
// more than one place along the path
#[test]
fn levels_differ_in_scale_and_shape() {
    let mut halves = Vec::new();
    let mut exits = Vec::new();
    let mut junctions = 0;
    for seed in 0..32 {
        let level = level(seed, Size::Large);
        for room in &level.rooms {
            if room.shape == RoomShape::Junction {
                junctions += 1;
            }
        }
        exits.push(level.rooms[level.exit].shape);
        let textures = id_names();
        let request = Request {
            seed,
            size: Size::Large,
            textures: &textures,
            classes: &Classes::Any,
            name: "random",
            roster: Roster::Quake,
        };
        let mut rng = Rng::new(seed);
        let paints = theme::Paints::choose(&textures, &mut rng).unwrap();
        let has = layout::Has::of(&paints);
        let (plan, _) = request.best(has, &mut rng).unwrap();
        for room in &plan.rooms {
            halves.extend(room.half);
        }
    }
    let widest = halves.iter().copied().fold(0.0, f64::max);
    let narrowest = halves.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(widest >= 288.0, "no great room: {widest}");
    assert!(narrowest <= kit::JUNCTION_HALF, "no junction: {narrowest}");
    assert!(junctions > 0);
    exits.sort_by_key(|shape| shape.name());
    exits.dedup();
    assert!(exits.len() > 1, "the exit is always a {:?}", exits);
}

// No spec statement: L-74, a junction, a corridor's turn, is never an arena nor holds the
// teleporter back to the start: it has no place for monsters or a pad
#[test]
fn a_junction_is_only_a_way_through() {
    for seed in 0..48 {
        let textures = id_names();
        let request = Request {
            seed,
            size: Size::Large,
            textures: &textures,
            classes: &Classes::Any,
            name: "random",
            roster: Roster::Quake,
        };
        let mut rng = Rng::new(seed);
        let paints = theme::Paints::choose(&textures, &mut rng).unwrap();
        let has = layout::Has::of(&paints);
        let (plan, _) = request.best(has, &mut rng).unwrap();
        for room in &plan.rooms {
            if room.shape == RoomShape::Junction {
                assert_eq!(room.role, mission::Role::Way, "seed {seed}");
            }
        }
    }
}

// No spec statement: L-74, an arena's monsters stand in its places to stand, none where the
// room is stood in: each of a level's monsters that targets a counter is away from the counter
#[test]
fn an_arenas_monsters_stand_apart_from_its_stand() {
    for seed in 0..32 {
        for size in [Size::Medium, Size::Large] {
            let level = level(seed, size);
            let counters: Vec<DVec3> = level
                .map
                .entities
                .iter()
                .filter(|entity| entity.classname() == Some(b"trigger_counter".as_slice()))
                .map(qs_map::Entity::origin)
                .collect();
            for entity in &level.map.entities {
                let guards = entity
                    .value(b"target")
                    .is_some_and(|t| t.ends_with(b"_count"));
                if guards {
                    assert!(
                        !counters.contains(&entity.origin()),
                        "seed {seed} {size:?}: a guard on the arena's stand"
                    );
                }
            }
        }
    }
}

// No spec statement: L-74, levels take each form, and each is what it says: a canyon's
// courtyards open into each other as wide as they are, a lake level has its lake, a hub has the
// rooms of its keys and buttons off it
#[test]
fn levels_take_every_form() {
    let textures = id_names();
    let mut forms = Vec::new();
    for seed in 0..48 {
        let request = Request {
            seed,
            size: Size::Large,
            textures: &textures,
            classes: &Classes::Any,
            name: "random",
            roster: Roster::Quake,
        };
        let mut rng = Rng::new(seed);
        let paints = theme::Paints::choose(&textures, &mut rng).unwrap();
        let has = layout::Has::of(&paints);
        let (mut plan, report) = request.best(has, &mut rng).unwrap();
        plan.fit_passages();
        assert_eq!(report.form, plan.form, "seed {seed}");
        match plan.form {
            LevelForm::Hook => {}
            LevelForm::Canyon => {
                assert_eq!(plan.canyon.len(), 3, "seed {seed}");
                let open = plan
                    .links
                    .iter()
                    .filter(|link| link.span == layout::Span::Open)
                    .count();
                assert!(open > 0, "seed {seed}: no canyon opening");
            }
            LevelForm::Lake => {
                assert!(
                    plan.rooms.iter().any(|room| room.shape == RoomShape::Lake),
                    "seed {seed}"
                );
            }
            LevelForm::Hub => {
                let hub = plan.hub.unwrap();
                let wings = plan.links.iter().any(|link| {
                    link.from == hub
                        && plan.room_of(link.to).is_some_and(|room| {
                            matches!(room.role, mission::Role::Key(_) | mission::Role::Button(_))
                        })
                });
                assert!(wings, "seed {seed}: no wing off the hub");
            }
        }
        if !forms.contains(&plan.form) {
            forms.push(plan.form);
        }
    }
    assert_eq!(forms.len(), 4, "forms seen: {forms:?}");
}

// No spec statement: L-242, passages take every form: straight, a jog, an elbow and on the
// diagonal. A diagonal one joins two chambers at their cut corners, across the two cells that
// touch both, which hold no room; and every passage holds its form once fitted
#[test]
fn passages_take_every_form() {
    let textures = id_names();
    let mut forms = Vec::new();
    let mut off_middle = 0;
    for seed in 0..32 {
        for size in [Size::Small, Size::Medium, Size::Large] {
            let request = Request {
                seed,
                size,
                textures: &textures,
                classes: &Classes::Any,
                name: "random",
                roster: Roster::Quake,
            };
            let mut rng = Rng::new(seed);
            let paints = theme::Paints::choose(&textures, &mut rng).unwrap();
            let has = layout::Has::of(&paints);
            let (mut plan, _) = request.best(has, &mut rng).unwrap();
            plan.place_doorways(&mut rng);
            plan.fit_passages();
            off_middle += plan
                .links
                .iter()
                .filter(|link| link.over.iter().any(|over| over.abs() > 0.0))
                .count();
            for link in &plan.links {
                assert!(
                    plan.shortfall(link).unwrap() <= 0.0,
                    "seed {seed}: {link:?}"
                );
                // A doorway off the middle is where its wall is whole, in the room as fitted:
                // never in a gallery's cut corner or by a wall's end.
                if let layout::Heading::Wall(side) = link.heading {
                    for (end, wall, over) in [
                        (link.from, side, link.over[0]),
                        (link.to, side.opposite(), link.over[1]),
                    ] {
                        let room = plan.room_of(end).unwrap();
                        assert!(
                            over.abs() <= room.door_reach(wall),
                            "seed {seed}: {over} on a {}",
                            room.shape.name()
                        );
                    }
                }
                let form = match (link.heading, link.form) {
                    (layout::Heading::Corner(corner), form) => {
                        assert_eq!(form, layout::Form::Straight, "seed {seed}");
                        for end in [link.from, link.to] {
                            let room = plan.room_of(end).unwrap();
                            assert_eq!(room.shape, RoomShape::Chamber, "seed {seed}");
                        }
                        let from = plan.cells[link.from.place()];
                        for side in corner.sides() {
                            let beside = from.beside(side);
                            assert!(plan.kept.contains(&beside), "seed {seed}");
                            assert!(!plan.cells.contains(&beside), "seed {seed}: a room");
                        }
                        PassageForm::Diagonal
                    }
                    (layout::Heading::Wall(_), layout::Form::Straight) => PassageForm::Straight,
                    (layout::Heading::Wall(_), layout::Form::Jog(_)) => PassageForm::Jog,
                    (layout::Heading::Wall(_), layout::Form::Elbow(_)) => PassageForm::Elbow,
                };
                if !forms.contains(&form) {
                    forms.push(form);
                }
            }
            // No two passages meet outside a room, and none on the diagonal has a lift.
            let mut boxes: Vec<(layout::Link, DBounds)> = Vec::new();
            for link in &plan.links {
                let layout::Heading::Wall(_) = link.heading else {
                    assert_ne!(link.climb, layout::Climb::Lift, "seed {seed}");
                    continue;
                };
                let shell = Passage::of(&plan, link)
                    .and_then(|passage| passage.shell(0.0))
                    .unwrap();
                for (other, before) in &boxes {
                    let apart = (0..3).any(|axis| {
                        shell.maxs().get()[axis] <= before.mins().get()[axis]
                            || before.maxs().get()[axis] <= shell.mins().get()[axis]
                    });
                    assert!(apart, "seed {seed} {size:?}: {link:?} meets {other:?}");
                }
                boxes.push((*link, shell));
            }
        }
    }
    assert_eq!(forms.len(), 4, "forms seen: {forms:?}");
    assert!(off_middle > 0, "no doorway off the middle of its wall");
}

// No spec statement: L-74, a teleporter's pad keeps clear of the place the player, the key or
// the exit stands in its room, so the box standing there is not in the pad
#[test]
fn a_pad_keeps_clear_of_its_rooms_stand() {
    let librequake = names(&[
        "med_csl_brk10b",
        "med_csl_flr4_1",
        "med_csl_flr1_1",
        "med_csl_trm1",
        "med_door3b",
        "grk_wall1",
        "grk_flr4_2",
        "grk_brk15_f",
        "grk_trim1",
        "grk_door3",
        "may_blok1_1",
        "may_flr1_1",
        "may_blok2_1",
        "may_trm1_1",
        "may_door2_1",
        "t_wall1ba",
        "t_flor1a",
        "t_indent01",
        "t_metalsheeta",
        "t_trim1aa",
        "edoor01_1",
        "*lava1",
        "*slime1",
        "*water1",
        "sky5_blu",
        "trigger",
    ]);
    let mut pads = 0;
    for textures in [id_names(), librequake] {
        for seed in 0..40 {
            let level = Request {
                seed,
                size: Size::Medium,
                textures: &textures,
                classes: &Classes::Any,
                name: "random",
                roster: Roster::Quake,
            }
            .generate()
            .unwrap();
            for entity in &level.map.entities {
                if entity.classname() != Some(mission::TELEPORT.as_bytes()) {
                    continue;
                }
                pads += 1;
                let corners: Vec<DVec3> = entity.brushes().flat_map(Brush::vertices).collect();
                let [x, y] = [0, 1].map(|axis| {
                    let low = corners
                        .iter()
                        .map(|c| c.get()[axis])
                        .fold(f64::INFINITY, f64::min);
                    let high = corners
                        .iter()
                        .map(|c| c.get()[axis])
                        .fold(f64::NEG_INFINITY, f64::max);
                    (low + high) / 2.0
                });
                for room in &level.rooms {
                    let [sx, sy, _] = room.stand.get();
                    assert!(
                        (x - sx).abs() > PAD_CLEAR || (y - sy).abs() > PAD_CLEAR,
                        "seed {seed}: a pad at {x}, {y} by a stand at {sx}, {sy}"
                    );
                }
            }
        }
    }
    assert!(pads > 0);
}

// No spec statement: L-74, a weapon due in a room with no free place, as a junction has none,
// is placed in the next room that has one, so a level still hands out every weapon in order
#[test]
fn a_weapon_due_in_a_full_room_waits_for_the_next() {
    let mut rng = Rng::new(1);
    let mut armoury = Armoury::default();
    let at = |rooms| Depth { rooms, deepest: 6 };
    let weapons = |filled: &populate::Filled| -> Vec<&'static str> {
        filled
            .items
            .iter()
            .map(|item| item.classname)
            .filter(|classname| classname.starts_with("weapon_"))
            .collect()
    };
    let open = |_: &DBounds| true;
    let spots = populate::Floor {
        spots: &[
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(64.0, 0.0, 0.0),
            DVec3::new(128.0, 0.0, 0.0),
        ],
        clear: &open,
    };
    let mut muster = populate::Muster::default();
    let junction = Classes::Any.fill(
        Roster::Quake,
        at(1),
        &populate::Floor {
            spots: &[],
            clear: &open,
        },
        Some(&mut armoury),
        &mut muster,
        &mut rng,
    );
    assert!(weapons(&junction).is_empty());
    let next = Classes::Any.fill(
        Roster::Quake,
        at(2),
        &spots,
        Some(&mut armoury),
        &mut muster,
        &mut rng,
    );
    assert_eq!(weapons(&next), ["weapon_supershotgun"]);
    let again = Classes::Any.fill(
        Roster::Quake,
        at(2),
        &spots,
        Some(&mut armoury),
        &mut muster,
        &mut rng,
    );
    assert!(
        weapons(&again).is_empty(),
        "the nailgun is not due until 3 rooms in"
    );
    let secret = Classes::Any.fill(Roster::Quake, at(3), &spots, None, &mut muster, &mut rng);
    assert!(
        weapons(&secret).is_empty(),
        "a secret room or the exit hands out none"
    );
    let third = Classes::Any.fill(
        Roster::Quake,
        at(3),
        &spots,
        Some(&mut armoury),
        &mut muster,
        &mut rng,
    );
    assert_eq!(weapons(&third), ["weapon_nailgun"]);
}

// No spec statement: L-74, a passage too short for its climb is fitted when the larger of its
// rooms is down to its least: the other gives way, here a room on two levels whose raised side
// faces a lake a storey down, a climb of 192 that needs 256
#[test]
fn the_smaller_room_gives_way_when_the_larger_cannot() {
    let room = |middle, shape, floor, half, turned| layout::RoomPlan {
        middle,
        shape,
        floor,
        half,
        height: shape.least_height(),
        turned,
        depth: 0,
        role: mission::Role::Way,
        tower: None,
    };
    let lake_half = RoomShape::Lake.least_half();
    let mut plan = layout::Plan {
        rooms: vec![
            room(
                [0.0, 0.0],
                RoomShape::Lake,
                0.0,
                [lake_half, lake_half],
                layout::Side::East,
            ),
            room(
                [768.0, 0.0],
                RoomShape::Split,
                layout::STOREY,
                [352.0, 352.0],
                layout::Side::West,
            ),
        ],
        cells: Vec::new(),
        kept: Vec::new(),
        links: vec![layout::Link {
            from: layout::RoomId(0),
            to: layout::RoomId(1),
            heading: layout::Heading::Wall(layout::Side::East),
            doorway: layout::Doorway::Open,
            climb: layout::Climb::Stairs,
            span: layout::Span::Corridor,
            form: layout::Form::Straight,
            over: [0.0, 0.0],
        }],
        path: 2,
        hooks: Vec::new(),
        form: LevelForm::Hook,
        hub: None,
        canyon: Vec::new(),
    };
    let link = plan.links[0];
    assert!(plan.shortfall(&link).unwrap() > 0.0);
    plan.fit_passages();
    assert!(
        plan.shortfall(&link).unwrap() <= 0.0,
        "{:?}",
        plan.rooms[1].half
    );
    assert_eq!(plan.rooms[0].half, [lake_half, lake_half]);
}

/// Two halls side by side on one floor, `gap` apart, joined east by a passage of `form`; the
/// second hall `across` half wide along the wall the passage leaves.
fn two_halls(gap: f64, across: f64, form: layout::Form) -> layout::Plan {
    let half = RoomShape::Hall.least_half() + 64.0;
    let room = |middle, half| layout::RoomPlan {
        middle,
        shape: RoomShape::Hall,
        floor: 0.0,
        half,
        height: RoomShape::Hall.least_height(),
        turned: layout::Side::East,
        depth: 0,
        role: mission::Role::Way,
        tower: None,
    };
    layout::Plan {
        rooms: vec![
            room([0.0, 0.0], [half, 256.0]),
            room([half + gap + half, 0.0], [half, across]),
        ],
        cells: Vec::new(),
        kept: Vec::new(),
        links: vec![layout::Link {
            from: layout::RoomId(0),
            to: layout::RoomId(1),
            heading: layout::Heading::Wall(layout::Side::East),
            doorway: layout::Doorway::Open,
            climb: layout::Climb::Stairs,
            span: layout::Span::Corridor,
            form,
            over: [0.0, 0.0],
        }],
        path: 2,
        hooks: Vec::new(),
        form: LevelForm::Hook,
        hub: None,
        canyon: Vec::new(),
    }
}

// No spec statement: L-242, a bent passage that does not fit even when its rooms are down to
// their least is made straight, and its rooms keep the size they had, which a straight passage
// fits
#[test]
fn a_bend_that_cannot_fit_leaves_its_rooms_their_size() {
    let mut plan = two_halls(64.0, 256.0, layout::Form::Elbow(layout::Lean::Left));
    let before: Vec<[f64; 2]> = plan.rooms.iter().map(|room| room.half).collect();
    plan.fit_passages();
    assert_eq!(plan.links[0].form, layout::Form::Straight);
    let after: Vec<[f64; 2]> = plan.rooms.iter().map(|room| room.half).collect();
    assert_eq!(after, before);
    // One that fits once its rooms give way keeps its bend.
    let mut plan = two_halls(256.0, 256.0, layout::Form::Elbow(layout::Lean::Left));
    plan.fit_passages();
    assert_eq!(plan.links[0].form, layout::Form::Elbow(layout::Lean::Left));
    assert!(plan.shortfall(&plan.links[0]).unwrap() <= 0.0);
}

// No spec statement: L-242, a bend keeps in front of the walls of both its rooms, so it meets
// no passage out of another wall: beside a room too narrow for it, the passage is straight
#[test]
fn a_bend_keeps_in_front_of_its_rooms_walls() {
    for (form, fits) in [
        (layout::Form::Jog(layout::Lean::Right), 168.0),
        (layout::Form::Elbow(layout::Lean::Left), 200.0),
    ] {
        let mut plan = two_halls(512.0, fits - 8.0, form);
        plan.fit_passages();
        assert_eq!(plan.links[0].form, layout::Form::Straight, "{form:?}");
        let mut plan = two_halls(512.0, fits, form);
        plan.fit_passages();
        assert_eq!(plan.links[0].form, form);
    }
}

// No spec statement: L-74, once fitted every passage holds the stairs and landings of its
// climb: when the larger of its rooms is down to its least the other gives way
#[test]
fn every_passage_holds_its_stairs_once_fitted() {
    let textures = id_names();
    for size in [Size::Small, Size::Medium, Size::Large] {
        for seed in 0..64 {
            let request = Request {
                seed,
                size,
                textures: &textures,
                classes: &Classes::Any,
                name: "random",
                roster: Roster::Quake,
            };
            let mut rng = Rng::new(seed);
            let paints = theme::Paints::choose(&textures, &mut rng).unwrap();
            let has = layout::Has::of(&paints);
            let (mut plan, _) = request.best(has, &mut rng).unwrap();
            plan.fit_passages();
            for link in &plan.links {
                let short = plan.shortfall(link).unwrap();
                assert!(
                    short <= 0.0,
                    "{size:?} seed {seed}: a passage {short} short"
                );
            }
        }
    }
}

// No spec statement: L-74, a courtyard puts no pilaster in a canyon's opening: a wall open as
// wide as itself has none, and its two torches go with them
#[test]
fn a_canyon_opening_has_no_pilasters() {
    let plan = layout::RoomPlan {
        middle: [0.0, 0.0],
        shape: RoomShape::Court,
        floor: 0.0,
        half: [320.0, 320.0],
        height: RoomShape::Court.least_height(),
        turned: Side::East,
        depth: 0,
        role: mission::Role::Way,
        tower: None,
    };
    let wall = theme::surface("wall");
    let paints = theme::Paints::named(
        wall.clone(),
        wall.clone(),
        wall.clone(),
        wall.clone(),
        wall.clone(),
        None,
        Some(theme::surface("sky1")),
    );
    let torches = |open: &[Side]| {
        let mut mass = mass::Mass::of_blocks(
            &[DBounds::new(
                DVec3::new(-384.0, -384.0, -384.0),
                DVec3::new(384.0, 384.0, 704.0),
            )],
            &wall,
        )
        .unwrap();
        rooms::Room::new(&plan, rooms::Part::Way)
            .opened(open)
            .build(&mut mass, &paints)
            .unwrap()
            .torches
            .len()
    };
    assert_eq!(torches(&[]), 8);
    assert_eq!(torches(&[Side::East]), 6);
}

/// Large Hexen II levels of the seeds `0..8`, the game's classes all there (H2-30.6).
fn hexen2_levels() -> Vec<Level> {
    let textures = id_names();
    let classes = Classes::Named(Classes::wanted(Roster::Hexen2).map(str::to_owned).collect());
    (0..8)
        .map(|seed| {
            Request {
                seed,
                size: Size::Large,
                textures: &textures,
                classes: &classes,
                name: "random",
                roster: Roster::Hexen2,
            }
            .generate()
            .unwrap()
        })
        .collect()
}

// spec H2-30.2: Hexen II's monsters come in thirds of a level by the health their spawn
// functions give: the yellow spider, the fire imp and the archer first, the werepanther last
#[test]
fn hexen2_monsters_get_harder_by_their_health() {
    assert_eq!(
        Roster::Hexen2.tiers(),
        [
            &[
                "monster_spider_yellow_small",
                "monster_imp_fire",
                "monster_archer"
            ][..],
            &["monster_imp_ice", "monster_skull_wizard", "monster_mummy"][..],
            &[
                "monster_scorpion_black",
                "monster_medusa",
                "monster_werepanther"
            ][..],
        ]
    );
}

// spec H2-30.8: a Hexen II level names one of the three songs that every edition has, and no CD track of
// Quake's
#[test]
fn a_hexen2_level_has_a_song() {
    let mut songs = std::collections::BTreeSet::new();
    for level in hexen2_levels() {
        let world = level.map.entities.first().unwrap();
        assert_eq!(world.value(b"sounds"), None);
        songs.insert(world.value(b"MIDI").unwrap().to_vec());
    }
    let known = [&b"casa1"[..], b"casa2", b"egyp3"].map(<[u8]>::to_vec);
    assert!(songs.len() > 1, "{songs:?}");
    assert!(songs.iter().all(|song| known.contains(song)), "{songs:?}");
}

// spec H2-30.3: a Hexen II level is filled with Hexen II's monsters, weapons and supplies, and
// none of Quake's
#[test]
fn a_hexen2_level_holds_only_hexen2_classes() {
    let wanted: Vec<&str> = Classes::wanted(Roster::Hexen2).collect();
    let always = [
        "worldspawn",
        "info_player_start",
        "trigger_changelevel",
        "light",
    ];
    let mut placed = std::collections::BTreeSet::new();
    for level in hexen2_levels() {
        assert!(level.monsters > 0);
        for entity in &level.map.entities {
            let classname = String::from_utf8(entity.classname().unwrap().to_vec()).unwrap();
            assert!(
                always.contains(&classname.as_str()) || wanted.contains(&classname.as_str()),
                "{classname}"
            );
            placed.insert(classname);
        }
    }
    for needed in ["wp_weapon2", "item_mana_green", "monster_archer"] {
        assert!(placed.contains(needed), "{needed}");
    }
    for quake in [
        "weapon_supershotgun",
        "item_shells",
        "monster_army",
        "item_armor1",
    ] {
        assert!(!placed.contains(quake), "{quake}");
    }
}

// spec H2-30.4: a Hexen II level's secret room holds the Tome of Power, not Quake's megahealth
#[test]
fn a_hexen2_secret_holds_the_tome_of_power() {
    let levels = hexen2_levels();
    assert!(levels.iter().any(|level| level.report.secrets > 0));
    for level in levels {
        let tomes = level
            .map
            .entities
            .iter()
            .filter(|entity| entity.classname() == Some(b"art_tomeofpower"))
            .count();
        assert_eq!(tomes, level.report.secrets);
        assert!(
            level
                .map
                .entities
                .iter()
                .all(|entity| entity.value(b"spawnflags") != Some(b"2")
                    || entity.classname() != Some(b"item_health"))
        );
    }
}

// spec H2-30.5: a Hexen II level locks no door with a key, which its code does not define, and
// keeps the button and the arena
#[test]
fn a_hexen2_level_locks_no_door_with_a_key() {
    let wanted: Vec<&str> = Classes::wanted(Roster::Hexen2).collect();
    assert!(!wanted.contains(&"item_key1") && !wanted.contains(&"item_key2"));
    let mut locks = Vec::new();
    for level in hexen2_levels() {
        locks.extend(level.report.locks);
    }
    assert!(!locks.is_empty());
    assert!(
        locks
            .iter()
            .all(|lock| matches!(lock, LockKind::Button | LockKind::Arena)),
        "{locks:?}"
    );
}

// No spec statement: L-203, the exit stands on the game's slipgate when it has one, inside its
// trigger and on its floor, so a player sees where the level ends; the rest of the level is the
// same without it
#[test]
fn the_exit_stands_on_a_slipgate_when_the_game_has_one() {
    let make = |extra: &[&str]| {
        let mut textures = id_names();
        textures.extend(names(extra));
        Request {
            seed: 3,
            size: Size::Small,
            textures: &textures,
            classes: &Classes::Any,
            name: "random",
            roster: Roster::Quake,
        }
        .generate()
        .unwrap()
    };
    let bounds = |brush: &qs_map::Brush| {
        let around = DBounds::around(&brush.vertices()).unwrap();
        (around.mins(), around.maxs())
    };
    let gates = |level: &Level| -> Vec<(DVec3, DVec3)> {
        level
            .map
            .world()
            .unwrap()
            .brushes()
            .filter(|brush| {
                brush
                    .faces
                    .iter()
                    .any(|face| face.texture() == b"*teleport")
            })
            .map(bounds)
            .collect()
    };
    let plain = make(&[]);
    let gated = make(&["*teleport"]);
    assert!(gates(&plain).is_empty());
    let [(min, max)] = gates(&gated)[..] else {
        panic!("one slipgate: {:?}", gates(&gated));
    };
    let exit = gated
        .map
        .entities
        .iter()
        .find(|entity| entity.classname() == Some(b"trigger_changelevel"))
        .and_then(|entity| entity.brushes().next())
        .map(bounds)
        .unwrap();
    assert!(
        [Axis::X, Axis::Y]
            .into_iter()
            .all(|axis| exit.0[axis] < min[axis] && max[axis] < exit.1[axis])
    );
    assert_eq!(min.z(), exit.0.z(), "on the exit's floor");
    assert_eq!(plain.map.entities.len(), gated.map.entities.len());
    assert_eq!(plain.brushes + 1, gated.brushes);
}

// spec EDICT-8.4: a level's monsters are 46% on every skill, 29% on Normal and Hard
// (SPAWNFLAG_NOT_EASY 256) and 25% on Hard alone (with SPAWNFLAG_NOT_MEDIUM 512), evenly spread
#[test]
fn a_rooms_monsters_thin_out_by_skill() {
    use crate::populate::{Muster, Skills};
    // Monster i steps 46 hundredths round: 0, 46, 92, 38, 84, 30, 76, 22.
    let mut muster = Muster::default();
    let first: Vec<Skills> = (0..8).map(|_| muster.next()).collect();
    assert_eq!(
        first,
        [
            Skills::Every,
            Skills::NotEasy,
            Skills::HardOnly,
            Skills::Every,
            Skills::HardOnly,
            Skills::Every,
            Skills::HardOnly,
            Skills::Every,
        ]
    );
    let mut muster = Muster::default();
    let hundred: Vec<Skills> = (0..100).map(|_| muster.next()).collect();
    let count = |skills| hundred.iter().filter(|&&each| each == skills).count();
    assert_eq!(
        [
            count(Skills::Every),
            count(Skills::NotEasy),
            count(Skills::HardOnly)
        ],
        [46, 30, 24]
    );
    let flags = |roster| {
        [Skills::Every, Skills::NotEasy, Skills::HardOnly].map(|skills| skills.flags(roster))
    };
    assert_eq!(flags(Roster::Quake), [0, 256, 768]);
    // spec H2-13.8: Hexen II's SPAWNFLAG_NOT_EASY 0x1000 and SPAWNFLAG_NOT_MEDIUM 0x2000
    assert_eq!(flags(Roster::Hexen2), [0, 0x1000, 0x3000]);
}

// spec EDICT-8.4: a level's monsters on Easy and on Normal are about id1's shares of those on
// Hard, 46% and 75% (docs/level-study.md); one in ambush keeps its flag 1 beside them
#[test]
fn a_levels_monsters_are_split_by_skill() {
    let [mut easy, mut normal, mut hard] = [0_u32; 3];
    for seed in 0..8 {
        let level = level(seed, Size::Large);
        for entity in &level.map.entities {
            let Some(classname) = entity.classname() else {
                continue;
            };
            if !classname.starts_with(b"monster_") {
                continue;
            }
            let flags: u32 = entity.value(b"spawnflags").map_or(0, |value| {
                std::str::from_utf8(value).unwrap().parse().unwrap()
            });
            assert_eq!(flags & !(1 | 256 | 512), 0, "seed {seed}: {flags}");
            hard += 1;
            normal += u32::from(flags & 512 == 0);
            easy += u32::from(flags & 256 == 0);
        }
    }
    assert!(hard > 0);
    let share = |count: u32| f64::from(count) / f64::from(hard);
    assert!(
        (0.40..=0.60).contains(&share(easy)),
        "easy {easy} of {hard}"
    );
    assert!(
        (0.65..=0.85).contains(&share(normal)),
        "normal {normal} of {hard}"
    );
}

// No spec statement: L-258, the last room of a level left by a passage leaves rock past every wall
// for one that is seen as a way on, however large the room is drawn; the same seed's room is as it
// was where the level is left from inside the room
#[test]
fn a_last_room_left_by_a_passage_has_rock_for_it() {
    let has = layout::Has {
        liquid: layout::Liquid::Water,
        sky: layout::Sky::There,
        exit: layout::ExitBy::Passage,
    };
    let mut great = 0_usize;
    for seed in 0..200 {
        for size in [Size::Small, Size::Medium, Size::Large] {
            let draw = |has| Plan::draw(size, has, &mut Rng::new(seed)).unwrap();
            let halves = |plan: &Plan| plan.rooms[plan.path - 1].half;
            let inside = halves(&draw(has.left_by(layout::ExitBy::Room)));
            let left = halves(&draw(has));
            assert_eq!(left, inside.map(|half| half.min(320.0)), "{seed} {size:?}");
            let rock = layout::HALF_CELL - left[0].max(left[1]) - EXIT_WAY_ROCK;
            assert!(rock >= EXIT_WAY_LEAST, "{seed} {size:?}: {rock}");
            great += usize::from(inside[0].min(inside[1]) > 320.0);
        }
    }
    assert!(great > 0, "no room as wide as its cell holds was drawn");
}

// No spec statement: L-269, the words the commands read and write a generated level's parts as
#[test]
fn level_words() {
    use serde_json::json;

    let words = json!([
        "hall", "chamber", "pit", "split", "court", "cross", "vault", "atrium", "junction", "lake",
        "turn", "tower", "arcade", "diamond", "gallery"
    ]);
    let values = [
        RoomShape::Hall,
        RoomShape::Chamber,
        RoomShape::Pit,
        RoomShape::Split,
        RoomShape::Court,
        RoomShape::Cross,
        RoomShape::Vault,
        RoomShape::Atrium,
        RoomShape::Junction,
        RoomShape::Lake,
        RoomShape::Turn,
        RoomShape::Tower,
        RoomShape::Arcade,
        RoomShape::Diamond,
        RoomShape::Gallery,
    ];
    assert_eq!(serde_json::to_value(values).unwrap(), words);
    assert_eq!(
        serde_json::from_value::<[RoomShape; 15]>(words).unwrap(),
        values
    );
    let words = json!([
        "bays", "braziers", "cornice", "skirting", "columns", "arches", "fixtures", "beams",
        "frames"
    ]);
    let values = [
        RoomPart::Bays,
        RoomPart::Braziers,
        RoomPart::Cornice,
        RoomPart::Skirting,
        RoomPart::Columns,
        RoomPart::Arches,
        RoomPart::Fixtures,
        RoomPart::Beams,
        RoomPart::Frames,
    ];
    assert_eq!(serde_json::to_value(values).unwrap(), words);
    assert_eq!(
        serde_json::from_value::<[RoomPart; 9]>(words).unwrap(),
        values
    );
    let words = json!(["east", "north", "west", "south"]);
    let values = [Side::East, Side::North, Side::West, Side::South];
    assert_eq!(serde_json::to_value(values).unwrap(), words);
    assert_eq!(serde_json::from_value::<[Side; 4]>(words).unwrap(), values);
    let words = json!(["square", "arch"]);
    let values = [Arch::Square, Arch::Cut];
    assert_eq!(serde_json::to_value(values).unwrap(), words);
    assert_eq!(serde_json::from_value::<[Arch; 2]>(words).unwrap(), values);
    let words = json!(["none", "door", "locked"]);
    let values = [Door::None, Door::Plain, Door::Locked];
    assert_eq!(serde_json::to_value(values).unwrap(), words);
    assert_eq!(serde_json::from_value::<[Door; 3]>(words).unwrap(), values);
    let words = json!(["small", "medium", "large"]);
    let values = [Size::Small, Size::Medium, Size::Large];
    assert_eq!(serde_json::to_value(values).unwrap(), words);
    assert_eq!(serde_json::from_value::<[Size; 3]>(words).unwrap(), values);
    let words = json!(["silver_key", "gold_key", "button", "arena"]);
    let values = [
        LockKind::SilverKey,
        LockKind::GoldKey,
        LockKind::Button,
        LockKind::Arena,
    ];
    assert_eq!(serde_json::to_value(values).unwrap(), words);
    assert_eq!(
        serde_json::from_value::<[LockKind; 4]>(words).unwrap(),
        values
    );
    let words = json!(["hook", "hub", "lake", "canyon"]);
    let values = [
        LevelForm::Hook,
        LevelForm::Hub,
        LevelForm::Lake,
        LevelForm::Canyon,
    ];
    assert_eq!(serde_json::to_value(values).unwrap(), words);
    assert_eq!(
        serde_json::from_value::<[LevelForm; 4]>(words).unwrap(),
        values
    );
}

// No spec statement: L-233, the size's name in a level's default file name
#[test]
fn size_names() {
    assert_eq!(
        [Size::Small, Size::Medium, Size::Large].map(Size::name),
        ["small", "medium", "large"]
    );
}

// spec H2-30.7: a lake built by theme holds water whatever the theme's pits do, Quake's or Hexen II's,
// and a game with no water gives it none
#[test]
fn a_lake_by_theme_holds_the_games_water() {
    let hexen = |waters: &[&str]| -> Vec<String> {
        [
            &["rtex184", "rtex390", "sky001", "*lava000", "*skulls"],
            waters,
        ]
        .concat()
        .into_iter()
        .map(str::to_owned)
        .collect()
    };
    let lake = |names: &[String], seed| {
        crate::Textures::themed(names, seed, Some(crate::RoomShape::Lake))
            .unwrap()
            .liquid
    };
    for seed in 0..12 {
        assert_eq!(lake(&id_names(), seed).as_deref(), Some("*water1"));
        assert_eq!(
            lake(&hexen(&["*rtex078"]), seed).as_deref(),
            Some("*rtex078")
        );
        assert_eq!(
            lake(&hexen(&["*lowlight"]), seed).as_deref(),
            Some("*lowlight")
        );
        assert_eq!(lake(&hexen(&[]), seed), None);
    }
    let pits: std::collections::BTreeSet<Option<String>> = (0..12)
        .map(|seed| {
            crate::Textures::themed(&hexen(&["*rtex078"]), seed, None)
                .unwrap()
                .liquid
        })
        .collect();
    assert_eq!(pits.len(), 2, "a pit's liquid is drawn: {pits:?}");
}
