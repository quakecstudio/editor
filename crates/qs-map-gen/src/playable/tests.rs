// SPDX-License-Identifier: GPL-3.0-or-later

//! The playability check on maps built for each finding: a room with the player start at its
//! west end and the exit at its east end, and what each test puts between them.

#![expect(
    clippy::unwrap_used,
    clippy::unwrap_in_result,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    reason = "test code: a failed unwrap or index is a failed test, and the room's units fit"
)]

use qs_bsp::{Bsp, BspFormat, BspLoader};
use qs_map::{Affine, Brush, Entity, Item, MapFile, Surface, TexDef, TextureLock};
use qs_sim::Motion;
use qs_units::{Axis, Bounds, DBounds, DVec3, Vec3};

use super::{
    CLIMB, Door, ExitReach, Explored, FEET, FINE, Graph, Ground, Held, JUMP, Jumps, LEAP,
    LiftTravel, LiftTrigger, Mover, Moves, Open, PlayError, Playability, Push, Round, Search,
    Skill, Sought, Starts, Stays, Touch, Train, TriggerReach, Volume, Wading,
};

mod locks;
mod new_plat;

/// The room's half length, half width and height.
const LONG: f64 = 512.0;
const WIDE: f64 = 128.0;
const HIGH: f64 = 256.0;
/// How thick its walls are.
const WALL: f64 = 16.0;
/// Where the player starts.
const START: &str = "-400 0 24";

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

fn cuboid(min: [f64; 3], max: [f64; 3]) -> Brush {
    Brush::cuboid(
        DBounds::new(DVec3::from_array(min), DVec3::from_array(max)),
        &rock(),
    )
    .unwrap()
}

/// An entity of `classname` with `pairs` and `brushes`.
fn entity(classname: &str, pairs: &[(&str, &str)], brushes: Vec<Brush>) -> Entity {
    let mut entity = Entity::new();
    entity.set(b"classname", classname.as_bytes()).unwrap();
    for (key, value) in pairs {
        entity.set(key.as_bytes(), value.as_bytes()).unwrap();
    }
    entity.items.extend(brushes.into_iter().map(Item::Brush));
    entity
}

/// An entity named by its place in the lump, which a compile of these maps keeps.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the check names entities through an Option"
)]
fn lump(place: usize) -> Option<usize> {
    Some(place)
}

/// What a test builds in the room.
#[derive(Default)]
struct Room {
    /// The world's brushes besides the room's; a floor at height 0 when `floor` is empty.
    world: Vec<Brush>,
    /// The floor's brushes, in place of a whole floor.
    floor: Vec<Brush>,
    /// The entities besides the start and the exit.
    entities: Vec<Entity>,
}

impl Room {
    /// The room's map: sealed, the start at its west end and a `trigger_changelevel` across
    /// its east end.
    fn map(self) -> Vec<u8> {
        let bottom = -HIGH;
        let mut brushes = vec![
            cuboid(
                [-LONG - WALL, -WIDE - WALL, bottom - WALL],
                [LONG + WALL, WIDE + WALL, bottom],
            ),
            cuboid(
                [-LONG - WALL, -WIDE - WALL, HIGH],
                [LONG + WALL, WIDE + WALL, HIGH + WALL],
            ),
            cuboid(
                [-LONG - WALL, -WIDE - WALL, bottom],
                [-LONG, WIDE + WALL, HIGH],
            ),
            cuboid(
                [LONG, -WIDE - WALL, bottom],
                [LONG + WALL, WIDE + WALL, HIGH],
            ),
            cuboid([-LONG, -WIDE - WALL, bottom], [LONG, -WIDE, HIGH]),
            cuboid([-LONG, WIDE, bottom], [LONG, WIDE + WALL, HIGH]),
        ];
        if self.floor.is_empty() {
            brushes.push(cuboid([-LONG, -WIDE, bottom], [LONG, WIDE, 0.0]));
        } else {
            brushes.extend(self.floor);
        }
        brushes.extend(self.world);
        let mut file = MapFile::new();
        file.push_entity(entity("worldspawn", &[], brushes));
        file.push_entity(entity(
            "info_player_start",
            &[("origin", START)],
            Vec::new(),
        ));
        file.push_entity(entity(
            "trigger_changelevel",
            &[("map", "next")],
            vec![cuboid([400.0, -WIDE, 0.0], [480.0, WIDE, 128.0])],
        ));
        for entity in self.entities {
            file.push_entity(entity);
        }
        file.to_bytes()
    }

    /// The map compiled and checked with `moves`.
    fn checked(self, moves: Moves) -> Result<Playability<usize>, PlayError> {
        self.checked_in(BspFormat::Quake, moves)
    }

    /// The map compiled in `format`, that of the game it is for, and checked with `moves`.
    fn checked_in(self, format: BspFormat, moves: Moves) -> Result<Playability<usize>, PlayError> {
        let compiled = qs_map_bsp::Compiler::default()
            .for_game(format)
            .compile(&self.map(), None)
            .unwrap();
        let bytes: &'static [u8] = Box::leak(compiled.bsp.into_boxed_slice());
        let bsp = Bsp::read_format(bytes, BspLoader::default(), format, &[]).unwrap();
        let bsp: &'static Bsp<'static> = Box::leak(Box::new(bsp));
        Ground::new(bsp, moves, Skill::Normal)?.playability(lump)
    }
}

/// A wall across the room at x 0 to 16 with a door of `pairs` in its middle, which opens
/// upward (`angle` -1).
fn walled(pairs: &[(&str, &str)]) -> (Vec<Brush>, Entity) {
    let wall = vec![
        cuboid([0.0, -WIDE, 0.0], [16.0, -32.0, HIGH]),
        cuboid([0.0, 32.0, 0.0], [16.0, WIDE, HIGH]),
        cuboid([0.0, -32.0, 128.0], [16.0, 32.0, HIGH]),
    ];
    let mut door = entity(
        "func_door",
        pairs,
        vec![cuboid([0.0, -32.0, 0.0], [16.0, 32.0, 128.0])],
    );
    door.set(b"angle", b"-1").unwrap();
    (wall, door)
}

// No spec statement: L-77, an open room is finished: the exit is reached, nothing is a trap
#[test]
fn an_open_room_can_be_finished() {
    let found = Room::default().checked(Moves::Player).unwrap();
    assert_eq!(found.exit, ExitReach::Reached);
    assert_eq!(found.traps, Vec::new());
    assert_eq!(found.unreached, Vec::new());
    assert_eq!(found.not_judged, Vec::new());
    assert_eq!(found.exits, vec![2]);
}

// No spec statement: L-77, an exit behind a door whose key is behind that door is not reached,
// and with the key in front of the door it is (doors.qc, DOOR_GOLD_KEY 8)
#[test]
fn a_key_behind_its_own_door_keeps_the_exit_out_of_reach() {
    let behind = |x: &str| {
        let (wall, door) = walled(&[("spawnflags", "8")]);
        let key = entity("item_key2", &[("origin", &format!("{x} 0 24"))], Vec::new());
        Room {
            world: wall,
            entities: vec![door, key],
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap()
    };
    let locked = behind("200");
    assert_eq!(locked.exit, ExitReach::NotReached);
    assert_eq!(locked.unreached.len(), 1, "{:?}", locked.unreached);
    assert_eq!(locked.unreached[0].kind, Sought::Key);
    assert_eq!(behind("-200").exit, ExitReach::Reached);
}

// spec BOT-2.23, BOT-2.27: a door a touch does not open, one fired by name, one shot open or a
// secret door, is kept as shut where the map places it, and so is a key door, which the running
// game tells is shut to a walker without its key; a door a touch opens and one that starts open,
// which firing shuts, are not
#[test]
fn the_doors_no_touch_opens_are_kept_as_shut() {
    let shut = |classname: &str, pairs: &[(&str, &str)]| {
        let (wall, mut door) = walled(pairs);
        door.set(b"classname", classname.as_bytes()).unwrap();
        let map = Room {
            world: wall,
            entities: vec![door],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        ground.shut.iter().map(|door| door.rest).collect::<Vec<_>>()
    };
    assert_eq!(shut("func_door", &[]), [], "a touch opens it");
    let rest = [Vec3::default()];
    assert_eq!(
        shut("func_door", &[("spawnflags", "8")]),
        rest,
        "a key opens it"
    );
    assert_eq!(shut("func_door", &[("targetname", "gate")]), rest);
    assert_eq!(shut("func_door", &[("health", "10")]), rest);
    assert_eq!(shut("func_door_secret", &[]), rest);
    assert_eq!(
        shut("func_door", &[("targetname", "gate"), ("spawnflags", "1")]),
        [],
        "it starts open"
    );
}

// spec BOT-2.23: a fired door past the doors the graph tells apart is not judged, so it is not
// kept as shut
#[test]
fn a_door_past_the_most_is_not_kept_as_shut() {
    let doors = (0..=super::MOST_DOORS)
        .map(|n| {
            let x = f64::from(u32::try_from(n).unwrap()) * 32.0 - 2048.0;
            entity(
                "func_door",
                &[("targetname", &format!("gate{n}")), ("spawnflags", "4")],
                vec![cuboid([x, 400.0, 0.0], [x + 16.0, 432.0, 64.0])],
            )
        })
        .collect();
    let map = Room {
        entities: doors,
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    assert_eq!(ground.shut.len(), super::MOST_DOORS);
    assert_eq!(ground.unjudged.len(), 1, "{:?}", ground.unjudged);
}

// spec BOT-2.27: both halves of a key double door are kept as shut where the map places them,
// though only one half names the key: touching that half with the key opens both (`LinkDoors`),
// and the other's own touch opens nothing
#[test]
fn a_key_double_door_is_kept_as_shut() {
    let (wall, _) = walled(&[]);
    let half = |y: [f64; 2], pairs: &[(&str, &str)]| {
        let mut door = entity(
            "func_door",
            pairs,
            vec![cuboid([0.0, y[0], 0.0], [16.0, y[1], 128.0])],
        );
        door.set(b"angle", b"-1").unwrap();
        door
    };
    let map = Room {
        world: wall,
        entities: vec![
            half([-32.0, 0.0], &[("spawnflags", "8")]),
            half([0.0, 32.0], &[]),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    assert_eq!(ground.doors.len(), 2);
    assert_eq!(ground.shut.len(), 2);
}

// spec BOT-2.6: Hipnotic's func_togglewall blocks the way until a button fires it, one with
// START_OFF never does, and one nothing names always does (hip_part.qc, blocker_use)
#[test]
fn a_toggled_wall_blocks_until_fired() {
    let exit = |pairs: &[(&str, &str)], pressed: bool| {
        let wall = entity(
            "func_togglewall",
            pairs,
            vec![cuboid([0.0, -WIDE, 0.0], [16.0, WIDE, HIGH])],
        );
        let mut entities = vec![wall];
        if pressed {
            entities.push(entity(
                "func_button",
                &[("target", "field")],
                vec![cuboid([-300.0, -WIDE, 0.0], [-284.0, -WIDE + 8.0, 64.0])],
            ));
        }
        let found = Room {
            entities,
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap();
        assert_eq!(found.not_judged, Vec::new());
        found.exit
    };
    let named = ("targetname", "field");
    assert_eq!(exit(&[named], false), ExitReach::NotReached);
    assert_eq!(exit(&[named], true), ExitReach::Reached);
    assert_eq!(exit(&[], true), ExitReach::NotReached);
    assert_eq!(exit(&[("spawnflags", "1")], false), ExitReach::Reached);
    for pressed in [false, true] {
        assert_eq!(
            exit(&[("spawnflags", "1"), named], pressed),
            ExitReach::Reached
        );
    }
}

// spec BOT-2.12: a button fires a mod's target2, target3 and target4 as it fires its target
#[test]
fn a_mods_further_targets_are_fired() {
    for (key, exit) in [
        ("target2", ExitReach::Reached),
        ("target3", ExitReach::Reached),
        ("target4", ExitReach::Reached),
        ("target5", ExitReach::NotReached),
    ] {
        let wall = entity(
            "func_togglewall",
            &[("targetname", "field")],
            vec![cuboid([0.0, -WIDE, 0.0], [16.0, WIDE, HIGH])],
        );
        let button = entity(
            "func_button",
            &[("target", "other"), (key, "field")],
            vec![cuboid([-300.0, -WIDE, 0.0], [-284.0, -WIDE + 8.0, 64.0])],
        );
        let found = Room {
            entities: vec![wall, button],
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap();
        assert_eq!(found.exit, exit, "{key}");
    }
}

/// The room with a shelf 144 high from x 96 to 300 holding a health box, and before it a block
/// 64 high from x 32 to 96, a `func_door` of `angle` with a `lip` of -16, which opens 80 up,
/// its top level with the shelf, when `angle` is -1, and as far east when 0.
fn shelf(angle: &str) -> Playability<usize> {
    let shelf = cuboid([96.0, -WIDE, 0.0], [300.0, WIDE, 144.0]);
    let door = entity(
        "func_door",
        &[("angle", angle), ("lip", "-16")],
        vec![cuboid([32.0, -32.0, 0.0], [96.0, 32.0, 64.0])],
    );
    let health = entity("item_health", &[("origin", "200 0 160")], Vec::new());
    Room {
        world: vec![shelf],
        entities: vec![door, health],
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap()
}

// No spec statement: L-77, a door that opens upward carries a player standing on it up, as a
// lift does, so the shelf it rises to is reached; one that opens sideways carries no one
#[test]
fn a_door_that_rises_is_a_lift() {
    assert_eq!(shelf("-1").unreached, Vec::new());
    assert_eq!(shelf("0").unreached.len(), 1);
}

// No spec statement: L-77, the top of a lift that reaches under a wall beside its shaft is not a
// way through the wall: the shelf's health box is past a wall that the door goes under
#[test]
fn a_lift_under_a_wall_is_no_way_through_it() {
    let found = |walled: &[qs_map::Brush]| {
        let door = entity(
            "func_door",
            &[("angle", "-1"), ("lip", "-16")],
            vec![cuboid([-32.0, -WIDE, 0.0], [160.0, WIDE, 64.0])],
        );
        let health = entity("item_health", &[("origin", "200 0 160")], Vec::new());
        let mut world = vec![cuboid([160.0, -WIDE, 0.0], [300.0, WIDE, 136.0])];
        world.extend(walled.iter().cloned());
        Room {
            world,
            entities: vec![door, health],
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap()
        .unreached
        .len()
    };
    assert_eq!(found(&[]), 0);
    let wall = cuboid([64.0, -WIDE, 144.0], [136.0, WIDE, HIGH]);
    assert_eq!(found(&[wall]), 1);
}

// No spec statement: L-77, a door 64 deep that rises into the wall over its doorway carries no
// one up into the wall: the player walks through it to the exit
#[test]
fn a_door_rising_into_a_wall_is_walked_through() {
    let wall = vec![
        cuboid([0.0, -WIDE, 0.0], [64.0, -32.0, HIGH]),
        cuboid([0.0, 32.0, 0.0], [64.0, WIDE, HIGH]),
        cuboid([0.0, -32.0, 128.0], [64.0, 32.0, HIGH]),
    ];
    let mut door = entity(
        "func_door",
        &[],
        vec![cuboid([0.0, -32.0, 0.0], [64.0, 32.0, 128.0])],
    );
    door.set(b"angle", b"-1").unwrap();
    let found = Room {
        world: wall,
        entities: vec![door],
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap();
    assert_eq!(found.exit, ExitReach::Reached);
}

// No spec statement: L-77, bars 64 deep and 80 high between two walls that rise into the open
// space over them carry a player on them up, but one under them in the gap walks on: the route
// east goes along the floor through the gap, never up over the bars' top
#[test]
fn bars_rising_into_open_space_are_walked_through() {
    let wall = vec![
        cuboid([0.0, -WIDE, 0.0], [64.0, -32.0, HIGH]),
        cuboid([0.0, 32.0, 0.0], [64.0, WIDE, HIGH]),
    ];
    let mut door = entity(
        "func_door",
        &[],
        vec![cuboid([0.0, -32.0, 0.0], [64.0, 32.0, 80.0])],
    );
    door.set(b"angle", b"-1").unwrap();
    let map = Room {
        world: wall,
        entities: vec![door],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let start = ground.spawns()[0];
    let graph = ground.graph(&[start]).unwrap();
    let route = graph
        .route(
            graph.nearest(start).unwrap(),
            graph.nearest(Vec3::new(300.0, 0.0, 24.0)).unwrap(),
        )
        .unwrap();
    let highest = route
        .points()
        .iter()
        .map(|point| point.z())
        .fold(f32::MIN, f32::max);
    let points = route.points();
    assert!(highest < 64.0, "{points:?}");
    assert!(points.last().unwrap()[Axis::X] >= 288.0, "{points:?}");
}

// No spec statement: L-77, a door with a targetname opens once something fires it: a
// trigger_once the player walks into, through a trigger_relay (triggers.qc)
#[test]
fn a_door_opens_when_a_trigger_fires_it_through_a_relay() {
    let fired = |trigger: bool| {
        let (wall, door) = walled(&[("targetname", "gate")]);
        let relay = entity(
            "trigger_relay",
            &[
                ("targetname", "pass"),
                ("target", "gate"),
                ("origin", "0 0 300"),
            ],
            Vec::new(),
        );
        let mut entities = vec![door, relay];
        if trigger {
            entities.push(entity(
                "trigger_once",
                &[("target", "pass")],
                vec![cuboid([-300.0, -WIDE, 0.0], [-280.0, WIDE, 64.0])],
            ));
        }
        Room {
            world: wall,
            entities,
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap()
        .exit
    };
    assert_eq!(fired(true), ExitReach::Reached);
    assert_eq!(fired(false), ExitReach::NotReached);
}

// No spec statement: L-77, a secret no way leads into is never reached
#[test]
fn a_secret_with_no_way_in_is_never_reached() {
    // A closet sealed on every side, the secret inside it.
    let closet = vec![
        cuboid([-100.0, 40.0, 0.0], [100.0, 48.0, 128.0]),
        cuboid([-100.0, 40.0, 128.0], [100.0, WIDE, 136.0]),
        cuboid([-108.0, 40.0, 0.0], [-100.0, WIDE, 136.0]),
        cuboid([100.0, 40.0, 0.0], [108.0, WIDE, 136.0]),
    ];
    let secret = entity(
        "trigger_secret",
        &[],
        vec![cuboid([-32.0, 64.0, 0.0], [32.0, 112.0, 64.0])],
    );
    let found = Room {
        world: closet,
        entities: vec![secret],
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap();
    assert_eq!(found.exit, ExitReach::Reached);
    assert_eq!(found.unreached.len(), 1, "{:?}", found.unreached);
    assert_eq!(found.unreached[0].kind, Sought::Secret);
    assert_eq!(found.unreached[0].entity, 3);
}

/// The room with a ledge `height` high along its north side and a health box on it.
fn ledge(height: f64, moves: Moves) -> Playability<usize> {
    let ledge = vec![cuboid([100.0, 32.0, 0.0], [300.0, WIDE, height])];
    let health = entity(
        "item_health",
        &[("origin", &format!("200 80 {height}"))],
        Vec::new(),
    );
    Room {
        world: ledge,
        entities: vec![health],
        ..Room::default()
    }
    .checked(moves)
    .unwrap()
}

// No spec statement: L-77, an item on a ledge higher than a player jumps is never reached, and
// one on a ledge as high as the jump is
#[test]
fn an_item_above_the_jump_is_never_reached() {
    let high = ledge(f64::from(JUMP) + 1.0, Moves::Player);
    assert_eq!(high.unreached.len(), 1, "{:?}", high.unreached);
    assert_eq!(high.unreached[0].kind, Sought::Item);
    assert_eq!(high.unreached[0].classname, "item_health");
    assert_eq!(ledge(f64::from(JUMP), Moves::Player).unreached, Vec::new());
    // The generator's moves take no jump: a ledge above a step is out of reach.
    assert_eq!(ledge(f64::from(JUMP), Moves::Generator).unreached.len(), 1);
}

/// The room with a pit `depth` deep beside the way to the exit, which it does not cross.
fn pit(depth: f64, moves: Moves) -> Playability<usize> {
    let bottom = -HIGH;
    let floor = vec![
        cuboid([-LONG, -WIDE, bottom], [LONG, WIDE, -depth]),
        cuboid([-LONG, -WIDE, -depth], [-64.0, WIDE, 0.0]),
        cuboid([64.0, -WIDE, -depth], [LONG, WIDE, 0.0]),
        cuboid([-64.0, -32.0, -depth], [64.0, WIDE, 0.0]),
    ];
    Room {
        floor,
        ..Room::default()
    }
    .checked(moves)
    .unwrap()
}

// No spec statement: L-77, a pit deeper than a player jumps, with no way out, is a trap whose
// point is inside it; the same pit a unit shallower than the jump is not
#[test]
fn a_pit_deeper_than_the_jump_is_a_trap() {
    let deep = pit(f64::from(JUMP) + 1.0, Moves::Player);
    assert_eq!(deep.exit, ExitReach::Reached);
    assert_eq!(deep.traps.len(), 1, "{:?}", deep.traps);
    let [x, y, z] = deep.traps[0].at.get();
    assert!(
        (-64.0..=64.0).contains(&x) && (-WIDE as f32..=-32.0).contains(&y),
        "{x} {y}"
    );
    assert!(z < 0.0, "the point is in the pit: {z}");
    let shallow = pit(f64::from(JUMP) - 1.0, Moves::Player);
    assert_eq!(shallow.traps, Vec::new());
    // A step is all the generator's moves climb.
    assert_eq!(pit(f64::from(JUMP) - 1.0, Moves::Generator).traps.len(), 1);
}

// No spec statement: L-77, PRIN-8: an entity of a class the check does not know, a mod's or
// id's func_train, is listed as not judged rather than passed or failed
#[test]
fn a_class_the_check_does_not_know_is_not_judged() {
    let train = entity(
        "func_train",
        &[],
        vec![cuboid([-200.0, -32.0, 0.0], [-136.0, 32.0, 8.0])],
    );
    let modded = entity("func_mover", &[("origin", "0 0 64")], Vec::new());
    let found = Room {
        entities: vec![train, modded],
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap();
    let names: Vec<(usize, &str)> = found
        .not_judged
        .iter()
        .map(|n| (n.entity, n.classname.as_str()))
        .collect();
    assert_eq!(names, vec![(3, "func_train"), (4, "func_mover")]);
}

// No spec statement: L-77, a map with no exit has no trap, and says so
#[test]
fn a_map_with_no_exit_has_no_trap() {
    let mut map = MapFile::parse(&Room::default().map()).unwrap();
    map.entities
        .retain(|e| e.classname() != Some(b"trigger_changelevel".as_slice()));
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&map.to_bytes(), None)
        .unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let found = Ground::new(&bsp, Moves::Player, Skill::Normal)
        .unwrap()
        .playability(lump)
        .unwrap();
    assert_eq!(found.exit, ExitReach::NoExit);
    assert_eq!(found.traps, Vec::new());
}

// No spec statement: L-77, a map with no player start cannot be checked
#[test]
fn a_map_with_no_start_cannot_be_checked() {
    let mut map = MapFile::parse(&Room::default().map()).unwrap();
    map.entities
        .retain(|e| e.classname() != Some(b"info_player_start".as_slice()));
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&map.to_bytes(), None)
        .unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    assert_eq!(ground.playability(lump), Err(PlayError::NoStart));
}

/// The room cut in two by a wall across it at x 0 to 16, with no way through.
fn split() -> Vec<Brush> {
    vec![cuboid([0.0, -WIDE, 0.0], [16.0, WIDE, HIGH])]
}

/// The split room with a teleporter named `tp` across its west half, to the east half, and,
/// when `fired`, a `trigger_once` east of it that fires it.
fn teleported(fired: bool) -> ExitReach {
    let mut entities = vec![
        entity(
            "trigger_teleport",
            &[("target", "dest"), ("targetname", "tp")],
            vec![cuboid([-300.0, -WIDE, 0.0], [-280.0, WIDE, 128.0])],
        ),
        entity(
            "info_teleport_destination",
            &[("targetname", "dest"), ("origin", "300 0 0")],
            Vec::new(),
        ),
    ];
    if fired {
        entities.push(entity(
            "trigger_once",
            &[("target", "tp")],
            vec![cuboid([-200.0, -WIDE, 0.0], [-180.0, WIDE, 64.0])],
        ));
    }
    Room {
        world: split(),
        entities,
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap()
    .exit
}

// No spec statement: L-77, a teleporter with a targetname sends no one until it is fired
// (triggers.qc, teleport_touch: "not fired yet")
#[test]
fn a_named_teleporter_waits_to_be_fired() {
    assert_eq!(teleported(false), ExitReach::NotReached);
    assert_eq!(teleported(true), ExitReach::Reached);
}

/// The room with a secret near its ceiling, out of a player's reach, shot when it has `health`.
fn high_secret(pairs: &[(&str, &str)]) -> Playability<usize> {
    let secret = entity(
        "trigger_secret",
        pairs,
        vec![cuboid([-64.0, -16.0, 200.0], [-32.0, 16.0, 232.0])],
    );
    Room {
        entities: vec![secret],
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap()
}

// No spec statement: L-77, a secret with health is found by shooting it, from where a player sees
// it (triggers.qc, trigger_multiple: a trigger with health is killed, not touched)
#[test]
fn a_shot_secret_is_found_from_where_it_is_seen() {
    assert_eq!(high_secret(&[("health", "1")]).unreached, Vec::new());
    assert_eq!(high_secret(&[]).unreached.len(), 1);
}

// No spec statement: L-77, a health or ammo box reaches 32 from its origin along x and y, and a
// weapon's is centred on it (items.qc, setsize); the player's box touches either grown by 15
// across (SV_LinkEdict, FL_ITEM)
#[test]
fn an_item_is_touched_where_its_box_is() {
    let room = Room {
        entities: vec![
            entity("item_health", &[("origin", "0 0 0")], Vec::new()),
            entity("weapon_nailgun", &[("origin", "0 0 0")], Vec::new()),
        ],
        ..Room::default()
    };
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&room.map(), None)
        .unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let touched = |wanted: usize, x: f32| {
        let at = ground.wanted[wanted].at;
        ground.reaches(Vec3::new(x, 0.0, 24.0), at)
    };
    // The health's box is 0 to 32; grown, 15 more; and the player's half and a unit.
    assert!(touched(0, 32.0 + 15.0 + 17.0));
    assert!(!touched(0, 32.0 + 15.0 + 17.0 + FINE));
    assert!(touched(0, -15.0 - 17.0));
    assert!(!touched(0, -15.0 - 17.0 - FINE));
    // The nailgun's is -16 to 16.
    assert!(touched(1, 16.0 + 15.0 + 17.0));
    assert!(!touched(1, 16.0 + 15.0 + 17.0 + FINE));
}

/// The room with a pit 200 deep across it from x -64 to 64, bridged by a plat named `lift` at
/// its top, which waits there until fired.
fn bridged() -> Playability<usize> {
    let bottom = -HIGH;
    let floor = vec![
        cuboid([-LONG, -WIDE, bottom], [-64.0, WIDE, 0.0]),
        cuboid([64.0, -WIDE, bottom], [LONG, WIDE, 0.0]),
        cuboid([-64.0, -WIDE, bottom], [64.0, WIDE, -200.0]),
    ];
    let plat = entity(
        "func_plat",
        &[("targetname", "lift"), ("height", "190")],
        vec![cuboid([-64.0, -WIDE, -8.0], [64.0, WIDE, 0.0])],
    );
    Room {
        floor,
        entities: vec![plat],
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap()
}

// No spec statement: L-77, a plat with a targetname is solid at its top until fired (plats.qc:
// state STATE_UP), so a player walks across it and does not fall into its shaft
#[test]
fn a_plat_that_waits_is_a_floor() {
    let found = bridged();
    assert_eq!(found.exit, ExitReach::Reached);
    assert_eq!(found.traps, Vec::new());
}

/// The room with a shaft 200 deep across it from x -64 to 64, the floor east of it a ledge 96
/// high, and in the shaft a plat that reaches the ledge's height, with no `targetname`, so it
/// waits at its bottom: a `height` of `height` down, 12 under the west floor when 108.
fn shaft_plat(height: &str) -> ExitReach {
    let bottom = -HIGH;
    let floor = vec![
        cuboid([-LONG, -WIDE, bottom], [-64.0, WIDE, 0.0]),
        cuboid([64.0, -WIDE, bottom], [LONG, WIDE, 96.0]),
        cuboid([-64.0, -WIDE, bottom], [64.0, WIDE, -200.0]),
    ];
    let plat = entity(
        "func_plat",
        &[("height", height)],
        vec![cuboid([-64.0, -WIDE, -200.0], [64.0, WIDE, 96.0])],
    );
    Room {
        floor,
        entities: vec![plat],
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap()
    .exit
}

// spec BOT-2.13: a plat's trigger is 25 within its edge, or a unit wide in its middle when it is 50
// wide or less, and sends it up for a player within 4 of a place where its box touches it; it
// reaches 8 over the plat's top where it stands up, or down for one with PLAT_LOW_TRIGGER
#[test]
fn a_plat_is_sent_up_from_within_its_trigger() {
    let of = |width: f32, reach| {
        let plat = Bounds::new(Vec3::ZERO, Vec3::new(width, 200.0, 128.0));
        LiftTrigger::of_plat(plat, 128.0, reach)
    };
    let touched = |width: f32, x: f32| {
        of(width, TriggerReach::Travel).touched_near(Vec3::new(x, 100.0, 24.0))
    };
    for (x, sent) in [(12.0, false), (13.0, true), (187.0, true), (188.0, false)] {
        assert_eq!(touched(200.0, x), sent, "{x}");
    }
    for (x, sent) in [(12.0, false), (13.0, true), (38.0, true), (39.0, false)] {
        assert_eq!(touched(50.0, x), sent, "narrow, {x}");
    }
    let aside = |y: f32| of(200.0, TriggerReach::Travel).touched_near(Vec3::new(100.0, y, 24.0));
    assert_eq!(
        [12.0, 13.0, 187.0, 188.0].map(aside),
        [false, true, true, false]
    );
    // How high a player's feet are over the plat where it stands down.
    let over =
        |reach, feet: f32| of(200.0, reach).touched_near(Vec3::new(100.0, 100.0, feet + 24.0));
    for (feet, low) in [(0.0, true), (8.0, true), (9.0, false), (120.0, false)] {
        assert!(over(TriggerReach::Travel, feet), "{feet}");
        assert_eq!(over(TriggerReach::Low, feet), low, "low, {feet}");
    }
}

// spec BOT-2.13: the bounds the trigger is measured from are the engine's, so a plat whose `size`
// is 50 has one a unit wide; spec BOT-2.11: a plat drawn at its bottom that waits to be fired
// stands at its top until then, not where it is drawn
#[test]
fn a_plat_stands_where_the_game_has_it() {
    let map = Room {
        floor: vec![cuboid([-LONG, -WIDE, -HIGH], [LONG, WIDE, 0.0])],
        entities: vec![entity(
            "func_plat",
            &[("height", "128"), ("targetname", "lift")],
            vec![cuboid([-100.0, -25.0, 0.0], [100.0, 25.0, 8.0])],
        )],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let mut ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let trigger = LiftTrigger {
        bounds: Bounds::new(Vec3::new(-75.0, 0.0, -120.0), Vec3::new(75.0, 1.0, 16.0)),
    };
    assert_eq!(ground.lifts[0].trigger, Some(trigger));
    let model = ground.lifts[0].plat.unwrap();
    let holds =
        |ground: &Ground<'_>, z: f32| ground.blocked(Held::default(), Vec3::new(0.0, 0.0, z));
    assert_eq!([30.0, 158.0].map(|z| holds(&ground, z)), [true, false]);
    ground.lifts_travel(&[LiftTravel {
        model,
        up: 128.0,
        down: 0.0,
        trigger: None,
    }]);
    assert_eq!([30.0, 158.0].map(|z| holds(&ground, z)), [false, true]);
}

// spec BOT-2.4: a fall over a plat lands on it at its bottom, where it waits (plats.qc:
// setorigin (self, self.pos2)), and not in its shaft, and its edge bears the player there
#[test]
fn a_plat_at_its_bottom_is_stepped_onto_and_ridden() {
    assert_eq!(shaft_plat("108"), ExitReach::Reached);
    // Its bottom 200 down, on the floor of its shaft, it is reached only by falling there.
    assert_eq!(shaft_plat("296"), ExitReach::Reached);
}

// spec BOT-2.24, PHYS-3.5: a plat that rises through a hole in a ceiling the size of its top
// carries a player only from a place where the player's box, up to 4 off the place, clears the
// hole's sides on the way up; one whose box may hang over the edge would block the plat, which
// plat_crush sends back down (e2m3's first lift)
#[test]
fn a_plat_through_a_ceiling_carries_only_a_player_clear_of_its_edge() {
    let ceiling =
        |min: [f64; 2], max: [f64; 2]| cuboid([min[0], min[1], 112.0], [max[0], max[1], 160.0]);
    let map = Room {
        world: vec![
            ceiling([-LONG, -WIDE], [0.0, WIDE]),
            ceiling([128.0, -WIDE], [LONG, WIDE]),
            ceiling([0.0, -WIDE], [128.0, -64.0]),
            ceiling([0.0, 64.0], [128.0, WIDE]),
        ],
        entities: vec![entity(
            "func_plat",
            &[("height", "160")],
            vec![cuboid([0.0, -64.0, 152.0], [128.0, 64.0, 160.0])],
        )],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let carried = |x: f32| {
        ground
            .carried_up(Held::default(), Vec3::new(x, 0.0, 24.0), super::Bears::Plat)
            .map(|up| up.z())
    };
    assert_eq!(
        [96.0, 104.0, 108.0, 112.0].map(carried),
        [Some(184.0), Some(184.0), None, None]
    );
}

// spec BOT-2.25: a landing a step above a plat's top whose lip reaches over the plat's edge is
// stepped up onto from the plat at its top, so a player carried up there walks off (e2m2's lift
// to its health)
#[test]
fn a_plat_top_steps_up_onto_a_landing_over_its_edge() {
    let mut map = MapFile::parse(&lift_beside_landing(-8.0)).unwrap();
    let lip = cuboid([LIFT_WEST, -WIDE, -16.0], [LIFT_WEST + 16.0, WIDE, 0.0]);
    map.entities[0].items.push(Item::Brush(lip));
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&map.to_bytes(), None)
        .unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let on_top = Vec3::new(0.0, 0.0, 16.0);
    assert!(ground.riding(on_top).is_some());
    let graph = ground.graph(&[on_top]).unwrap();
    let landing = graph.nearest(Vec3::new(-200.0, 0.0, 24.0)).unwrap();
    assert_eq!(graph.point(landing).map(Vec3::z), Some(24.0));
}

/// The west end of [`lift_beside_landing`]'s plat.
const LIFT_WEST: f64 = -64.0;

// spec BOT-2.26: a graph made in a running game takes a fired door that stays open, which the game
// has where firing moves it, as open from every start, so a player standing where the door was
// drawn has moves; a door the game has shut, part way, or that comes back, keeps its place
#[test]
fn a_door_the_game_has_opened_for_good_is_open_from_every_start() {
    let gate = |wait: &str| {
        let door = entity(
            "func_door",
            &[
                ("targetname", "gate"),
                ("angle", "-2"),
                ("lip", "-16"),
                ("wait", wait),
            ],
            vec![cuboid([0.0, -WIDE, 0.0], [16.0, WIDE, 128.0])],
        );
        let map = Room {
            entities: vec![door],
            ..Room::default()
        }
        .map();
        qs_map_bsp::Compiler::default()
            .compile(&map, None)
            .unwrap()
            .bsp
    };
    let at = Vec3::new(8.0, 0.0, 24.0);
    let places = |bytes: &[u8], moved: Option<f32>| {
        let bsp = Bsp::read(bytes, BspLoader::default()).unwrap();
        let mut ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let door = ground.doors.first().copied().unwrap();
        let by = match door.open {
            super::Open::By(by) => by,
            super::Open::Gone => Vec3::ZERO,
        };
        let origin = moved.map_or(by, |part| by * part);
        ground.opened_now(&[(door.model, origin)]);
        ground.graph(&[at]).unwrap().len()
    };
    let stays = gate("-1");
    assert!(places(&stays, None) > 1, "open where firing moves it");
    assert_eq!(places(&stays, Some(0.0)), 1, "shut");
    assert_eq!(places(&stays, Some(0.5)), 1, "part way down");
    assert_eq!(places(&gate("3"), None), 1, "it comes back");
}

/// The room with a landing at height 0 west of x -64 and a plat from there to x 160, 112 wide, whose
/// top is at `top` and which goes down 128, with the room's floor at -128 round and past it.
fn lift_beside_landing(top: f64) -> Vec<u8> {
    const EAST: f64 = 160.0;
    const SIDE: f64 = 56.0;
    let bottom = -HIGH;
    let floor = vec![
        cuboid([-LONG, -WIDE, bottom], [LIFT_WEST, WIDE, 0.0]),
        cuboid([EAST, -WIDE, bottom], [LONG, WIDE, -128.0]),
        cuboid([LIFT_WEST, -WIDE, bottom], [EAST, -SIDE, -128.0]),
        cuboid([LIFT_WEST, SIDE, bottom], [EAST, WIDE, -128.0]),
        cuboid([LIFT_WEST, -SIDE, bottom], [EAST, SIDE, top - 144.0]),
    ];
    let plat = entity(
        "func_plat",
        &[("height", "128")],
        vec![cuboid([LIFT_WEST, -SIDE, top - 16.0], [EAST, SIDE, top])],
    );
    Room {
        floor,
        entities: vec![plat],
        ..Room::default()
    }
    .map()
}

// spec BOT-2.7, BOT-2.13, BSP-15.4: a plat's bounds as loaded are its brushes' own, so a place at
// the edge of its top landing has its box half over the plat; the landing's floor bears the player
// there, so the place is beside the plat and not on it, and a player drops from there onto the plat
// at its bottom (L-246); a plat whose top is a unit lower than the landing reaches under the
// landing's edge, and a player at its height there stands on the plat
#[test]
fn the_edge_of_a_lifts_landing_is_beside_the_lift() {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "test code: whole map units"
    )]
    let west = LIFT_WEST as f32;
    let edge = [west, 0.0, 24.0];
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&lift_beside_landing(0.0), None)
        .unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    assert!(ground.riding(Vec3::from(edge)).is_none());
    let graph = ground.graph(&[Vec3::new(-400.0, 0.0, 24.0)]).unwrap();
    let from = graph.nearest(Vec3::from(edge)).unwrap();
    assert_eq!(graph.point(from), Some(Vec3::from(edge)));
    let dropped = graph
        .moves_from(from)
        .filter_map(|to| graph.point(to))
        .any(|to| to.x() > west && (to.z() - (-104.0)).abs() < FINE);
    assert!(dropped, "{edge:?}");
    let lower = qs_map_bsp::Compiler::default()
        .compile(&lift_beside_landing(-1.0), None)
        .unwrap();
    let bsp = Bsp::read(&lower.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    assert!(ground.riding(Vec3::new(west, 0.0, 23.0)).is_some());
}

/// The lifts of [`sunk_lift`].
#[derive(Clone, Copy, Debug)]
enum SunkLift {
    /// A plat whose top is at 0 and which goes down 128: the floor of its shaft is 24 over it at
    /// its bottom.
    Plat,
    /// A door that fills its shaft from its floor up to 0 and goes down when touched, as id's
    /// doors do, by its height less its lip of 8, to a top at -96.
    Door,
    /// The same door with a `wait` of -1, which stays where touching it leaves it.
    DoorThatStays,
    /// The same door, a toggle door that a button fires, out of reach of a player in its shaft.
    ToggledByButton,
    /// The same door, a toggle door that a touch fires.
    ToggledByTouch,
    /// The same door with a `wait` of -1, which starts open: sunk, until a touch fires it up.
    StartsOpen,
}

/// The room with a landing at height 0 west of x -64 and a lift from there to x 160, 112 wide,
/// whose top is at 0; the floor of its shaft is at -104, and with `flooded` the shaft holds water
/// up to -48.
fn sunk_lift(flooded: bool, lift: SunkLift) -> Vec<u8> {
    const EAST: f64 = 160.0;
    const SIDE: f64 = 56.0;
    let bottom = -HIGH;
    let mut floor = vec![
        cuboid([-LONG, -WIDE, bottom], [LIFT_WEST, WIDE, 0.0]),
        cuboid([EAST, -WIDE, bottom], [LONG, WIDE, 0.0]),
        cuboid([LIFT_WEST, -WIDE, bottom], [EAST, -SIDE, 0.0]),
        cuboid([LIFT_WEST, SIDE, bottom], [EAST, WIDE, 0.0]),
        cuboid([LIFT_WEST, -SIDE, bottom], [EAST, SIDE, -104.0]),
    ];
    if flooded {
        let water = Brush::cuboid(
            DBounds::new(
                DVec3::new(LIFT_WEST, -SIDE, -104.0),
                DVec3::new(EAST, SIDE, -48.0),
            ),
            &Surface {
                texture: b"*water1".to_vec(),
                ..rock()
            },
        )
        .unwrap();
        floor.push(water);
    }
    let made = match lift {
        SunkLift::Plat => entity(
            "func_plat",
            &[("height", "128")],
            vec![cuboid([LIFT_WEST, -SIDE, -16.0], [EAST, SIDE, 0.0])],
        ),
        SunkLift::Door => entity(
            "func_door",
            &[("angle", "-2")],
            vec![cuboid([LIFT_WEST, -SIDE, -104.0], [EAST, SIDE, 0.0])],
        ),
        SunkLift::DoorThatStays => entity(
            "func_door",
            &[("angle", "-2"), ("wait", "-1")],
            vec![cuboid([LIFT_WEST, -SIDE, -104.0], [EAST, SIDE, 0.0])],
        ),
        SunkLift::ToggledByButton => entity(
            "func_door",
            &[
                ("angle", "-2"),
                ("spawnflags", "32"),
                ("targetname", "sink"),
            ],
            vec![cuboid([LIFT_WEST, -SIDE, -104.0], [EAST, SIDE, 0.0])],
        ),
        SunkLift::ToggledByTouch => entity(
            "func_door",
            &[("angle", "-2"), ("spawnflags", "32")],
            vec![cuboid([LIFT_WEST, -SIDE, -104.0], [EAST, SIDE, 0.0])],
        ),
        SunkLift::StartsOpen => entity(
            "func_door",
            &[("angle", "-2"), ("wait", "-1"), ("spawnflags", "1")],
            vec![cuboid([LIFT_WEST, -SIDE, -104.0], [EAST, SIDE, 0.0])],
        ),
    };
    let mut entities = vec![made];
    // Fired by two, so firing it again is not ruled out.
    if let SunkLift::ToggledByButton = lift {
        for y in [-WIDE + 8.0, WIDE - 24.0] {
            entities.push(entity(
                "func_button",
                &[("target", "sink")],
                vec![cuboid(
                    [-LONG + 8.0, y, 40.0],
                    [-LONG + 24.0, y + 16.0, 56.0],
                )],
            ));
        }
    }
    Room {
        floor,
        entities,
        ..Room::default()
    }
    .map()
}

// spec BOT-2.28: a plat whose bottom is under the floor of its shaft carries up a player who stands
// on that floor over it, and one who swims in the water over it: the plat passes through the world
// as it rises and pushes the player up to its top
#[test]
fn a_plat_sunk_under_its_shafts_floor_carries_a_player_up() {
    for flooded in [false, true] {
        assert!(carried_out(flooded, SunkLift::Plat), "flooded {flooded}");
    }
}

/// Whether a player starting in the shaft of [`sunk_lift`], or on its landing for a door its
/// buttons fire, makes a move from under the floor beside it up onto the lift's top at 0.
fn carried_out(flooded: bool, lift: SunkLift) -> bool {
    let compiled = qs_map_bsp::Compiler::default()
        .compile(&sunk_lift(flooded, lift), None)
        .unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    // A player fires a toggle door from the landing, where its buttons are, and drops in.
    let start = match lift {
        SunkLift::ToggledByButton => Vec3::new(-200.0, 0.0, 24.0),
        SunkLift::Plat
        | SunkLift::Door
        | SunkLift::DoorThatStays
        | SunkLift::ToggledByTouch
        | SunkLift::StartsOpen => Vec3::new(48.0, 0.0, -80.0),
    };
    let graph = ground.graph(&[start]).unwrap();
    (0..graph.len())
        .filter_map(|n| graph.place(n))
        .filter(|&place| graph.point(place).is_some_and(|at| at.z() < -24.0))
        .any(|place| {
            graph
                .moves_from(place)
                .filter_map(|to| graph.point(to))
                .any(|to| (to.z() - 24.0).abs() < FINE)
        })
}

// spec BOT-2.36: a door that moves down when touched and comes back carries up a player who swims
// over it where it has gone, as it does one who stands on it: here it fills its shaft up to the
// floor beside it, and the water is too far under that floor to climb out of
#[test]
fn a_door_sunk_under_water_carries_a_swimmer_up() {
    for flooded in [false, true] {
        assert!(carried_out(flooded, SunkLift::Door), "flooded {flooded}");
    }
}

// spec BOT-2.46: a door that moves down when touched and stays there carries no player back up:
// here the player in its shaft has no way out
#[test]
fn a_door_that_sinks_for_good_carries_no_one_up() {
    for flooded in [false, true] {
        assert!(
            !carried_out(flooded, SunkLift::DoorThatStays),
            "flooded {flooded}"
        );
    }
}

// spec BOT-2.46: a toggle door that moves down when fired carries no player back up when only a
// button out of reach of its shaft fires it again, and carries one up when a touch fires it
#[test]
fn a_toggle_door_that_sinks_rises_again_only_by_a_touch() {
    for flooded in [false, true] {
        assert!(
            !carried_out(flooded, SunkLift::ToggledByButton),
            "flooded {flooded}"
        );
        assert!(
            carried_out(flooded, SunkLift::ToggledByTouch),
            "flooded {flooded}"
        );
    }
}

// spec BOT-2.46: a door drawn filling its shaft that starts open spawns sunk, and firing it
// carries a player on it up to where it is drawn, though it stays there
#[test]
fn a_door_that_starts_open_below_rises_when_fired() {
    for flooded in [false, true] {
        assert!(
            carried_out(flooded, SunkLift::StartsOpen),
            "flooded {flooded}"
        );
    }
}

/// The room with stairs of ten steps of 8 from x -320, each 32 deep, under a ceiling 80 above
/// each step: room for a step of 8 at a step's edge, under the one before, and not for a whole
/// climb of 18; and the floor past them at the stairs' top.
fn low_stairs() -> ExitReach {
    let bottom = -HIGH;
    let mut floor = vec![cuboid([-LONG, -WIDE, bottom], [-320.0, WIDE, 0.0])];
    let mut world = Vec::new();
    for step in 0..10_u8 {
        let x0 = -320.0 + f64::from(step) * 32.0;
        let top = (f64::from(step) + 1.0) * 8.0;
        floor.push(cuboid([x0, -WIDE, bottom], [x0 + 32.0, WIDE, top]));
        world.push(cuboid([x0, -WIDE, top + 80.0], [x0 + 32.0, WIDE, HIGH]));
    }
    floor.push(cuboid([0.0, -WIDE, bottom], [LONG, WIDE, 80.0]));
    Room {
        floor,
        world,
        ..Room::default()
    }
    .checked(Moves::Generator)
    .unwrap()
    .exit
}

// No spec statement: L-77, PHYS-8.3: a step is climbed under a ceiling too low for a whole
// step's climb, as the engine's step up stops where it meets the ceiling (SV_WalkMove)
#[test]
fn stairs_under_a_low_ceiling_are_climbed() {
    assert_eq!(low_stairs(), ExitReach::Reached);
}

/// Whether the exit is reached past a door that a `trigger_counter` of `count` opens, with `near`
/// buttons that fire it before the door and `far` behind it.
fn counted(count: &str, near: u8, far: u8) -> bool {
    let (wall, door) = walled(&[("targetname", "gate")]);
    let button = |x: f64, n: u8| {
        let y = f64::from(n) * 48.0 - 100.0;
        let block = cuboid([x, y, 0.0], [x + 16.0, y + 16.0, 64.0]);
        entity(
            "func_button",
            &[("target", "count"), ("angle", "-1")],
            vec![block],
        )
    };
    let counter = entity(
        "trigger_counter",
        &[
            ("targetname", "count"),
            ("target", "gate"),
            ("count", count),
            ("origin", "-300 0 200"),
        ],
        Vec::new(),
    );
    let mut entities = vec![door, counter];
    entities.extend((0..near).map(|n| button(-300.0, n)));
    entities.extend((0..far).map(|n| button(200.0, n)));
    Room {
        world: wall,
        entities,
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap()
    .exit
        == ExitReach::Reached
}

// spec BOT-2.47: a counter opens a door once as many of what fires it have as it counts, 2 with no
// count, whichever they are; one with fewer to fire it than it counts is taken to be fired enough
#[test]
fn a_counter_opens_a_door_once_enough_fire_it() {
    for (count, near, far, opens) in [
        ("2", 1, 1, false),
        ("2", 2, 0, true),
        ("0", 1, 1, false),
        ("0", 2, 0, true),
        ("1", 1, 1, true),
        ("2", 2, 1, true),
        ("3", 2, 1, false),
        ("3", 1, 0, true),
    ] {
        assert_eq!(counted(count, near, far), opens, "{count}: {near}, {far}");
    }
}

// No spec statement: L-77, a monster whose targetname something fires waits in a closet until
// fired, and is not taken to die, firing its target, because a player sees it: here the relay
// that would release it is never fired
#[test]
fn a_monster_that_waits_is_not_killed_on_sight() {
    let (wall, door) = walled(&[("targetname", "gate")]);
    let monster = entity(
        "monster_army",
        &[
            ("origin", "-200 0 24"),
            ("targetname", "m"),
            ("target", "gate"),
        ],
        Vec::new(),
    );
    let release = entity(
        "trigger_relay",
        &[
            ("origin", "-300 0 300"),
            ("targetname", "never"),
            ("target", "m"),
        ],
        Vec::new(),
    );
    let found = Room {
        world: wall,
        entities: vec![door, monster, release],
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap();
    assert_eq!(found.exit, ExitReach::NotReached);
}

// No spec statement: L-77, a monster whose targetname only a killtarget uses is no closet monster:
// it is taken to die once a player sees it, firing its target
#[test]
fn a_monster_named_only_for_removal_dies_on_sight() {
    let (wall, door) = walled(&[("targetname", "gate")]);
    let monster = entity(
        "monster_army",
        &[
            ("origin", "-200 0 24"),
            ("targetname", "boss"),
            ("target", "gate"),
        ],
        Vec::new(),
    );
    let remover = entity(
        "trigger_relay",
        &[("origin", "-300 0 300"), ("killtarget", "boss")],
        Vec::new(),
    );
    let found = Room {
        world: wall,
        entities: vec![door, monster, remover],
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap();
    assert_eq!(found.exit, ExitReach::Reached);
}

// spec BOT-2.4: a spawn a search already reached adds nothing, and one past a wall adds the
// places beyond it; the spawns are each start of the three kinds
#[test]
fn a_spawn_already_reached_adds_nothing_to_the_graph() {
    let beyond = entity(
        "info_player_deathmatch",
        &[("origin", "200 0 24")],
        Vec::new(),
    );
    let near = entity("info_player_coop", &[("origin", "-392 8 24")], Vec::new());
    let map = Room {
        world: split(),
        entities: vec![beyond, near],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    assert_eq!(
        ground.spawns(),
        [
            Vec3::new(-400.0, 0.0, 24.0),
            Vec3::new(200.0, 0.0, 24.0),
            Vec3::new(-392.0, 8.0, 24.0)
        ]
    );
    let [start, far, close] = [ground.spawns()[0], ground.spawns()[1], ground.spawns()[2]];
    let alone = ground.graph(&[start]).unwrap().len();
    assert_eq!(
        ground.graph(&[start, close]).unwrap().len(),
        alone,
        "8 from the start"
    );
    let both = ground.graph(&[start, far]).unwrap();
    assert!(both.len() > alone, "past the wall");
    let (a, b) = (both.nearest(start).unwrap(), both.nearest(far).unwrap());
    assert!(both.route(a, b).is_none(), "no way through the wall");
    let short = ground.path(start, far).unwrap();
    let end = short.points().last().unwrap();
    assert!(
        end.x() < 0.0,
        "as near as the start's side reaches: {end:?}"
    );
}

// spec BOT-2.4: a door fired, through a relay, only by an entity of a class the check does not
// follow stays shut for the check, which lists the class, and opens for the graph once the
// entity not judged is taken to fire its target when seen
#[test]
fn a_door_only_an_unjudged_entity_fires_opens_for_the_graph() {
    let (wall, door) = walled(&[("targetname", "gate")]);
    let relay = entity(
        "trigger_relay",
        &[
            ("targetname", "pass"),
            ("target", "gate"),
            ("origin", "0 0 300"),
        ],
        Vec::new(),
    );
    let threshold = entity(
        "trigger_damagethreshold",
        &[("target", "pass")],
        vec![cuboid([-300.0, -WIDE, 0.0], [-280.0, WIDE, 64.0])],
    );
    let map = Room {
        world: wall,
        entities: vec![door, relay, threshold],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let found = ground.playability(lump).unwrap();
    assert_eq!(found.exit, ExitReach::NotReached);
    assert_eq!(found.not_judged.len(), 1, "{:?}", found.not_judged);
    let start = ground.spawns()[0];
    let past = |ground: &Ground<'_>| {
        let graph = ground.graph(&[start]).unwrap();
        (0..graph.len())
            .filter_map(|n| graph.point(graph.place(n)?))
            .any(|at| at.x() > 16.0)
    };
    assert!(!past(&ground), "the door is shut");
    let mut ground = ground;
    ground.fire_unjudged();
    assert!(past(&ground), "the door opens");
}

// spec BOT-2.9: a door with a `movedir` opens by that much, whatever its angle: far enough up it
// lets a player by, and not when it moves less than leaves room, or with a `movedir` of 0
#[test]
fn a_door_opens_by_its_movedir() {
    let exit = |movedir: &str| {
        let (wall, mut door) = walled(&[("movedir", movedir), ("wait", "-1")]);
        door.set(b"angle", b"0").unwrap();
        door.set(b"lip", b"16").unwrap();
        let found = Room {
            world: wall,
            entities: vec![door],
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap();
        found.exit
    };
    assert_eq!(exit("0 0 80"), ExitReach::Reached);
    assert_eq!(exit("1 1 80"), ExitReach::Reached, "no part 0");
    assert_eq!(exit("0 0 40"), ExitReach::NotReached);
    assert_eq!(exit("0 0 0"), ExitReach::NotReached, "its angle and lip");
}

// spec BOT-2.4: a wall only an entity of a class the check does not follow removes, as a chain of
// the rerelease's trigger_explosion does its last link's `killtarget`, is passed in the graph and
// not by the check
#[test]
fn a_wall_only_an_unjudged_entity_removes_is_passed_in_the_graph() {
    let wall = entity("func_wall", &[("targetname", "fan")], split());
    let explosion = entity(
        "trigger_explosion",
        &[
            ("targetname", "chain"),
            ("killtarget", "fan"),
            ("origin", "-64 0 64"),
        ],
        Vec::new(),
    );
    let map = Room {
        entities: vec![wall, explosion],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let mut ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let start = ground.spawns()[0];
    let past = |ground: &Ground<'_>| {
        let reached = ground.reached(start).unwrap();
        reached.iter().any(|at| at.x() > 16.0)
    };
    assert!(!past(&ground), "the check");
    ground.fire_unjudged();
    assert!(past(&ground), "the graph");
}

// spec BOT-2.4: the graph's search takes a place once for all that any way there opened: in a
// room of six triggers, each firing a door of its own, it reaches the places a search of every
// covering state does, and each state it takes at a place opens all the ones before it there
#[test]
fn the_graph_searches_a_place_once_for_all_opened_there() {
    let mut entities = Vec::new();
    for n in 0..6_u8 {
        let x = -300.0 + 100.0 * f64::from(n);
        let y = if n % 2 == 0 { -64.0 } else { 64.0 };
        let name = format!("d{n}");
        entities.push(entity(
            "trigger_once",
            &[("target", &name)],
            vec![cuboid([x, y - 16.0, 0.0], [x + 16.0, y + 16.0, 64.0])],
        ));
        let mut door = entity(
            "func_door",
            &[("targetname", &name)],
            vec![cuboid([x, 120.0, 200.0], [x + 16.0, 128.0, 216.0])],
        );
        door.set(b"angle", b"-1").unwrap();
        entities.push(door);
    }
    let map = Room {
        entities,
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let start = ground.spawns()[0];
    let covering = ground.explore(start, Search::Covering).unwrap();
    let merged = ground.explore(start, Search::Merged).unwrap();
    let cells = |explored: &Explored| {
        explored
            .nodes
            .iter()
            .map(|((at, _), _)| *at)
            .collect::<std::collections::HashSet<_>>()
    };
    assert_eq!(cells(&merged), cells(&covering));
    let mut last: std::collections::HashMap<_, super::Held> = std::collections::HashMap::new();
    for ((at, held), _) in &merged.nodes {
        if let Some(before) = last.insert(*at, *held) {
            assert!(
                held.covers(before),
                "a state at a place opens less than one before it"
            );
        }
    }
}

// spec BOT-2.4: every place is on one lattice a pace apart from the map's origin, so a
// teleporter whose destination is off it, and a spawn off it, put the player on it, and a pace
// links the places past the teleporter to their neighbours: a route along the east half is as
// long as its straight line
#[test]
fn a_teleporter_lands_on_the_lattice_of_every_place() {
    let entities = vec![
        entity(
            "trigger_teleport",
            &[("target", "dest")],
            vec![cuboid([-300.0, -WIDE, 0.0], [-280.0, WIDE, 128.0])],
        ),
        entity(
            "info_teleport_destination",
            &[("targetname", "dest"), ("origin", "300 4 0")],
            Vec::new(),
        ),
    ];
    let map = Room {
        world: split(),
        entities,
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let graph = ground.graph(ground.spawns()).unwrap();
    let pace = super::PACE;
    let on_lattice = |[x, y, _]: [f32; 3]| (x / pace).fract() == 0.0 && (y / pace).fract() == 0.0;
    // Where the graph has the player come to the teleporter, and no other move.
    let (before, sent) = ([-320.0, 0.0, 24.0], [304.0, 0.0, 24.0]);
    let entry = graph.sent(Vec3::from(before), Vec3::from(sent)).unwrap();
    assert!((-316.0..=-264.0).contains(&entry.x()), "{entry:?}");
    assert_eq!(entry.y(), 0.0);
    assert_eq!(
        graph.sent(Vec3::new(-352.0, 0.0, 24.0), Vec3::from(before)),
        None
    );
    let places = (0..graph.len()).filter_map(|n| graph.point(graph.place(n)?));
    for point in places {
        assert!(
            on_lattice(point.get()),
            "a place off the lattice at {point:?}"
        );
    }
    let spawned = ground
        .explore(Vec3::new(-396.0, 4.0, 24.0), Search::Merged)
        .unwrap();
    for &(_, point) in &spawned.nodes {
        assert!(
            on_lattice(point.get()),
            "a place off the lattice at {point:?}"
        );
    }
    let (from, to) = ([64.0, 0.0, 24.0], [448.0, 0.0, 24.0]);
    let route = graph
        .route(
            graph.nearest(Vec3::from(from)).unwrap(),
            graph.nearest(Vec3::from(to)).unwrap(),
        )
        .unwrap();
    let points = route.points();
    let (first, last) = (points.first().unwrap(), points.last().unwrap());
    assert!(
        (first.x() - from[0]).abs() <= pace,
        "it starts at {first:?}"
    );
    assert!((last.x() - to[0]).abs() <= pace, "it ends at {last:?}");
    let length: f32 = points
        .windows(2)
        .map(|pair| {
            let ([ax, ay, az], [bx, by, bz]) = (pair[0].get(), pair[1].get());
            ((bx - ax).powi(2) + (by - ay).powi(2) + (bz - az).powi(2)).sqrt()
        })
        .sum();
    assert!(
        length <= 384.0 + pace,
        "the route is {length} long: {points:?}"
    );
}

/// The room's ground with its floor ending at x `edge` and a pit 128 deep east of it, and the
/// graph of every place reached from its start.
fn edged(edge: f64) -> (Graph, Vec<Vec3>) {
    let bottom = -HIGH;
    let map = Room {
        floor: vec![
            cuboid([-LONG, -WIDE, bottom], [edge, WIDE, 0.0]),
            cuboid([edge, -WIDE, bottom], [LONG, WIDE, -128.0]),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let graph = ground.graph(ground.spawns()).unwrap();
    let places = (0..graph.len())
        .filter_map(|n| graph.point(graph.place(n)?))
        .collect();
    (graph, places)
}

// spec BOT-2.4: a place where the player's box overhangs a ledge by less than its footing,
// 8, is none: by a floor ending at x 4, the place at x 0 is kept and the one at x 16, 4 over
// the floor, is not, while one at x 16 by a floor ending at x 12, 12 over it, is
#[test]
fn a_place_on_the_very_edge_of_a_ledge_is_none() {
    let on_top = |places: &[Vec3], x: f32| {
        places
            .iter()
            .map(|place| place.get())
            .any(|[px, py, pz]| (px - x).abs() < FINE && py.abs() < FINE && pz > 0.0)
    };
    let (_, places) = edged(4.0);
    assert!(on_top(&places, 0.0));
    assert!(!on_top(&places, 16.0));
    let (_, places) = edged(12.0);
    assert!(on_top(&places, 16.0));
}

/// The room's graph with a slope from x 0 to 128 that rises `rise` for each unit, up to a floor
/// on which a deathmatch spawn is.
fn sloped(rise: f64) -> Graph {
    let (bottom, far) = (-HIGH, 128.0);
    let top = far * rise;
    let shear = Affine::shear(DVec3::splat(0.0), Axis::Z, Axis::X, rise).unwrap();
    let slope = cuboid([0.0, -WIDE, bottom], [far, WIDE, 0.0]);
    let spawn = format!("300 0 {}", top + 32.0);
    let map = Room {
        floor: vec![
            cuboid([-LONG, -WIDE, bottom], [0.0, WIDE, 0.0]),
            slope.transformed(&shear, TextureLock::Locked).unwrap(),
            cuboid([far, -WIDE, bottom], [LONG, WIDE, top]),
        ],
        entities: vec![entity(
            "info_player_deathmatch",
            &[("origin", &spawn)],
            Vec::new(),
        )],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    ground.graph(ground.spawns()).unwrap()
}

// spec BOT-2.16: a slope whose normal points more than 0.7 up is walked both ways; a player slides
// down a steeper one, to its foot, and does not climb it, nor stand on it
#[test]
fn a_slope_too_steep_to_stand_on_is_only_slid_down() {
    for (rise, climbed) in [(0.9, true), (1.2, false)] {
        let graph = sloped(rise);
        let top = 128.0 * rise as f32 + FEET;
        let low = graph.nearest(Vec3::new(-64.0, 0.0, FEET)).unwrap();
        let high = graph.nearest(Vec3::new(200.0, 0.0, top)).unwrap();
        assert_eq!(graph.route(low, high).is_some(), climbed, "up at {rise}");
        assert!(graph.route(high, low).is_some(), "down at {rise}");
        let on_the_slope = (0..graph.len())
            .filter_map(|n| graph.point(graph.place(n)?))
            .any(|at| (48.0..=80.0).contains(&at.x()));
        assert_eq!(on_the_slope, climbed, "a place on the slope at {rise}");
    }
}

// spec BOT-2.16: a player slides down a chute that leans to a wall along the wall, to the chute's foot
#[test]
fn a_chute_that_leans_to_a_wall_is_slid_down_along_it() {
    let (bottom, east, foot) = (-HIGH, 96.0, -64.0);
    let (across, along) = (1.2, 0.3);
    let shear =
        |from: Axis, by: f64| Affine::shear(DVec3::new(0.0, foot, 0.0), Axis::Z, from, by).unwrap();
    let chute = cuboid([0.0, foot, bottom], [east, WIDE, 0.0])
        .transformed(&shear(Axis::X, across), TextureLock::Locked)
        .unwrap()
        .transformed(&shear(Axis::Y, along), TextureLock::Locked)
        .unwrap();
    let top = east * across + (WIDE - foot) * along;
    let spawn = format!("300 0 {}", top + 32.0);
    let map = Room {
        floor: vec![
            cuboid([-LONG, -WIDE, bottom], [0.0, WIDE, 0.0]),
            chute,
            cuboid([0.0, -WIDE, bottom], [east, foot, 0.0]),
            cuboid([east, -WIDE, bottom], [LONG, WIDE, top]),
        ],
        world: vec![
            cuboid([-16.0, -WIDE, 0.0], [0.0, WIDE, HIGH]),
            // Nothing falls to the foot past the chute.
            cuboid([east - 16.0, -WIDE, 0.0], [east, 0.0, HIGH]),
        ],
        entities: vec![entity(
            "info_player_deathmatch",
            &[("origin", &spawn)],
            Vec::new(),
        )],
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Generator, Skill::Normal).unwrap();
    let graph = ground.graph(ground.spawns()).unwrap();
    let high = graph
        .nearest(Vec3::new(200.0, 64.0, top as f32 + FEET))
        .unwrap();
    let low = graph.nearest(Vec3::new(32.0, -96.0, FEET)).unwrap();
    assert!(
        graph.point(low).unwrap()[Axis::Z] < FEET + 1.0,
        "its foot is a place"
    );
    assert!(graph.route(high, low).is_some());
}

// spec BOT-2.16: a low curb whose side is too steep to stand on is leapt over
#[test]
fn a_steep_curb_is_leapt_over() {
    let shear = Affine::shear(DVec3::new(12.0, 0.0, 0.0), Axis::Z, Axis::X, 1.2).unwrap();
    let curb = cuboid([12.0, -WIDE, -32.0], [20.0, WIDE, 0.0])
        .transformed(&shear, TextureLock::Locked)
        .unwrap();
    let found = Room {
        world: vec![curb],
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap();
    assert_eq!(found.exit, ExitReach::Reached);
}

// spec BOT-2.4: a move onto the edge of a drop counts four times its length, so a route along
// a ledge keeps a pace back from its edge: from the edge's place at y -96 to the one at y 96,
// the places between are a pace back from it
#[test]
fn a_route_keeps_back_from_the_edge_of_a_drop() {
    let (graph, _) = edged(12.0);
    let (from, to) = ([16.0, -96.0, 24.0], [16.0, 96.0, 24.0]);
    let route = graph
        .route(
            graph.nearest(Vec3::from(from)).unwrap(),
            graph.nearest(Vec3::from(to)).unwrap(),
        )
        .unwrap();
    let points = route.points();
    let inner = &points[2..points.len() - 2];
    assert!(
        inner.iter().all(|at| at.x() <= 0.0),
        "the route runs along the edge: {points:?}"
    );
}

/// The room with a pool of slime 8 deep across its middle, x -32 to 32, from its south wall to
/// `north`; dry floor beside it from there to the north wall when `north` is short of it.
fn slimed(north: f64) -> Ground<'static> {
    let bottom = -HIGH;
    let mut floor = vec![
        cuboid([-LONG, -WIDE, bottom], [-32.0, WIDE, 0.0]),
        cuboid([32.0, -WIDE, bottom], [LONG, WIDE, 0.0]),
        cuboid([-32.0, -WIDE, bottom], [32.0, north, -8.0]),
        Brush::cuboid(
            DBounds::new(DVec3::new(-32.0, -WIDE, -8.0), DVec3::new(32.0, north, 0.0)),
            &Surface {
                texture: b"*slime".to_vec(),
                ..rock()
            },
        )
        .unwrap(),
    ];
    if north < WIDE {
        floor.push(cuboid([-32.0, north, bottom], [32.0, WIDE, 0.0]));
    }
    let map = Room {
        floor,
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bytes: &'static [u8] = Box::leak(compiled.bsp.into_boxed_slice());
    let bsp: &'static Bsp<'static> =
        Box::leak(Box::new(Bsp::read(bytes, BspLoader::default()).unwrap()));
    Ground::new(bsp, Moves::Player, Skill::Normal).unwrap()
}

// spec BOT-2.14: a swimmer under a bridge has no room to rise to the surface there, so it climbs
// out over the rim beside the bridge
#[test]
fn a_swimmer_climbs_out_beside_a_bridge_not_under_it() {
    let water = Brush::cuboid(
        DBounds::new(
            DVec3::new(-128.0, -WIDE, -96.0),
            DVec3::new(128.0, WIDE, -24.0),
        ),
        &Surface {
            texture: b"*water1".to_vec(),
            ..rock()
        },
    )
    .unwrap();
    let map = Room {
        floor: vec![
            cuboid([-LONG, -WIDE, -HIGH], [-128.0, WIDE, 0.0]),
            cuboid([128.0, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
            cuboid([-128.0, -WIDE, -HIGH], [128.0, WIDE, -96.0]),
        ],
        world: vec![cuboid([-128.0, -48.0, -16.0], [128.0, 48.0, 0.0]), water],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let route = ground
        .path(Vec3::new(-112.0, 0.0, -48.0), Vec3::new(-200.0, 0.0, 24.0))
        .unwrap();
    let points = route.points();
    let out = points.iter().position(|at| at.z() > 0.0).unwrap();
    assert!(out > 0, "it starts in the water: {points:?}");
    assert!(
        points[out - 1][Axis::Y].abs() >= 64.0,
        "under it: {points:?}"
    );
}

// spec BOT-2.49: a sheet of water over a gap 512 across bears a player only when it is thick enough
// to be both over the feet and at the middle, as id's `SV_CheckWater` has it; through a thinner one
// the player falls into the pit
#[test]
fn a_thin_sheet_of_water_bears_no_swimmer() {
    let exit = |thick: f64| {
        let sheet = Brush::cuboid(
            DBounds::new(
                DVec3::new(-256.0, -WIDE, -8.0 - thick),
                DVec3::new(256.0, WIDE, -8.0),
            ),
            &Surface {
                texture: b"*water1".to_vec(),
                ..rock()
            },
        )
        .unwrap();
        Room {
            floor: vec![
                cuboid([-LONG, -WIDE, -HIGH], [-256.0, WIDE, 0.0]),
                cuboid([256.0, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
            ],
            world: vec![sheet],
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap()
        .exit
    };
    assert_eq!(exit(96.0), ExitReach::Reached, "swum");
    assert_eq!(exit(16.0), ExitReach::NotReached, "fallen through");
}

/// How many of the places a route from the start to the room's east end passes hurt.
fn hurt_on_the_way(ground: &Ground<'_>) -> usize {
    let start = ground.spawns()[0];
    let graph = ground.graph(&[start]).unwrap();
    let (from, to) = (
        graph.nearest(start).unwrap(),
        graph.nearest(Vec3::new(300.0, 0.0, 24.0)).unwrap(),
    );
    let route = graph.route(from, to).unwrap();
    route
        .points()
        .iter()
        .filter(|&&point| graph.hurts(graph.nearest(point).unwrap()))
        .count()
}

// spec BOT-2.4: a place whose feet are in slime hurts, and a route goes round the pool by the
// dry floor beside it; with no way round, it wades through
#[test]
fn a_route_goes_round_slime_it_can() {
    assert_eq!(hurt_on_the_way(&slimed(64.0)), 0, "round by the dry floor");
    assert!(
        hurt_on_the_way(&slimed(WIDE)) > 0,
        "through, with no way round"
    );
    let ground = slimed(WIDE);
    assert!(ground.hurts(Vec3::new(0.0, 0.0, 16.0)), "feet in the slime");
    assert!(
        !ground.hurts(Vec3::new(0.0, 0.0, 32.0)),
        "feet a unit over it"
    );
    assert!(!ground.hurts(Vec3::new(-200.0, 0.0, 24.0)), "on the floor");
}

/// The room with a flooded pit across it, x -128 to 128 and its floor at -192, its water up to
/// -8, and a wall across the pit at x -16 to 16 down to `lintel`, so the only way east is the
/// tunnel under the wall.
fn flooded_tunnel(lintel: f64) -> Room {
    let water = Brush::cuboid(
        DBounds::new(
            DVec3::new(-128.0, -WIDE, -192.0),
            DVec3::new(128.0, WIDE, -8.0),
        ),
        &Surface {
            texture: b"*water1".to_vec(),
            ..rock()
        },
    )
    .unwrap();
    Room {
        floor: vec![
            cuboid([-LONG, -WIDE, -HIGH], [-128.0, WIDE, 0.0]),
            cuboid([128.0, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
            cuboid([-128.0, -WIDE, -HIGH], [128.0, WIDE, -192.0]),
        ],
        world: vec![cuboid([-16.0, -WIDE, lintel], [16.0, WIDE, HIGH]), water],
        ..Room::default()
    }
}

// spec BOT-2.22: a leap that falls short lands on the first floor under it, so slime in a pool
// between its ends hurts, and slime under the floor it crosses, or beside it, does not
#[test]
fn a_leap_falls_short_onto_the_first_floor_under_it() {
    let held = Held::default();
    let at = |x: f32, y: f32| Vec3::new(x, y, 24.0);
    let pool = slimed(WIDE);
    assert!(
        pool.falls_short_into_hurt(held, at(-64.0, 0.0), at(64.0, 0.0)),
        "over the pool"
    );
    assert!(
        !pool.falls_short_into_hurt(held, at(-64.0, -100.0), at(-64.0, 100.0)),
        "along its rim"
    );
    let sewer = Brush::cuboid(
        DBounds::new(
            DVec3::new(-32.0, -WIDE, -64.0),
            DVec3::new(32.0, WIDE, -48.0),
        ),
        &Surface {
            texture: b"*slime".to_vec(),
            ..rock()
        },
    )
    .unwrap();
    let map = Room {
        floor: vec![
            cuboid([-LONG, -WIDE, -HIGH], [LONG, WIDE, -64.0]),
            sewer,
            cuboid([-LONG, -WIDE, -48.0], [LONG, WIDE, 0.0]),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    assert!(
        !ground.falls_short_into_hurt(held, at(-64.0, 0.0), at(64.0, 0.0)),
        "over a floor with slime under it"
    );
}

// spec BOT-2.4: a swimmer strokes to the highest depth within a step below its own that its box
// fits, so a flooded tunnel only 4 units more than a box high, whose depth no swimmer's place
// is at, is swum; one less than a box high is not
#[test]
fn a_tunnel_barely_a_box_high_is_swum() {
    // The player's box is 56 high: 24 under its origin and 32 over it.
    assert_eq!(
        flooded_tunnel(-192.0 + 60.0)
            .checked(Moves::Player)
            .unwrap()
            .exit,
        ExitReach::Reached
    );
    assert_eq!(
        flooded_tunnel(-192.0 + 54.0)
            .checked(Moves::Player)
            .unwrap()
            .exit,
        ExitReach::NotReached
    );
}

// spec BOT-2.4: a gap too deep to climb out of is leapt from either side, where its edges are a
// whole number of paces from the map's origin, as each level floor's last pace does not bear the
// player, and where they are not
#[test]
fn a_gap_is_leapt_from_either_side() {
    for edge in [64.0, 60.0] {
        let map = Room {
            floor: vec![
                cuboid([-LONG, -WIDE, -HIGH], [-edge, WIDE, 0.0]),
                cuboid([edge, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
                cuboid([-edge, -WIDE, -HIGH], [edge, WIDE, -HIGH + 16.0]),
            ],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let (west, east) = ([-200.0, 0.0, 24.0], [200.0, 0.0, 24.0]);
        for (from, to) in [(west, east), (east, west)] {
            let route = ground.path(Vec3::from(from), Vec3::from(to)).unwrap();
            let on_the_floors = route.points().iter().all(|point| point.z() > 0.0);
            assert!(on_the_floors, "{edge}: {:?}", route.points());
            let (end, to) = (route.points().last().unwrap()[Axis::X], to[0]);
            assert!((end - to).abs() <= 16.0, "{edge}: to {end}, not {to}");
        }
    }
}

// spec BOT-2.20: a ride passes every height of its way, so it sets off a thin trigger in it, as
// the one in e1m1's lift shaft
#[test]
fn a_ride_opens_what_a_thin_trigger_in_its_way_fires() {
    let map = Room {
        entities: vec![
            entity(
                "trigger_multiple",
                &[("target", "gate")],
                vec![cuboid([-64.0, -64.0, 112.0], [64.0, 64.0, 120.0])],
            ),
            entity(
                "func_door",
                &[("targetname", "gate"), ("angle", "-1")],
                vec![cuboid([300.0, -WIDE, 0.0], [316.0, WIDE, 128.0])],
            ),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let (bottom, top) = (Vec3::new(0.0, 0.0, 24.0), Vec3::new(0.0, 0.0, 200.0));
    assert_ne!(ground.ridden(bottom, top).crossed.touched, Held::default());
}

// spec BOT-2.4: the corner of a pit is walked round, though a leap across it is shorter: a leap
// counts twice its distance, as it can miss
#[test]
fn a_corner_is_walked_round_not_leapt() {
    let map = Room {
        floor: vec![
            cuboid([-LONG, -WIDE, -HIGH], [0.0, WIDE, 0.0]),
            cuboid([0.0, 0.0, -HIGH], [LONG, WIDE, 0.0]),
            cuboid([0.0, -WIDE, -HIGH], [LONG, 0.0, -HIGH + 16.0]),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let route = ground
        .path(Vec3::new(-32.0, -96.0, 24.0), Vec3::new(96.0, 32.0, 24.0))
        .unwrap();
    let points = route.points();
    let paces = points.windows(2).map(|pair| {
        let (from, to) = (pair[0], pair[1]);
        (to.x() - from.x()).hypot(to.y() - from.y())
    });
    assert!(paces.into_iter().all(|pace| pace <= 24.0), "{points:?}");
}

// spec BOT-2.4: a gap is leapt where the player's box flies clear of a pillar beside it by 8, and
// not where it only just passes, but where that is the only way over
#[test]
fn a_gap_is_leapt_clear_of_a_corner() {
    // A pillar over the pit from `beside` north, and one from it south but for `room`.
    let leapt_at = |beside: f64, room: f64| {
        let pillar = |south: f64, north: f64| cuboid([-10.0, south, -HIGH], [10.0, north, HIGH]);
        let mut floor = vec![
            cuboid([-LONG, -WIDE, -HIGH], [-64.0, WIDE, 0.0]),
            cuboid([64.0, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
            pillar(beside, WIDE),
        ];
        if beside - room > -WIDE {
            floor.push(pillar(-WIDE, beside - room));
        }
        let map = Room {
            floor,
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let route = ground
            .path(Vec3::new(-200.0, 0.0, 24.0), Vec3::new(200.0, 0.0, 24.0))
            .unwrap();
        let points = route.points();
        assert!(points.iter().all(|at| at.z() > 0.0), "{points:?}");
        let over = points.iter().position(|at| at.x() > 0.0).unwrap();
        (points[over - 1][Axis::Y], points[over][Axis::Y])
    };
    assert_eq!(leapt_at(25.0, 300.0), (0.0, 0.0), "9 clear of it");
    assert_eq!(leapt_at(20.0, 300.0), (-16.0, -16.0), "4 clear of it");
    assert_eq!(leapt_at(20.0, 40.0), (0.0, 0.0), "no other way");
}

// spec BOT-2.4: a leap scrapes by a pillar its box passes by less than 8, to either side and
// whichever way it goes; not by one farther off, one it takes off against, or on a move no leap
// is as short as
#[test]
fn a_leap_scrapes_by_what_it_passes_closely() {
    let map = Room {
        floor: vec![
            cuboid([-LONG, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
            cuboid([-10.0, -10.0, 0.0], [10.0, 10.0, HIGH]),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let scrapes = |from: [f32; 2], to: [f32; 2]| {
        let standing = |[x, y]: [f32; 2]| [x, y, 24.0];
        ground.scrapes(
            Held::default(),
            Vec3::from(standing(from)),
            Vec3::from(standing(to)),
        )
    };
    // The pillar's side is 10 from the middle and the player's 16 from its own: 26.
    for (beside, met) in [(30.0, true), (36.0, false)] {
        for side in [beside, -beside] {
            for way in [80.0, -80.0] {
                assert_eq!(scrapes([-way, side], [way, side]), met, "{side}, {way}");
                assert_eq!(scrapes([side, -way], [side, way]), met, "{side}, {way}");
            }
        }
    }
    // Along a slanting line, which the same holds of beside the pillar.
    for (beside, met) in [(30.0, true), (42.0, false)] {
        for lean in [10.0, -10.0] {
            let (from, to) = (beside - lean, beside + lean);
            assert_eq!(scrapes([-80.0, from], [80.0, to]), met, "{beside}, {lean}");
            assert_eq!(scrapes([from, -80.0], [to, 80.0]), met, "{beside}, {lean}");
        }
    }
    assert!(!scrapes([-24.0, 30.0], [80.0, 30.0]), "off against it");
    assert!(!scrapes([-36.0, 30.0], [4.0, 30.0]), "no leap");
}

// spec BOT-2.4: a gap is leapt onto a higher far side only as wide as a jump still clears onto it
#[test]
fn a_gap_is_leapt_onto_higher_ground_when_narrower() {
    let leapt = |wide: f64, rise: f64| {
        let half = wide / 2.0;
        let map = Room {
            floor: vec![
                cuboid([-LONG, -WIDE, -HIGH], [-half, WIDE, 0.0]),
                cuboid([half, -WIDE, -HIGH], [LONG, WIDE, rise]),
                cuboid([-half, -WIDE, -HIGH], [half, WIDE, -HIGH + 16.0]),
            ],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let route = ground
            .path(Vec3::new(-200.0, 0.0, 24.0), Vec3::new(300.0, 0.0, 64.0))
            .unwrap();
        f64::from(route.points().last().unwrap()[Axis::X]) > half
    };
    assert!(leapt(120.0, 32.0), "a narrow one");
    assert!(leapt(180.0, 0.0), "a wide one, level");
    assert!(!leapt(180.0, 32.0), "a wide one, higher");
}

// spec BOT-2.4: a jump clears LEAP onto level ground, less onto higher, and nothing above JUMP:
// three quarters of the way its box flies where it has a quarter of the jump's height left
// spec BOT-2.30: and onto ground three jumps lower, the way it flies down to there
#[test]
fn a_leap_is_as_wide_as_the_time_over_its_landing() {
    let near = |rise: f32, wide: f32| {
        let leapt = Jumps::measured(JUMP).onto(rise).unwrap();
        assert!((leapt - wide).abs() < FINE, "{rise}: {leapt}, not {wide}");
    };
    near(0.0, LEAP);
    near(-JUMP * 3.0, (LEAP - 32.0) * 1.5 + 32.0);
    near(JUMP * 0.75, (LEAP - 32.0) * 0.75 + 32.0);
    near(JUMP, (LEAP - 32.0) * 0.5 + 32.0);
    assert_eq!(Jumps::measured(JUMP).onto(JUMP + 1.0), None);
}

// spec BOT-2.40: at twice the gravity a jump is half of its 45.56 up lower and a leap half as far,
// at half the top speed a leap is half as far and a jump as high, and at less gravity or more speed
// both are as measured
#[test]
fn the_jumps_follow_the_games_gravity_and_speed() {
    let jumps = Jumps::measured(JUMP);
    let under = |gravity: f32, max_speed: f32| {
        jumps.under(&Motion {
            gravity,
            max_speed,
            ..Motion::DECLARED
        })
    };
    let half = Some((LEAP - 32.0) / 2.0 + 32.0);
    let heavy = under(1600.0, 320.0);
    assert_eq!(heavy.onto(0.0), half);
    let high = JUMP - 270.0 * 270.0 / 3200.0;
    assert!(heavy.onto(high - 0.1).is_some());
    assert_eq!(heavy.onto(high + 0.1), None);
    let slow = under(800.0, 160.0);
    assert_eq!(slow.onto(0.0), half);
    assert!(slow.onto(JUMP).is_some(), "as high as ever");
    for (gravity, max_speed) in [(800.0, 320.0), (100.0, 320.0), (800.0, 640.0), (0.0, 320.0)] {
        assert_eq!(under(gravity, max_speed), jumps, "{gravity}, {max_speed}");
    }
}

// spec BOT-2.7: the far side of a pit is gone to over a bridge only while it is where it bears a
// player: drawn there or moved there, from the start or once fired, and over a train's deck only
// while it is at a stop, in each case as `away` finds its model's entity
#[test]
fn a_pit_is_crossed_only_while_its_bridge_is_in() {
    const WEST: f64 = -500.0;
    const EAST: f64 = 300.0;
    let deck = |x: [f64; 2], z: f64| cuboid([x[0], -64.0, z - 16.0], [x[1], 64.0, z]);
    let door = |flags: &str, angle: &str, z: f64, button: f64| {
        let pairs = [
            ("targetname", "bridge"),
            ("spawnflags", flags),
            ("angle", angle),
            ("lip", "-48"),
            ("wait", "-1"),
        ];
        let button = cuboid([button, 120.0, 0.0], [button + 20.0, 128.0, 40.0]);
        vec![
            entity("func_door", &pairs, vec![deck([-128.0, 128.0], z)]),
            entity("func_button", &[("target", "bridge")], vec![button]),
        ]
    };
    let corner = |name: &str, next: &str, origin: &str| {
        let pairs = [("targetname", name), ("target", next), ("origin", origin)];
        entity("path_corner", &pairs, Vec::new())
    };
    let train = vec![
        entity(
            "func_train",
            &[("target", "near")],
            vec![deck([-100.0, 100.0], 64.0)],
        ),
        corner("near", "far", "-140 -64 -16"),
        corner("far", "near", "-60 -64 -16"),
    ];
    let mut named = train.clone();
    named[0].set(b"targetname", b"boat").unwrap();
    let button = vec![cuboid([300.0, 120.0, 0.0], [320.0, 128.0, 40.0])];
    named.push(entity("func_button", &[("target", "boat")], button));
    let (drawn, up, down) = ([0.0; 3], [0.0, 0.0, 64.0], [0.0, 0.0, -64.0]);
    let (near, far) = ([-40.0, 0.0, -64.0], [40.0, 0.0, -64.0]);
    let onto = ([-200.0, 0.0, 24.0], [0.0, 0.0, 24.0]);
    let off = ([0.0, 0.0, 24.0], [200.0, 0.0, 24.0]);
    let cases = [
        (
            "fired in to where it is drawn",
            door("1", "-2", 0.0, WEST),
            drawn,
            down,
            onto,
        ),
        (
            "fired in from below",
            door("0", "-1", -64.0, WEST),
            up,
            drawn,
            onto,
        ),
        (
            "drawn in, fired away",
            door("0", "-1", 0.0, EAST),
            drawn,
            up,
            onto,
        ),
        (
            "starts in, fired away",
            door("1", "-1", -64.0, EAST),
            up,
            drawn,
            onto,
        ),
        (
            "a train that waits to be fired, boarded at its first stop",
            named,
            near,
            far,
            onto,
        ),
        (
            "a train boarded at its first stop",
            train.clone(),
            near,
            far,
            onto,
        ),
        ("a train left at its second", train, far, drawn, off),
    ];
    for (case, entities, there, elsewhere, (from, to)) in cases {
        let map = Room {
            floor: vec![
                cuboid([-LONG, -WIDE, -HIGH], [-128.0, WIDE, 0.0]),
                cuboid([128.0, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
            ],
            entities,
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let graph = ground.graph(&[Vec3::new(-400.0, 0.0, 24.0)]).unwrap();
        let place = |at: [f32; 3]| graph.nearest(Vec3::from(at)).unwrap();
        // The exit's trigger is the first brush model, the bridge the second.
        let goes = |at: Option<[f32; 3]>| {
            let away = graph.away(|model| {
                at.filter(|_| model == 2).map(|origin| Mover {
                    touch: Touch::Shut,
                    origin: Vec3::from(origin),
                    nextthink: 0.0,
                    velocity: Vec3::default(),
                })
            });
            graph
                .route_avoiding(place(from), place(to), &away, Wading::Through)
                .is_some()
        };
        assert_eq!(
            (goes(Some(there)), goes(Some(elsewhere)), goes(None)),
            (true, false, false),
            "{case}: in, elsewhere, gone"
        );
    }
}

// spec BOT-2.20: a ride on a train passes each corner on the way to the stop it ends at, in their
// order, so it sets off a trigger at a corner between, though the trigger is outside the box round
// the ride's two ends
#[test]
fn a_train_ride_sets_off_what_its_corners_pass() {
    let corner = |name: &str, next: &str, origin: &str| {
        let pairs = [("targetname", name), ("target", next), ("origin", origin)];
        entity("path_corner", &pairs, Vec::new())
    };
    let entities = vec![
        entity(
            "func_train",
            &[("target", "west")],
            vec![cuboid([-100.0, -64.0, 48.0], [100.0, 64.0, 64.0])],
        ),
        corner("west", "east", "-140 -64 -16"),
        corner("east", "back", "200 -64 -16"),
        corner("back", "west", "-60 -64 -16"),
        entity(
            "trigger_multiple",
            &[("target", "gate")],
            vec![cuboid([240.0, -48.0, 8.0], [360.0, 48.0, 56.0])],
        ),
        entity(
            "func_door",
            &[("targetname", "gate"), ("angle", "-1")],
            vec![cuboid([-300.0, 96.0, 0.0], [-280.0, 128.0, 64.0])],
        ),
    ];
    let map = Room {
        floor: vec![
            cuboid([-LONG, -WIDE, -HIGH], [-160.0, WIDE, 0.0]),
            cuboid([-160.0, -WIDE, -HIGH], [LONG, WIDE, -200.0]),
        ],
        entities,
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let rides = ground.moves(Held::default(), Vec3::new(0.0, 0.0, 24.0));
    let ride_to = |x: f32| {
        rides
            .iter()
            .find(|landing| (landing.at.x() - x).abs() <= super::PACE && landing.at.z() > 0.0)
            .unwrap()
            .crossed
            .touched
    };
    assert_ne!(ride_to(340.0), Held::default(), "to the corner it is at");
    assert_ne!(ride_to(80.0), Held::default(), "past it to the next");
}

/// Whether the exit is reached past a pit too wide to leap whose bridge, a toggling door that
/// starts away (`spawnflags` 33) with `more` keys, is fired in by `firers`.
fn toggled_in(more: &[(&str, &str)], firers: Vec<Entity>) -> bool {
    let mut pairs = vec![
        ("targetname", "bridge"),
        ("spawnflags", "33"),
        ("movedir", "0 600 0"),
    ];
    pairs.extend(more);
    let deck = cuboid([-200.0, -64.0, -16.0], [200.0, 64.0, 0.0]);
    let mut entities = vec![entity("func_door", &pairs, vec![deck])];
    entities.extend(firers);
    let room = Room {
        floor: vec![
            cuboid([-LONG, -WIDE, -HIGH], [-200.0, WIDE, 0.0]),
            cuboid([200.0, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
        ],
        entities,
        ..Room::default()
    };
    room.checked(Moves::Player).unwrap().exit == ExitReach::Reached
}

// spec BOT-2.7, BOT-2.18: a pit too wide to leap is crossed over a button that stands in it, as it
// stands before it is pressed or where pressing takes it, up or down; a place on it is gone to only
// while the button is where it bears a player there, and one with a lip of its whole height stays
// put
#[test]
fn a_pit_is_crossed_over_a_button_in_it() {
    // A pit 400 wide and deeper than a leap falls, with a button in its middle.
    let pit = |entities: Vec<Entity>| Room {
        floor: vec![
            cuboid([-LONG, -WIDE, -HIGH], [-200.0, WIDE, 0.0]),
            cuboid([200.0, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
        ],
        entities,
        ..Room::default()
    };
    let button = |angle: &str, lip: &str, [bottom, top]: [f64; 2]| {
        let pairs = [("angle", angle), ("lip", lip)];
        let block = cuboid([-32.0, -32.0, bottom], [32.0, 32.0, top]);
        vec![entity("func_button", &pairs, vec![block])]
    };
    let exit = |entities| pit(entities).checked(Moves::Player).unwrap().exit;
    assert_eq!(exit(Vec::new()), ExitReach::NotReached);
    for (angle, lip, block) in [
        ("-2", "4", [-40.0, 0.0]),
        ("-2", "4", [-200.0, 0.0]),
        ("-2", "40", [-40.0, 0.0]),
        // It comes up to the floor's height from too low to leap on from.
        ("-1", "-60", [-120.0, -80.0]),
    ] {
        assert_eq!(
            exit(button(angle, lip, block)),
            ExitReach::Reached,
            "{angle} {lip}"
        );
    }
    for wait in ["-1", "1"] {
        let mut sinks = button("-2", "4", [-40.0, 0.0]);
        sinks[0].set(b"wait", wait.as_bytes()).unwrap();
        let map = pit(sinks).map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let graph = ground.graph(&[Vec3::new(-400.0, 0.0, 24.0)]).unwrap();
        let on = |height: f32| graph.nearest(Vec3::new(0.0, 0.0, height + 24.0)).unwrap();
        let start = graph.nearest(Vec3::new(-400.0, 0.0, 24.0)).unwrap();
        for (sunk, goal, reached) in [(0.0, 0.0, true), (0.0, -36.0, false), (-36.0, 0.0, false)] {
            let away = graph.away(|_| {
                Some(Mover {
                    touch: Touch::Shut,
                    origin: Vec3::new(0.0, 0.0, sunk),
                    nextthink: 1.0,
                    velocity: Vec3::default(),
                })
            });
            let route = graph.route_avoiding(start, on(goal), &away, Wading::Through);
            assert_eq!(route.is_some(), reached, "wait {wait}, {sunk} down, {goal}");
        }
    }
}

// spec BOT-2.18: a player steps off a button that stays pressed onto the floor round it, which
// holds the player up as the button sinks: from 5 over the floor, in the floor's own cell of the
// search, as e1m5's, and from 9 over it, in the cell above
#[test]
fn a_player_steps_off_a_button_sunk_in_the_floor() {
    let hole = 32.0;
    for (top, sunk) in [(5.0, -5.0), (9.0, -1.0)] {
        let map = Room {
            floor: vec![
                cuboid([-LONG, -WIDE, -HIGH], [-hole, WIDE, 0.0]),
                cuboid([hole, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
                cuboid([-hole, -WIDE, -HIGH], [hole, -hole, 0.0]),
                cuboid([-hole, hole, -HIGH], [hole, WIDE, 0.0]),
                cuboid([-hole, -hole, -HIGH], [hole, hole, -24.0]),
            ],
            entities: vec![entity(
                "func_button",
                &[("angle", "-2"), ("lip", "2"), ("wait", "-1")],
                vec![cuboid([-hole, -hole, top - 12.0], [hole, hole, top])],
            )],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let graph = ground.graph(&[Vec3::new(-400.0, 0.0, 24.0)]).unwrap();
        let place = |x: f32, on: f32| graph.nearest(Vec3::new(x, 0.0, on + 24.0)).unwrap();
        let away = graph.away(|_| {
            Some(Mover {
                touch: Touch::Shut,
                origin: Vec3::new(0.0, 0.0, -10.0),
                nextthink: 0.0,
                velocity: Vec3::default(),
            })
        });
        let (on, off) = (place(0.0, sunk), place(-400.0, 0.0));
        let route = graph.route_avoiding(on, off, &away, Wading::Through);
        assert!(route.is_some(), "from {top} over the floor");
    }
}

// spec BOT-2.18: a button bears a player by its own shape, and not over a corner of its box that it
// leaves empty, as the turned block in the slime of LibreQuake's lq_e0m1 does
#[test]
fn a_button_bears_a_player_by_its_shape() {
    let slant = Affine::shear(DVec3::splat(0.0), Axis::X, Axis::Y, 1.0).unwrap();
    let block = cuboid([-32.0, -32.0, 0.0], [32.0, 32.0, 100.0])
        .transformed(&slant, TextureLock::Locked)
        .unwrap();
    let map = Room {
        entities: vec![entity("func_button", &[("angle", "-2")], vec![block])],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    for (x, y, top) in [(0.0, 0.0, 100.0), (32.0, 32.0, 100.0), (48.0, -32.0, 0.0)] {
        let [_, _, z] = (ground.rest(Held::default(), Vec3::new(x, y, 200.0))).get();
        assert!((z - FEET - top).abs() < FINE, "{x} {y}: {z}");
    }
}

// spec BOT-2.18: a key on a button lies there whether the map has it before the button or after
#[test]
fn a_key_lies_on_a_button() {
    let button = || {
        let block = cuboid([-32.0, -32.0, 0.0], [32.0, 32.0, 100.0]);
        entity("func_button", &[("angle", "-2")], vec![block])
    };
    let key = || entity("item_key1", &[("origin", "0 0 130")], Vec::new());
    for entities in [vec![key(), button()], vec![button(), key()]] {
        let map = Room {
            entities,
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let key = ground
            .wanted
            .iter()
            .find(|wanted| wanted.kind == Sought::Key);
        let [_, _, z] = key.unwrap().point.get();
        assert!(z > 99.0, "{z}");
    }
}

// spec BOT-2.18: a button that a killtarget removes is out of the way from then on
#[test]
fn a_button_that_is_removed_is_passed() {
    for (killed, exit) in [
        ("plug", ExitReach::Reached),
        ("other", ExitReach::NotReached),
    ] {
        let block = cuboid([0.0, -WIDE, 0.0], [16.0, WIDE, HIGH]);
        let touched = cuboid([-300.0, -WIDE, 0.0], [-280.0, WIDE, 64.0]);
        let found = Room {
            entities: vec![
                entity("func_button", &[("targetname", "plug")], vec![block]),
                entity("trigger_once", &[("killtarget", killed)], vec![touched]),
            ],
            ..Room::default()
        };
        let found = found.checked(Moves::Player).unwrap();
        assert_eq!(found.exit, exit, "{killed}");
    }
}

// spec BOT-2.18: no route goes through a button that stands across the way and goes a little along
// it; one that goes out of the way once pressed is passed
#[test]
fn a_button_is_no_way_through() {
    for (angle, exit) in [
        ("0", ExitReach::NotReached),
        ("180", ExitReach::NotReached),
        ("90", ExitReach::Reached),
    ] {
        let block = cuboid([0.0, -WIDE, 0.0], [16.0, WIDE, HIGH]);
        let found = Room {
            entities: vec![entity("func_button", &[("angle", angle)], vec![block])],
            ..Room::default()
        };
        let found = found.checked(Moves::Player).unwrap();
        assert_eq!(found.exit, exit, "{angle}");
    }
}

// spec BOT-2.10, BOT-2.48: a bridge that toggles is a floor once fired in, though something can
// fire it out again: fired twice, by two, by its key or by a shot
#[test]
fn a_toggled_bridge_is_crossed_once_fired_in() {
    let near = || vec![cuboid([-380.0, -WIDE, 0.0], [-360.0, WIDE, 64.0])];
    let fires = |class: &str, name: &str, wait: &str, flags: &str| {
        let pairs = [("target", name), ("wait", wait), ("spawnflags", flags)];
        entity(class, &pairs, near())
    };
    let button = |name: &str, wait: &str| {
        let pairs = [("target", name), ("wait", wait)];
        let at_the_wall = cuboid([-380.0, -WIDE, 0.0], [-360.0, 8.0 - WIDE, 64.0]);
        entity("func_button", &pairs, vec![at_the_wall])
    };
    let gate = |wait: &str, flags: &str| {
        let pairs = [
            ("targetname", "gate"),
            ("target", "bridge"),
            ("wait", wait),
            ("spawnflags", flags),
        ];
        let high = cuboid([-380.0, -WIDE, 200.0], [-360.0, WIDE, 220.0]);
        let door = entity("func_door", &pairs, vec![high]);
        vec![door, fires("trigger_once", "gate", "0", "0")]
    };
    let passes = |class: &str, from: &str, to: &str| {
        let pairs = [("targetname", from), ("target", to), ("origin", "0 0 200")];
        entity(class, &pairs, Vec::new())
    };
    let once = [
        vec![button("bridge", "-1")],
        vec![fires("trigger_multiple", "bridge", "-1", "0")],
        vec![fires("trigger_once", "bridge", "0", "0")],
        vec![fires("trigger_secret", "bridge", "0", "0")],
        gate("-1", "0"),
        vec![
            button("count", "1"),
            passes("trigger_counter", "count", "bridge"),
        ],
        vec![entity(
            "func_door",
            &[("target", "bridge"), ("wait", "-1"), ("angle", "-1")],
            vec![cuboid([-380.0, -WIDE, 60.0], [-360.0, WIDE, 80.0])],
        )],
        vec![
            button("a", "-1"),
            passes("trigger_relay", "a", "b"),
            passes("trigger_relay", "b", "bridge"),
        ],
        vec![entity(
            "monster_army",
            &[("target", "bridge"), ("origin", "-300 0 24")],
            Vec::new(),
        )],
    ];
    for firers in once {
        let class = firers.first().and_then(Entity::classname).unwrap().to_vec();
        let class = String::from_utf8(class).unwrap();
        assert!(toggled_in(&[], firers.clone()), "{class}");
        // The same with a second that fires it.
        let two = firers.into_iter().chain([button("bridge", "-1")]);
        assert!(toggled_in(&[], two.collect()), "two, {class}");
    }
    let again = [
        vec![button("bridge", "1")],
        vec![button("bridge", "0")],
        vec![fires("trigger_multiple", "bridge", "1", "0")],
        gate("1", "0"),
        gate("-1", "32"),
        vec![button("a", "1"), passes("trigger_relay", "a", "bridge")],
        vec![entity(
            "item_health",
            &[("target", "bridge"), ("origin", "-300 0 24")],
            Vec::new(),
        )],
    ];
    for firers in again {
        assert!(toggled_in(&[], firers.clone()), "{firers:?}");
    }
    let shot = [("health", "1")];
    assert!(toggled_in(&shot, vec![button("bridge", "-1")]), "shot");
    let keyed = [("spawnflags", "41")];
    assert!(toggled_in(&keyed, vec![button("bridge", "-1")]), "its key");
    // Linked with another that has a name, it is fired by both.
    let other = entity(
        "func_door",
        &[("targetname", "bridge"), ("spawnflags", "33")],
        vec![cuboid([-200.0, 64.0, -16.0], [200.0, 80.0, 0.0])],
    );
    assert!(
        toggled_in(&[], vec![button("bridge", "-1"), other]),
        "linked"
    );
}

/// The room with a pit too wide to leap whose bridge a toggle door fired up out of it makes,
/// `under` the ledge on its far side, from x 200 on.
fn raised_under(under: f64) -> Room {
    let deck = cuboid([-200.0, -64.0, -48.0 - under], [208.0, 64.0, -under]);
    let bridge = entity(
        "func_door",
        &[
            ("targetname", "bridge"),
            ("spawnflags", "33"),
            ("angle", "-2"),
            ("lip", "-300"),
        ],
        vec![deck],
    );
    let button = |y: f64| {
        let block = cuboid([-300.0, y, 0.0], [-284.0, y + 16.0, 64.0]);
        entity(
            "func_button",
            &[("target", "bridge"), ("angle", "-1")],
            vec![block],
        )
    };
    Room {
        floor: vec![
            cuboid([-LONG, -WIDE, -HIGH], [-200.0, WIDE, -under]),
            cuboid([200.0, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
        ],
        entities: vec![bridge, button(100.0), button(-116.0)],
        ..Room::default()
    }
}

// spec BOT-2.48: a ledge a step over a toggled bridge, whose end is under it, is stepped on to
// from the bridge, as e2m6's is 16 over its own; one higher than a step but in reach of a jump is
// jumped on to, and one out of reach is not
#[test]
fn a_ledge_a_step_over_a_raised_bridge_is_stepped_on_to() {
    for (under, crossed) in [(0.0, true), (16.0, true), (40.0, true), (64.0, false)] {
        let exit = raised_under(under).checked(Moves::Player).unwrap().exit;
        assert_eq!(
            exit == ExitReach::Reached,
            crossed,
            "{under} under the ledge"
        );
    }
}

// spec BOT-2.48: a player at the edge of a ledge does not slip off it over a raised bridge a step
// under it, and does over one further down or not raised yet
#[test]
fn a_player_at_a_ledges_edge_does_not_slip_over_a_raised_bridge() {
    for (under, raised, stays) in [
        (16.0, true, true),
        (40.0, true, false),
        (16.0, false, false),
    ] {
        let map = raised_under(under).map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let fired = ground.doors.iter().filter_map(|door| door.opener);
        let held = if raised {
            fired.fold(Held::default(), Held::with)
        } else {
            Held::default()
        };
        // Its box is 4 over the ledge.
        let edge = Vec3::new(188.0, 0.0, 24.0);
        assert_eq!(ground.stays(held, edge), stays, "{under} under, {raised}");
    }
}

/// Whether a door that rises out of a pit 200 deep and stays up for `wait`, when a `trigger_once`
/// over `[from, to]` along x fires it, takes a player up from the pit to the exit.
fn raised_by(wait: &str, from: f64, to: f64) -> bool {
    let pairs = [
        ("targetname", "lift"),
        ("angle", "-1"),
        ("wait", wait),
        ("lip", "-184"),
    ];
    let lift = entity(
        "func_door",
        &pairs,
        vec![cuboid([0.0, -64.0, -216.0], [128.0, 64.0, -200.0])],
    );
    let trigger = entity(
        "trigger_once",
        &[("target", "lift")],
        vec![cuboid([from, -WIDE, -200.0], [to, WIDE, -150.0])],
    );
    Room {
        floor: vec![
            cuboid([-LONG, -WIDE, -HIGH], [-256.0, WIDE, 0.0]),
            cuboid([-256.0, -WIDE, -HIGH], [0.0, WIDE, -200.0]),
            cuboid([0.0, -WIDE, -HIGH], [128.0, WIDE, -216.0]),
            cuboid([128.0, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
        ],
        entities: vec![lift, trigger],
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap()
    .exit
        == ExitReach::Reached
}

// spec BOT-2.48: a door that firing raises, whether it then stays up or comes back down, carries a
// player who fires it from on it, and none who fired it from beside it
#[test]
fn a_door_that_firing_raises_carries_who_fires_it_from_on_it() {
    for wait in ["-1", "3"] {
        assert!(raised_by(wait, 40.0, 88.0), "wait {wait}, from on it");
        assert!(
            !raised_by(wait, -200.0, -150.0),
            "wait {wait}, from beside it"
        );
    }
}

// spec BOT-2.31: a push that is always on lets a player by one way only, a fan's wind in a corridor
// as one leapt from in the air, and one that may be off, that is weak, or whose way is across
// stops none
#[test]
fn a_push_is_not_gone_against() {
    let goes = |pairs: &[(&str, &str)], [from, to]: [f32; 2], deep: f64| {
        let wind = cuboid([-9.0, -WIDE, deep], [9.0, WIDE, HIGH]);
        let map = Room {
            floor: vec![
                cuboid([-LONG, -WIDE, -HIGH], [-48.0, WIDE, 0.0]),
                cuboid([48.0, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
                cuboid([-48.0, -WIDE, -HIGH], [48.0, WIDE, deep]),
            ],
            entities: vec![entity("trigger_push", pairs, vec![wind])],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let reached = ground.reached(Vec3::new(from, 0.0, 24.0)).unwrap();
        reached.iter().any(|at| (at.x() - to).abs() < 16.0)
    };
    let (east, west) = ([-200.0, 200.0], [200.0, -200.0]);
    let against = ("angle", "180");
    for deep in [0.0, -200.0] {
        assert!(!goes(&[against, ("speed", "30")], east, deep), "{deep}");
        assert!(
            goes(&[against, ("speed", "30")], west, deep),
            "{deep}: with it"
        );
        assert!(!goes(&[against], east, deep), "{deep}: 1000");
    }
    for passed in [
        [against, ("speed", "10")],
        [against, ("spawnflags", "2")],
        [against, ("targetname", "fan")],
        [against, ("target", "way")],
        [("angle", "90"), ("speed", "30")],
        [("angle", "0"), ("speed", "30")],
    ] {
        assert!(goes(&passed, east, 0.0), "{passed:?}");
    }
    assert!(
        !goes(&[against, ("spawnflags", "256")], east, 0.0),
        "in easy not"
    );
}

// spec BOT-2.31, BOT-2.4: a push between a teleporter and where it sends the player stops no one
// that takes it, and what stands there does not make the way longer, as it does a leap's
#[test]
fn a_teleporter_passes_what_is_between() {
    let map = Room {
        world: split(),
        entities: vec![
            entity(
                "trigger_teleport",
                &[("target", "dest")],
                vec![cuboid([-300.0, -WIDE, 0.0], [-280.0, WIDE, 128.0])],
            ),
            entity(
                "info_teleport_destination",
                &[("targetname", "dest"), ("origin", "300 0 0")],
                Vec::new(),
            ),
            entity(
                "trigger_push",
                &[("angle", "180")],
                vec![cuboid([100.0, -WIDE, 0.0], [120.0, WIDE, HIGH])],
            ),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let route = ground
        .path(Vec3::new(-400.0, 0.0, 24.0), Vec3::new(320.0, 0.0, 24.0))
        .unwrap();
    assert!(
        (700.0..800.0).contains(&route.length()),
        "{}",
        route.length()
    );
}

// spec BOT-2.31: a move is against a push where it goes back along its way by any part, and the
// player's box touches its volume at any pace of the move, or at its end
#[test]
fn a_move_is_stopped_by_a_push_anywhere_on_it() {
    let stops = |way: [f32; 3], from: [f32; 3], to: [f32; 3]| {
        let volume = Volume {
            bounds: Bounds::new(
                Vec3::new(100.0, 200.0, 300.0),
                Vec3::new(104.0, 204.0, 304.0),
            ),
        };
        Push {
            volume,
            way: Vec3::from(way),
            velocity: Vec3::from(way) * 1000.0,
        }
        .stops(Vec3::from(from), Vec3::from(to))
    };
    let west = [-1.0, 0.0, 0.0];
    let at = |x: f32, y: f32, z: f32| [100.0 + x, 200.0 + y, 300.0 + z];
    // Over it halfway along each axis, beside it at both ends.
    assert!(stops(west, at(-70.0, 0.0, 0.0), at(70.0, 0.0, 0.0)));
    assert!(!stops(west, at(70.0, 0.0, 0.0), at(-70.0, 0.0, 0.0)));
    assert!(stops(
        [0.0, -1.0, 0.0],
        at(0.0, -70.0, 0.0),
        at(0.0, 70.0, 0.0)
    ));
    assert!(stops(
        [0.0, 0.0, -1.0],
        at(0.0, 0.0, -90.0),
        at(0.0, 0.0, 90.0)
    ));
    assert!(stops(west, at(-70.0, -70.0, -90.0), at(70.0, 70.0, 90.0)));
    // At its end alone, and short of it or past it all the way.
    assert!(stops(west, at(-40.0, 0.0, 0.0), at(-16.0, 0.0, 0.0)));
    assert!(!stops(west, at(-140.0, 0.0, 0.0), at(-30.0, 0.0, 0.0)));
    assert!(!stops(west, at(-70.0, 60.0, 0.0), at(70.0, 60.0, 0.0)));
    assert!(!stops(west, at(-70.0, 0.0, 90.0), at(70.0, 0.0, 90.0)));
    assert!(
        !stops(west, at(0.0, -70.0, 0.0), at(0.0, 70.0, 0.0)),
        "across it"
    );
}

// spec BOT-2.7: a door that stays stands where it starts, and once fired also where that moves it,
// each from where it is drawn; one nothing fires and one that comes back stand nowhere known
#[test]
fn a_door_stands_where_it_starts_and_where_it_goes() {
    let fired = Held::door(3);
    let door = Door {
        model: 1,
        from: Vec3::new(1.0, 2.0, 3.0),
        opener: Some(fired),
        open: Open::By(Vec3::new(10.0, 20.0, 30.0)),
        stays: Stays::Open,
        starts: Starts::Shut,
    };
    let (drawn, moved) = (Vec3::new(1.0, 2.0, 3.0), Vec3::new(11.0, 22.0, 33.0));
    let shut = Held::default();
    assert_eq!(door.stands(shut), Some(vec![drawn]));
    assert_eq!(door.stands(fired), Some(vec![drawn, moved]));
    let starts = Starts::Open;
    assert_eq!(Door { starts, ..door }.stands(shut), Some(vec![moved]));
    let stays = Stays::Returns;
    assert_eq!(Door { stays, ..door }.stands(fired), None);
    let open = Open::Gone;
    assert_eq!(Door { open, ..door }.stands(fired), None);
    let opener = None;
    assert_eq!(Door { opener, ..door }.stands(fired), None);
}

// spec BOT-2.4, BOT-2.7: a train is boarded at each stop whose deck the player is over, its sides
// the model's bounds as the engine loads them, its brushes' own (QBSP-13.5, BSP-15.4), from a step
// below its top up; one that waits to be fired, only at its first
#[test]
fn a_train_is_boarded_at_each_stop_the_player_is_over() {
    let fired = Held::door(3);
    let train = Train {
        model: 1,
        volume: Volume {
            bounds: Bounds::new(Vec3::new(100.0, 200.0, 0.0), Vec3::new(200.0, 400.0, 64.0)),
        },
        stops: vec![
            Vec3::new(10.0, 20.0, 30.0),
            Vec3::new(50.0, 60.0, 30.0),
            Vec3::new(10.0, 20.0, 300.0),
        ],
        opener: Some(fired),
        round: Round::Loops,
    };
    let on = |at: [f32; 3], held: Held| train.boarded(Vec3::from(at), held).collect::<Vec<usize>>();
    let top = 64.0 + 30.0 + FEET;
    assert_eq!(on([180.0, 300.0, top], fired), vec![0, 1]);
    assert_eq!(on([180.0, 300.0, top], Held::default()), vec![0]);
    let (west, east) = (110.0, 210.0);
    let (south, north) = (220.0, 420.0);
    for at in [[west, south, top], [west, south, top - CLIMB]] {
        assert_eq!(on(at, fired), vec![0], "{at:?}");
    }
    assert_eq!(on([east, 230.0, top + FINE], fired), vec![0]);
    assert_eq!(on([120.0, north, top], fired), vec![0]);
    for at in [
        [west - 0.5, south, top],
        [west, south - 0.5, top],
        [120.0, north + 0.5, top],
        [east + 0.5, 230.0, top],
        [west, south, top - CLIMB - 0.5],
        [west, south, top + FINE + 0.5],
    ] {
        assert_eq!(on(at, fired), Vec::<usize>::new(), "{at:?}");
    }
    assert_eq!(on([180.0, 300.0, top + 270.0], fired), vec![2]);
}

// spec BOT-2.45, BOT-2.28: a train goes on from each corner round to it again, but one that parks
// goes on from no corner after the one it parks at, and does not rise from there under a player
// over it (e1m4's bridge, which sinks for good)
#[test]
fn a_train_that_parks_goes_on_from_no_corner_after() {
    let stops = vec![
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(0.0, 0.0, -400.0),
        Vec3::new(0.0, 0.0, -200.0),
    ];
    let train = |round: Round| Train {
        model: 1,
        volume: Volume {
            bounds: Bounds::new(Vec3::new(0.0, 0.0, 0.0), Vec3::new(100.0, 100.0, 30.0)),
        },
        stops: stops.clone(),
        opener: None,
        round,
    };
    let onward =
        |round: Round, from: usize| train(round).onward(&stops, from).collect::<Vec<usize>>();
    assert_eq!(onward(Round::Loops, 1), vec![2, 0, 1]);
    assert_eq!(onward(Round::ParksAt(1), 0), vec![1]);
    assert_eq!(onward(Round::ParksAt(1), 1), Vec::<usize>::new());
    assert_eq!(onward(Round::ParksAt(1), 2), vec![0, 1]);
    assert_eq!(onward(Round::ParksAt(0), 1), vec![2, 0]);
    // Over the train at its lowest stop, below where a player stands on it at its first.
    let over = Vec3::new(50.0, 50.0, -200.0);
    let rises = |round: Round| train(round).rises_under(over, Held::default());
    assert_eq!(rises(Round::Loops), Some(1));
    assert_eq!(rises(Round::ParksAt(1)), None);
}

// No spec statement: L-241, a search past the places it may take gives up, with no graph, and
// a cap lower than MOST_PLACES holds
#[test]
fn a_search_past_its_cap_gives_up() {
    let map = Room::default().map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let start = ground.spawns()[0];
    let places = ground.reached(start).unwrap().len();
    assert!(ground.graph(&[start]).is_some());
    let ground = ground.with_most_places(places);
    assert!(ground.reached(start).is_some());
    let ground = ground.with_most_places(places - 1);
    assert!(ground.reached(start).is_none());
    assert!(ground.graph(&[start]).is_none());
}

/// A wall 4 thick across the room at x 8 to 12, with a door named `gate` in its middle that opens
/// upward, and a `trigger_once` 6 thick that fires `gate`, from `trigger_x` to 6 past it.
fn gate_fired_at(trigger_x: f64) -> Room {
    let wall = vec![
        cuboid([8.0, -WIDE, 0.0], [12.0, -32.0, HIGH]),
        cuboid([8.0, 32.0, 0.0], [12.0, WIDE, HIGH]),
        cuboid([8.0, -32.0, 128.0], [12.0, 32.0, HIGH]),
    ];
    let door = entity(
        "func_door",
        &[("targetname", "gate"), ("angle", "-1"), ("wait", "-1")],
        vec![cuboid([8.0, -32.0, 0.0], [12.0, 32.0, 128.0])],
    );
    let trigger = entity(
        "trigger_once",
        &[("target", "gate")],
        vec![cuboid(
            [trigger_x, -32.0, 0.0],
            [trigger_x + 6.0, 32.0, 64.0],
        )],
    );
    Room {
        world: wall,
        entities: vec![door, trigger],
        ..Room::default()
    }
}

// spec BOT-2.29: a trigger laid against a door's face, which no place's box reaches, is touched by
// a walk up to the door; one just behind the shut door, less than a pace on, is not, as the door
// stops the walk
#[test]
fn a_trigger_against_a_door_is_walked_into() {
    let exit = |trigger_x: f64| {
        gate_fired_at(trigger_x)
            .checked(Moves::Player)
            .unwrap()
            .exit
    };
    // The place nearest the door is at x -16, whose box ends at x 0.
    assert_eq!(exit(2.0), ExitReach::Reached, "in front of the door");
    assert_eq!(exit(13.0), ExitReach::NotReached, "behind it");
}

// spec BOT-2.28: a train that rises through the floor from under it carries a player standing over
// it up to its next stop, onto a ledge it could not climb to
#[test]
fn a_train_rising_from_under_the_floor_carries_a_player_up() {
    let corner = |name: &str, next: &str, origin: &str| {
        let pairs = [("targetname", name), ("target", next), ("origin", origin)];
        entity("path_corner", &pairs, Vec::new())
    };
    let ledge = cuboid([164.0, -WIDE, 0.0], [LONG, WIDE, 192.0]);
    let lift = |entities: Vec<Entity>| {
        let map = Room {
            world: vec![ledge.clone()],
            entities,
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let reached = ground.reached(Vec3::new(-400.0, 0.0, 24.0)).unwrap();
        reached
            .iter()
            .any(|at| at.x() > 200.0 && (at.z() - 216.0).abs() < FINE)
    };
    let train = vec![
        entity(
            "func_train",
            &[("target", "down")],
            vec![cuboid([100.0, -32.0, -56.0], [164.0, 32.0, -40.0])],
        ),
        corner("down", "up", "100 -32 -56"),
        corner("up", "down", "100 -32 176"),
    ];
    assert!(lift(train), "with the train");
    assert!(!lift(Vec::new()), "without");
}

// spec BOT-2.32: a push up a shaft lifts a player who jumps into it, and the player steers onto a
// ledge beside the shaft's top; one too weak to lift the player over the ledge does not
#[test]
fn a_push_up_a_shaft_lifts_a_player_onto_a_ledge() {
    let ledge = cuboid([200.0, -WIDE, 0.0], [LONG, WIDE, 160.0]);
    let lifted = |speed: &str| {
        let push = entity(
            "trigger_push",
            &[("angle", "-1"), ("speed", speed)],
            vec![cuboid([150.0, -32.0, 40.0], [200.0, 32.0, 140.0])],
        );
        let map = Room {
            world: vec![ledge.clone()],
            entities: vec![push],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let reached = ground.reached(Vec3::new(-400.0, 0.0, 24.0)).unwrap();
        reached
            .iter()
            .any(|at| at.x() > 216.0 && (at.z() - 184.0).abs() < FINE)
    };
    assert!(lifted("30"), "300 up");
    assert!(!lifted("12"), "120 up");
}

// spec BOT-2.33: a bridge that rises out of a pit when fired and sinks back after its wait bears a
// player across while it is up; with nothing to fire it the pit is not crossed
#[test]
fn a_bridge_that_sinks_back_bears_a_player_while_it_is_up() {
    let exit = |fired: bool| {
        let bridge = entity(
            "func_door",
            &[
                ("targetname", "bridge"),
                ("angle", "-1"),
                ("wait", "10"),
                ("lip", "-168"),
            ],
            vec![cuboid([0.0, -WIDE, -200.0], [384.0, WIDE, -184.0])],
        );
        let mut entities = vec![bridge];
        if fired {
            entities.push(entity(
                "trigger_once",
                &[("target", "bridge")],
                vec![cuboid([-100.0, -WIDE, 0.0], [-80.0, WIDE, 64.0])],
            ));
        }
        Room {
            floor: vec![
                cuboid([-LONG, -WIDE, -HIGH], [0.0, WIDE, 0.0]),
                cuboid([384.0, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
            ],
            entities,
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap()
        .exit
    };
    assert_eq!(exit(true), ExitReach::Reached, "fired");
    assert_eq!(exit(false), ExitReach::NotReached, "never fired");
}

// spec BOT-2.34: a running jump across a gap 148 wide comes down under a lintel 91 high whose face
// is 24 short of the far side, which its peak would meet, as the player jumps before the edge;
// under a lintel lower than the player stands, no jump passes
#[test]
fn a_leap_comes_down_under_a_lintel_past_a_gap() {
    let exit = |lintel: f64| {
        Room {
            world: vec![cuboid([120.0, -WIDE, lintel], [124.0, WIDE, HIGH])],
            floor: vec![
                cuboid([-LONG, -WIDE, -HIGH], [0.0, WIDE, 0.0]),
                cuboid([148.0, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
            ],
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap()
        .exit
    };
    assert_eq!(
        exit(91.0),
        ExitReach::Reached,
        "a lintel as high as e4m2's window"
    );
    assert_eq!(
        exit(48.0),
        ExitReach::NotReached,
        "a lintel lower than the player"
    );
}

// spec BOT-2.35: a running jump lands on a train at a stop other than the one the search's
// collision has it at, and leaps off it there; the train carries the player across a pit between,
// which with no train is not crossed
#[test]
fn a_leap_lands_on_and_off_a_train_away_from_where_it_starts() {
    let exit = |corners: Option<[&str; 2]>| {
        let corner = |name: &str, next: &str, origin: &str| {
            let pairs = [("targetname", name), ("target", next), ("origin", origin)];
            entity("path_corner", &pairs, Vec::new())
        };
        let entities = corners.map_or_else(Vec::new, |[first, second]| {
            vec![
                entity(
                    "func_train",
                    &[("target", "first")],
                    vec![cuboid([0.0, -32.0, -16.0], [64.0, 32.0, 0.0])],
                ),
                corner("first", "second", first),
                corner("second", "first", second),
            ]
        });
        Room {
            floor: vec![
                cuboid([-LONG, -WIDE, -HIGH], [0.0, WIDE, 0.0]),
                cuboid([400.0, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
            ],
            entities,
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap()
        .exit
    };
    let (near, far) = ("80 -32 -16", "260 -32 -16");
    assert_eq!(
        exit(Some([far, near])),
        ExitReach::Reached,
        "landed on away from its start"
    );
    assert_eq!(
        exit(Some([near, far])),
        ExitReach::Reached,
        "leapt off away from its start"
    );
    assert_eq!(exit(None), ExitReach::NotReached, "no train");
}

// spec BOT-2.37: a bridge that slides into a wall when its trigger is touched, and comes back
// after its wait, is crossed by a run that ends in a running jump while it still bears the player;
// one that slides away too fast is not crossed, unless its trigger starts far enough out on it
#[test]
fn a_bridge_that_slides_away_is_crossed_at_a_run() {
    /// Where the bridge begins, from the floor before the pit, and where it ends, at the floor
    /// across the pit, west of the room's exit.
    const NEAR: f64 = -100.0;
    const FAR: f64 = 348.0;
    let exit = |speed: &str, trigger_west: f64| {
        let bridge = entity(
            "func_door",
            &[
                ("targetname", "bridge"),
                ("angle", "270"),
                ("wait", "10"),
                ("lip", "-8"),
                ("speed", speed),
            ],
            vec![cuboid([NEAR, -WIDE, -16.0], [FAR, WIDE, 0.0])],
        );
        let trigger = entity(
            "trigger_multiple",
            &[("target", "bridge"), ("wait", "10")],
            vec![cuboid(
                [NEAR + trigger_west, -WIDE, 16.0],
                [FAR, WIDE, 48.0],
            )],
        );
        Room {
            floor: vec![
                cuboid([-LONG, -WIDE, -HIGH], [NEAR, WIDE, 0.0]),
                cuboid([FAR, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
            ],
            entities: vec![bridge, trigger],
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap()
        .exit
    };
    // At 300 a second the bridge bears the player for 320 * 256 / 300, about 273 units of run:
    // a jump carries the player the rest of the way across.
    assert_eq!(exit("300", 0.0), ExitReach::Reached, "a run, then a jump");
    assert_eq!(exit("400", 0.0), ExitReach::NotReached, "too fast");
    assert_eq!(
        exit("400", 100.0),
        ExitReach::Reached,
        "too fast, but the trigger is 100 in"
    );
}

// spec BOT-2.38: a running jump leaves a plat's top, where the plat has carried the player, as it
// leaves a floor, across a pit to a ledge a little lower; across a pit wider than a jump clears,
// the ledge is not reached
#[test]
fn a_leap_leaves_a_plats_top() {
    /// Where the plat's east edge, and the pit, are: west of the room's exit.
    const PIT: f64 = 14.0;
    let exit = |gap: f64| {
        let plat = entity(
            "func_plat",
            &[("height", "128")],
            vec![cuboid([PIT - 64.0, -32.0, 112.0], [PIT, 32.0, 128.0])],
        );
        Room {
            floor: vec![
                cuboid([-LONG, -WIDE, -HIGH], [PIT, WIDE, 0.0]),
                cuboid([PIT + gap, -WIDE, -HIGH], [LONG, WIDE, 112.0]),
            ],
            entities: vec![plat],
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap()
        .exit
    };
    assert_eq!(exit(112.0), ExitReach::Reached, "a jump across");
    assert_eq!(exit(280.0), ExitReach::NotReached, "wider than a jump");
}

// spec BOT-2.39: an exit that is a thin plate in a pit, under a hole in the floor, is reached by
// falling through it to the pit's bottom; with the pit capped, it is not
#[test]
fn a_fall_through_an_exit_reaches_it() {
    let exit = |capped: bool| {
        let mut floor = vec![
            cuboid([-LONG, -WIDE, -HIGH], [100.0, WIDE, 0.0]),
            cuboid([200.0, -WIDE, -HIGH], [LONG, WIDE, 0.0]),
            cuboid([100.0, -WIDE, -HIGH], [200.0, WIDE, -160.0]),
        ];
        if capped {
            floor.push(cuboid([100.0, -WIDE, -16.0], [200.0, WIDE, 0.0]));
        }
        let plate = entity(
            "trigger_changelevel",
            &[("map", "next")],
            vec![cuboid([100.0, -WIDE, -40.0], [200.0, WIDE, -34.0])],
        );
        Room {
            // The room's own exit is walled off.
            world: vec![cuboid([300.0, -WIDE, 0.0], [316.0, WIDE, HIGH])],
            floor,
            entities: vec![plate],
        }
        .checked(Moves::Player)
        .unwrap()
        .exit
    };
    assert_eq!(exit(false), ExitReach::Reached, "a hole over it");
    assert_eq!(exit(true), ExitReach::NotReached, "capped");
}

// spec BOT-2.40: under e1m8's gravity of 100 a running jump, followed through the air, reaches a
// ledge 120 high that no jump under the gravity of 800 reaches
#[test]
fn a_jump_under_a_weak_gravity_reaches_a_high_ledge() {
    let exit = |gravity: f32| {
        let map = Room {
            world: vec![cuboid([300.0, -WIDE, 0.0], [LONG, WIDE, 120.0])],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let mut ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        ground.moves_by(&qs_sim::Motion {
            gravity,
            ..qs_sim::Motion::DECLARED
        });
        ground.playability(lump).unwrap().exit
    };
    assert_eq!(exit(100.0), ExitReach::Reached, "e1m8's gravity");
    assert_eq!(exit(800.0), ExitReach::NotReached, "the declared gravity");
}

// spec BOT-2.41: a trigger with `health` whose box closes round a solid altar is shot where a line
// toward its middle meets its box, and the door it fires opens the way to the exit
#[test]
fn a_trigger_round_a_solid_altar_is_shot() {
    let exit = |shot: bool| {
        let gate = entity(
            "func_door",
            &[("targetname", "gate"), ("angle", "-1")],
            vec![cuboid([300.0, -WIDE, 0.0], [316.0, WIDE, HIGH])],
        );
        let mut entities = vec![gate];
        if shot {
            entities.push(entity(
                "trigger_once",
                &[("target", "gate"), ("health", "50")],
                vec![cuboid([-108.0, -40.0, 0.0], [-52.0, 40.0, 56.0])],
            ));
        }
        Room {
            world: vec![cuboid([-100.0, -32.0, 0.0], [-60.0, 32.0, 48.0])],
            entities,
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap()
        .exit
    };
    assert_eq!(exit(true), ExitReach::Reached, "the altar shot");
    assert_eq!(exit(false), ExitReach::NotReached, "nothing to shoot");
}

// spec BOT-2.42: a ledge that is a touch door starting open slides out of the wall as a player
// comes to it and bears the player up to a shelf; one that does not start open slides away
#[test]
fn a_touch_door_that_starts_open_is_a_ledge() {
    let exit = |spawnflags: &str| {
        let ledge = entity(
            "func_door",
            &[("spawnflags", spawnflags), ("angle", "90"), ("lip", "-8")],
            vec![cuboid([100.0, 96.0, 24.0], [200.0, WIDE, 36.0])],
        );
        Room {
            world: vec![cuboid([200.0, -WIDE, 0.0], [LONG, WIDE, 72.0])],
            entities: vec![ledge],
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap()
        .exit
    };
    assert_eq!(exit("1"), ExitReach::Reached, "starts open");
    assert_eq!(exit("0"), ExitReach::NotReached, "starts shut");
}

// spec BOT-2.43: with Shub-Niggurath in the map, the teleporter into the train that circles it ends
// the game, and Shub-Niggurath is not taken to die when a player sees it
#[test]
fn shub_niggurath_dies_only_by_the_teleporter() {
    let exit = |entities: Vec<Entity>| {
        Room {
            // The room's own exit is walled off, behind a door only `gate` opens.
            world: vec![cuboid([300.0, -WIDE, 0.0], [316.0, 64.0, HIGH])],
            entities,
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap()
        .exit
    };
    let gate = || {
        entity(
            "func_door",
            &[("targetname", "gate"), ("angle", "-1")],
            vec![cuboid([300.0, 64.0, 0.0], [316.0, WIDE, HIGH])],
        )
    };
    let shub = || {
        entity(
            "monster_oldone",
            &[("origin", "200 0 24"), ("target", "gate")],
            Vec::new(),
        )
    };
    let teleporter = || {
        entity(
            "trigger_teleport",
            &[("target", "train")],
            vec![cuboid([-100.0, -32.0, 0.0], [-60.0, 32.0, 64.0])],
        )
    };
    let train = || {
        entity(
            "misc_teleporttrain",
            &[("targetname", "train"), ("origin", "200 0 64")],
            Vec::new(),
        )
    };
    assert_eq!(
        exit(vec![gate(), shub(), teleporter(), train()]),
        ExitReach::Reached,
        "the teleporter"
    );
    assert_eq!(
        exit(vec![gate(), shub()]),
        ExitReach::NotReached,
        "seen only"
    );
    assert_eq!(
        exit(vec![gate(), teleporter(), train()]),
        ExitReach::NotReached,
        "no Shub-Niggurath"
    );
}

// spec BOT-2.44: a jump onto a ledge too narrow for a pace's place to stand on carries the player
// on to the wall behind the ledge, where it stands, and from there along the ledge
#[test]
fn a_jump_onto_a_narrow_ledge_ends_against_its_wall() {
    let found = Room {
        // A pit across the room, and past it a floor too high to jump onto, with the exit.
        floor: vec![
            cuboid([-LONG, -WIDE, -HIGH], [192.0, WIDE, 0.0]),
            cuboid([384.0, -WIDE, -HIGH], [LONG, WIDE, 70.0]),
        ],
        world: vec![
            // A wall along the room's side, and two ledges against it, 16 and 14 wide: a jump up
            // from the floor, and a jump up from that, along the pit to the floor past it.
            cuboid([-LONG, 122.0, -HIGH], [LONG, WIDE, HIGH]),
            cuboid([-LONG, 106.0, 0.0], [192.0, 122.0, 32.0]),
            cuboid([192.0, 108.0, -HIGH], [384.0, 122.0, 70.0]),
        ],
        ..Room::default()
    }
    .checked(Moves::Player)
    .unwrap();
    assert_eq!(found.exit, ExitReach::Reached);
}

// spec BOT-2.45: a train that comes to a corner with a `wait` below 0 stays there, and fills the
// way it stands in; one that goes on round its corners is taken to be out of the way
#[test]
fn a_train_parked_in_a_doorway_shuts_it() {
    let exit = |wait: &str| {
        let corner = |name: &str, next: &str, origin: &str, wait: &str| {
            entity(
                "path_corner",
                &[
                    ("targetname", name),
                    ("target", next),
                    ("origin", origin),
                    ("wait", wait),
                ],
                Vec::new(),
            )
        };
        Room {
            // A wall across the room with a doorway 64 wide in its middle.
            world: vec![
                cuboid([0.0, -WIDE, 0.0], [16.0, -32.0, HIGH]),
                cuboid([0.0, 32.0, 0.0], [16.0, WIDE, HIGH]),
            ],
            entities: vec![
                // Drawn in the doorway, it spawns in the wall beside it and comes back.
                entity(
                    "func_train",
                    &[("target", "aside")],
                    vec![cuboid([0.0, -32.0, 0.0], [16.0, 32.0, HIGH])],
                ),
                corner("aside", "doorway", "0 48 0", "0"),
                corner("doorway", "aside", "0 -32 0", wait),
            ],
            ..Room::default()
        }
        .checked(Moves::Player)
        .unwrap()
        .exit
    };
    assert_eq!(exit("-1"), ExitReach::NotReached, "parks in the doorway");
    assert_eq!(exit("0"), ExitReach::Reached, "goes on");
}
