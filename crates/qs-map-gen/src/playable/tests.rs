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
    After, Approach, Avoid, CLIMB, Crossing, Crossings, Door, ExitReach, Explored, FEET, FINE,
    Graph, Ground, HALF, Held, JUMP, Jumps, LEAP, Landing, LiftTravel, LiftTrigger, Linked,
    MOST_DOORS, Mover, Moves, Open, PACE, PlayError, Playability, Push, Search, Skill, Sought,
    Starts, Stays, TOUCH_GAP, Through, Train, Volume, Wading, Way, Where,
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
/// A door where it is drawn, standing.
const STILL: Mover = Mover {
    origin: Vec3::ZERO,
    nextthink: 0.0,
    velocity: Vec3::ZERO,
};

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
        ground.reaches(Held::default(), Vec3::new(x, 0.0, 24.0), at)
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
// wide or less, and sends it up for a player within 4 of a place where its box touches it
#[test]
fn a_plat_is_sent_up_from_within_its_trigger() {
    let touched = |width: f32, x: f32| {
        LiftTrigger::of_plat([0.0, 0.0], [width, 200.0]).touched_near(Vec3::new(x, 100.0, 24.0))
    };
    for (x, sent) in [(12.0, false), (13.0, true), (187.0, true), (188.0, false)] {
        assert_eq!(touched(200.0, x), sent, "{x}");
    }
    for (x, sent) in [(12.0, false), (13.0, true), (38.0, true), (39.0, false)] {
        assert_eq!(touched(50.0, x), sent, "narrow, {x}");
    }
    let aside = |y: f32| {
        LiftTrigger::of_plat([0.0, 0.0], [200.0, 200.0]).touched_near(Vec3::new(100.0, y, 24.0))
    };
    assert_eq!(
        [12.0, 13.0, 187.0, 188.0].map(aside),
        [false, true, true, false]
    );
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
        min: [-75.0, 0.0],
        max: [75.0, 1.0],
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

// spec BOT-2.21: a route counts a walk up to a trigger made in any state the place is reached in:
// door g, opened from the start, stands right before door far, whose trigger is over it, so the
// walk up to that trigger goes through g, open in every state the place before is reached in
#[test]
fn a_route_walks_up_to_a_trigger_in_the_states_its_place_has() {
    let wall = vec![
        cuboid([0.0, -WIDE, 0.0], [20.0, -32.0, HIGH]),
        cuboid([0.0, 32.0, 0.0], [20.0, WIDE, HIGH]),
        cuboid([0.0, -32.0, 128.0], [20.0, 32.0, HIGH]),
    ];
    let far = cuboid([4.0, -32.0, 0.0], [20.0, 32.0, 128.0]);
    let map = Room {
        world: wall,
        entities: vec![
            entity(
                "func_door",
                &[("targetname", "g"), ("angle", "-1")],
                vec![cuboid([0.0, -32.0, 0.0], [4.0, 32.0, 128.0])],
            ),
            entity(
                "func_door",
                &[("targetname", "far"), ("angle", "-1")],
                vec![far.clone()],
            ),
            entity("trigger_multiple", &[("target", "far")], vec![far]),
            entity(
                "trigger_once",
                &[("target", "g")],
                vec![cuboid([-416.0, -WIDE, 0.0], [-384.0, WIDE, 128.0])],
            ),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let g = (1..bsp.models.len())
        .find(|&model| {
            Volume::of_model(&bsp, model).is_some_and(|volume| {
                (volume.bounds.mins().x() - 0.0).abs() < 2.0
                    && (volume.bounds.maxs().x() - 4.0).abs() < 2.0
            })
        })
        .unwrap();
    let start = ground.spawns()[0];
    let graph = ground.graph(&[start]).unwrap();
    let from = graph.nearest(start).unwrap();
    let to = graph.nearest(Vec3::new(200.0, 0.0, 24.0)).unwrap();
    assert!(graph.point(to).is_some_and(|at| at.x() > 100.0));
    // Door g is open now; door far stands shut until its trigger is touched.
    let shut = graph.shut(
        |linked| match linked {
            Linked::Model(model) if model == g => None,
            Linked::Model(_) | Linked::Box(_) => Some(STILL),
        },
        |_| 1,
        Vec3::ZERO,
    );
    let avoid = Avoid::default().and_shut(shut);
    assert!(
        graph
            .route_avoiding(from, to, &avoid, Wading::Through)
            .is_some()
    );
}

// spec BOT-2.21: a walk up to a trigger is stopped by anything solid along its way, not only at its
// end: a post the diagonal walk passes, clear of where it starts and where it ends, stops it
#[test]
fn a_walk_up_to_a_trigger_is_stopped_along_its_way() {
    let walks = |post: bool| {
        let world = if post {
            vec![cuboid([2.0, -30.0, 0.0], [8.0, -24.0, 128.0])]
        } else {
            Vec::new()
        };
        let map = Room {
            world,
            entities: vec![entity(
                "trigger_multiple",
                &[("target", "far")],
                vec![cuboid([12.0, 12.0, 0.0], [20.0, 20.0, 128.0])],
            )],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let trigger = ground
            .firings
            .iter()
            .find_map(|firing| match firing.at {
                Where::Inside(volume) => Some(volume),
                _ => None,
            })
            .unwrap();
        ground.approach(Held::default(), trigger, Vec3::new(-16.0, -16.0, 24.0))
    };
    assert_eq!(walks(false), Some(Approach::WalkUp));
    assert_eq!(walks(true), None);
}

// spec BOT-2.21: the places a route looks at for a walk up to a trigger reach as far as a walk
// up goes: a player half a player, a pace and the touch gap from its side, less a little, walks up
// to it and stands where the route looks, and one a little further does not walk up
#[test]
fn a_route_looks_for_walk_ups_as_far_as_they_go() {
    let map = Room {
        entities: vec![entity(
            "trigger_multiple",
            &[("target", "far")],
            vec![cuboid([12.0, -16.0, 0.0], [20.0, 16.0, 128.0])],
        )],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let trigger = ground
        .firings
        .iter()
        .find_map(|firing| match firing.at {
            Where::Inside(volume) => Some(volume),
            _ => None,
        })
        .unwrap();
    let reach = HALF + PACE + TOUCH_GAP;
    let near = Vec3::new(12.0 - reach + 0.5, 0.0, 24.0);
    assert_eq!(
        ground.approach(Held::default(), trigger, near),
        Some(Approach::WalkUp)
    );
    assert!(trigger.walked_up_from().holds(near));
    let far = Vec3::new(12.0 - reach - 0.5, 0.0, 24.0);
    assert_eq!(ground.approach(Held::default(), trigger, far), None);
}

// spec BOT-2.21: a door's trigger field is spawned at origin 0 from the door's own bounds
// (`spawn_field`), so a door that opens at a touch and is moved by its origin key fires its
// targets from beside where its model's coordinates put it
#[test]
fn a_doors_trigger_field_stays_at_its_models_coordinates() {
    let map = Room {
        entities: vec![
            entity(
                "func_door",
                &[("origin", "-1000 0 0"), ("target", "far"), ("angle", "-1")],
                vec![cuboid([984.0, -32.0, 0.0], [1016.0, 32.0, 128.0])],
            ),
            entity(
                "func_door",
                &[("targetname", "far"), ("angle", "-1")],
                vec![cuboid([-300.0, 64.0, 0.0], [-284.0, 96.0, 64.0])],
            ),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let field = ground
        .firings
        .iter()
        .find_map(|firing| match firing.at {
            Where::Inside(volume) => Some(volume),
            _ => None,
        })
        .unwrap();
    assert!(
        (field.bounds.mins().x() - (984.0 - 60.0)).abs() < 2.0,
        "{field:?}"
    );
    assert!(
        (field.bounds.maxs().z() - (128.0 + 8.0)).abs() < 2.0,
        "{field:?}"
    );
}

// spec BOT-2.21: the game's `pos1` and `pos2` of a plat are origins, which start where its `origin`
// key puts it, so a plat drawn 64 below and moved up by its origin key stands where the game has
// it
#[test]
fn a_plat_moved_by_its_origin_stands_where_the_game_has_it() {
    let map = Room {
        floor: vec![cuboid([-LONG, -WIDE, -HIGH], [LONG, WIDE, 0.0])],
        entities: vec![entity(
            "func_plat",
            &[
                ("height", "128"),
                ("targetname", "lift"),
                ("origin", "0 0 64"),
            ],
            vec![cuboid([-100.0, -25.0, -64.0], [100.0, 25.0, -56.0])],
        )],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let mut ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let model = ground.lifts[0].plat.unwrap();
    let holds =
        |ground: &Ground<'_>, z: f32| ground.blocked(Held::default(), Vec3::new(0.0, 0.0, z));
    assert_eq!([30.0, 158.0].map(|z| holds(&ground, z)), [true, false]);
    ground.lifts_travel(&[LiftTravel {
        model,
        up: 64.0 + 128.0,
        down: 64.0,
        trigger: None,
    }]);
    assert_eq!(
        [30.0, 158.0, 222.0].map(|z| holds(&ground, z)),
        [false, true, false]
    );
}

// spec BOT-2.4: a fall over a plat lands on it at its bottom, where it waits (plats.qc:
// setorigin (self, self.pos2)), and not in its shaft, and its edge bears the player there
#[test]
fn a_plat_at_its_bottom_is_stepped_onto_and_ridden() {
    assert_eq!(shaft_plat("108"), ExitReach::Reached);
    // Its bottom 200 down, on the floor of its shaft, it is reached only by falling there.
    assert_eq!(shaft_plat("296"), ExitReach::Reached);
}

/// The west end of [`lift_beside_landing`]'s plat.
const LIFT_WEST: f64 = -64.0;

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

// spec BOT-2.4: a jump clears LEAP onto level or lower ground, less onto higher, and nothing above
// JUMP: three quarters of the way its box flies where it has a quarter of the jump's height left
#[test]
fn a_leap_is_as_wide_as_the_time_over_its_landing() {
    let near = |rise: f32, wide: f32| {
        let leapt = Jumps::measured(JUMP).onto(rise).unwrap();
        assert!((leapt - wide).abs() < FINE, "{rise}: {leapt}, not {wide}");
    };
    near(0.0, LEAP);
    near(-40.0, LEAP);
    near(JUMP * 0.75, (LEAP - 32.0) * 0.75 + 32.0);
    near(JUMP, (LEAP - 32.0) * 0.5 + 32.0);
    assert_eq!(Jumps::measured(JUMP).onto(JUMP + 1.0), None);
}

// spec BOT-2.19: at twice the gravity a jump is half of its 45.56 up lower and a leap half as far,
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
                    origin: Vec3::from(origin),
                    nextthink: 0.0,
                    velocity: Vec3::ZERO,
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
                    origin: Vec3::new(0.0, 0.0, sunk),
                    nextthink: 1.0,
                    velocity: Vec3::ZERO,
                })
            });
            let route = graph.route_avoiding(start, on(goal), &away, Wading::Through);
            assert_eq!(route.is_some(), reached, "wait {wait}, {sunk} down, {goal}");
        }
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

// spec BOT-2.10: a bridge that toggles is a floor once fired in when nothing can fire it out
// again, and none when something can: fired twice, by two, by its key or by a shot
#[test]
fn a_toggled_bridge_stays_in_when_fired_once() {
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
        assert!(!toggled_in(&[], two.collect()), "two, {class}");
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
        assert!(!toggled_in(&[], firers.clone()), "{firers:?}");
    }
    let shot = [("health", "1")];
    assert!(!toggled_in(&shot, vec![button("bridge", "-1")]), "shot");
    let keyed = [("spawnflags", "41")];
    assert!(!toggled_in(&keyed, vec![button("bridge", "-1")]), "its key");
    // Linked with another that has a name, it is fired by both.
    let other = entity(
        "func_door",
        &[("targetname", "bridge"), ("spawnflags", "33")],
        vec![cuboid([-200.0, 64.0, -16.0], [200.0, 80.0, 0.0])],
    );
    assert!(
        !toggled_in(&[], vec![button("bridge", "-1"), other]),
        "linked"
    );
}

// spec BOT-2.8: a push that is always on lets a player by one way only, a fan's wind in a corridor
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

// spec BOT-2.8, BOT-2.4: a push between a teleporter and where it sends the player stops no one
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

// spec BOT-2.8: a move is against a push where it goes back along its way by any part, and the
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
        through: Through::Shut,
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

// spec BOT-2.21: a door that only a trigger opens, standing a step high across the room, is
// stepped onto and off while it stands closed: no move onto its top or off it passes into its box
#[test]
fn a_shut_door_a_step_high_is_walked_over() {
    let block = cuboid([-8.0, -WIDE, 0.0], [8.0, WIDE, 16.0]);
    let door = [("targetname", "gate"), ("angle", "-2")];
    let map = Room {
        world: Vec::new(),
        floor: Vec::new(),
        entities: vec![entity("func_door", &door, vec![block])],
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let start = ground.spawns()[0];
    let graph = ground.graph(&[start]).unwrap();
    let from = graph.nearest(start).unwrap();
    let to = graph.nearest(Vec3::new(200.0, 0.0, 24.0)).unwrap();
    let shut = graph.shut(|_| Some(STILL), |_| 1, Vec3::ZERO);
    let avoid = Avoid::default().and_shut(shut);
    let route = graph.route_avoiding(from, to, &avoid, Wading::Through);
    let over = route
        .as_ref()
        .and_then(|route| route.points().iter().map(|p| p.z()).reduce(f32::max));
    assert_eq!(over, Some(16.0 + FEET), "{route:?}");
}

/// Whether a route of the room with [`walled`]'s door, which only a trigger before it opens,
/// leads from the start to behind the door in `format`, with the door's `pairs`, while the door
/// stands where it is drawn and `stands` says whether the trigger still stands.
fn routed_past_gate(format: BspFormat, pairs: &[(&str, &str)], stands: bool) -> bool {
    routed_past_fired_gate(format, pairs, &[], stands)
}

/// As [`routed_past_gate`], with `fired` more keys of the trigger, and a puzzle piece `soul` in
/// the room.
fn routed_past_fired_gate(
    format: BspFormat,
    pairs: &[(&str, &str)],
    fired: &[(&str, &str)],
    stands: bool,
) -> bool {
    let (world, door) = walled(&[[("targetname", "gate")].as_slice(), pairs].concat());
    let trigger = entity(
        "trigger_multiple",
        &[[("target", "gate")].as_slice(), fired].concat(),
        vec![cuboid([-112.0, -WIDE, 0.0], [-96.0, WIDE, HIGH])],
    );
    let piece = entity(
        "puzzle_piece",
        &[("puzzle_id", "soul"), ("origin", "-300 64 24")],
        Vec::new(),
    );
    let map = Room {
        world,
        entities: vec![door, trigger, piece],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default()
        .for_game(format)
        .compile(&map, None)
        .unwrap();
    let bsp = Bsp::read_format(&compiled.bsp, BspLoader::default(), format, &[]).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let start = ground.spawns()[0];
    let graph = ground.graph(&[start]).unwrap();
    let from = graph.nearest(start).unwrap();
    let to = graph.nearest(Vec3::new(200.0, 0.0, 24.0)).unwrap();
    let shut = graph.shut(|_| Some(STILL), |_| usize::from(stands), Vec3::ZERO);
    let avoid = Avoid::default().and_shut(shut);
    graph
        .route_avoiding(from, to, &avoid, Wading::Through)
        .is_some()
}

// spec BOT-2.21: a trigger that only one way sets off (one with angles) opens no door for a route,
// which cannot tell which way the walker faces as it comes through
#[test]
fn a_one_way_trigger_opens_no_door_for_a_route() {
    assert!(routed_past_fired_gate(BspFormat::Quake, &[], &[], true));
    let one_way = [("angle", "90")];
    assert!(!routed_past_fired_gate(
        BspFormat::Quake,
        &[],
        &one_way,
        true
    ));
}

// spec BOT-2.21: a touch door's trigger field is a trigger like any other: walking through the door
// opens the named door behind it that the first door fires
#[test]
fn a_doors_trigger_field_opens_the_door_it_fires() {
    let wall = |x: f64| {
        vec![
            cuboid([x, -WIDE, 0.0], [x + 16.0, -32.0, HIGH]),
            cuboid([x, 32.0, 0.0], [x + 16.0, WIDE, HIGH]),
            cuboid([x, -32.0, 128.0], [x + 16.0, 32.0, HIGH]),
        ]
    };
    let leaf = |x: f64| vec![cuboid([x, -32.0, 0.0], [x + 16.0, 32.0, 128.0])];
    let map = Room {
        world: [wall(0.0), wall(96.0)].concat(),
        entities: vec![
            entity("func_door", &[("target", "b"), ("angle", "-1")], leaf(0.0)),
            entity(
                "func_door",
                &[("targetname", "b"), ("angle", "-1")],
                leaf(96.0),
            ),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let start = ground.spawns()[0];
    let graph = ground.graph(&[start]).unwrap();
    let from = graph.nearest(start).unwrap();
    let to = graph.nearest(Vec3::new(300.0, 0.0, 24.0)).unwrap();
    assert!(graph.point(to).unwrap().x() > 112.0);
    let shut = graph.shut(|_| Some(STILL), |_| 1, Vec3::ZERO);
    let avoid = Avoid::default().and_shut(shut);
    assert!(
        graph
            .route_avoiding(from, to, &avoid, Wading::Through)
            .is_some()
    );
}

// spec BOT-2.21: doors that touch are linked and get one trigger field, from their joined bounds:
// a route passes the named door behind them that one of them fires only while the game has the
// group's field standing
#[test]
fn linked_doors_share_one_trigger_field() {
    let wall = |x: f64| {
        vec![
            cuboid([x, -WIDE, 0.0], [x + 16.0, -32.0, HIGH]),
            cuboid([x, 32.0, 0.0], [x + 16.0, WIDE, HIGH]),
            cuboid([x, -32.0, 128.0], [x + 16.0, 32.0, HIGH]),
        ]
    };
    let leaf = |x: f64, y: [f64; 2]| vec![cuboid([x, y[0], 0.0], [x + 16.0, y[1], 128.0])];
    let map = Room {
        world: [wall(0.0), wall(96.0)].concat(),
        entities: vec![
            entity(
                "func_door",
                &[("target", "b"), ("angle", "-1")],
                leaf(0.0, [-32.0, 0.0]),
            ),
            entity("func_door", &[("angle", "-1")], leaf(0.0, [0.0, 32.0])),
            entity(
                "func_door",
                &[("targetname", "b"), ("angle", "-1")],
                leaf(96.0, [-32.0, 32.0]),
            ),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let start = ground.spawns()[0];
    let graph = ground.graph(&[start]).unwrap();
    let from = graph.nearest(start).unwrap();
    let to = graph.nearest(Vec3::new(300.0, 0.0, 24.0)).unwrap();
    assert!(graph.point(to).unwrap().x() > 112.0);
    // Only the group's field spans both leaves: 60 past each side of the pair.
    let group = |b: Bounds| usize::from(b.mins().y() < -80.0 && b.maxs().y() > 80.0);
    let routed = |stands: &dyn Fn(Bounds) -> usize| {
        let shut = graph.shut(|_| Some(STILL), stands, Vec3::ZERO);
        let avoid = Avoid::default().and_shut(shut);
        graph
            .route_avoiding(from, to, &avoid, Wading::Through)
            .is_some()
    };
    assert!(routed(&group));
    assert!(!routed(&|_| 0));
}

// spec BOT-2.21: a door past the doors a check tells apart is judged open, so a route goes through
// it as the check does, and does not keep out of it for good
#[test]
fn a_door_past_the_most_doors_is_walked_through() {
    let (world, door) = walled(&[("targetname", "gate")]);
    let mut entities = Vec::new();
    let mut x = -400.0;
    for n in 0..MOST_DOORS {
        let name = format!("filler{n}");
        entities.push(entity(
            "func_door",
            &[("targetname", &name)],
            vec![cuboid([x, 100.0, 100.0], [x + 2.0, 102.0, 110.0])],
        ));
        x += 4.0;
    }
    entities.push(door);
    let map = Room {
        world,
        entities,
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let start = ground.spawns()[0];
    let graph = ground.graph(&[start]).unwrap();
    let from = graph.nearest(start).unwrap();
    let to = graph.nearest(Vec3::new(200.0, 0.0, 24.0)).unwrap();
    assert!(graph.point(to).unwrap().x() > 16.0);
    let shut = graph.shut(|_| Some(STILL), |_| 1, Vec3::ZERO);
    let avoid = Avoid::default().and_shut(shut);
    assert!(
        graph
            .route_avoiding(from, to, &avoid, Wading::Through)
            .is_some()
    );
}

// spec BOT-2.20: a leap's legs end where a teleporter sends the player on, so a slip at the far
// end adds none; a slip where the player comes down itself goes a pace across, then falls
#[test]
fn a_slip_past_a_teleporter_adds_no_leg() {
    let rise = 1.2;
    let shear = Affine::shear(DVec3::splat(0.0), Axis::Z, Axis::X, rise).unwrap();
    let slope = cuboid([0.0, -WIDE, -HIGH], [128.0, WIDE, 0.0]);
    let map = Room {
        floor: vec![
            cuboid([-LONG, -WIDE, -HIGH], [0.0, WIDE, 0.0]),
            slope.transformed(&shear, TextureLock::Locked).unwrap(),
            cuboid([128.0, -WIDE, -HIGH], [LONG, WIDE, 128.0 * rise]),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let on_slope = ground.rest(Held::default(), Vec3::new(64.0, 0.0, 200.0));
    let entry = Vec3::new(-300.0, 0.0, FEET);
    let leapt = Vec3::new(-400.0, 0.0, FEET);
    let landing = |way: Way, end: Vec3| Landing {
        at: on_slope,
        way,
        crossed: Crossing::default(),
        path: vec![leapt, end],
    };
    let sent = ground
        .stands(Held::default(), landing(Way::Sent(entry), entry))
        .unwrap();
    assert_ne!(sent.at, on_slope);
    assert_eq!(sent.path, [leapt, entry]);
    let fell = ground
        .stands(Held::default(), landing(Way::Leapt, on_slope))
        .unwrap();
    assert!(fell.path.len() > 2);
    assert_eq!(fell.path[..2], [leapt, on_slope]);
    assert_eq!(fell.path.last(), Some(&fell.at));
}

// spec BOT-2.21: a walker comes within FIRED_ACROSS of a place where its route sets a trigger off,
// so a route counts a trigger off its way as touched only where every point so near touches it,
// or a walk-up so near comes within the touch gap: one 32 deep against the room's side is
// fetched, and one 1 deep is not
#[test]
fn a_trigger_is_counted_where_a_walker_surely_touches_it() {
    let routed = |depth: f64| {
        let (world, door) = walled(&[("targetname", "gate")]);
        let trigger = entity(
            "trigger_multiple",
            &[("target", "gate")],
            vec![cuboid([-128.0, 112.0 - depth, 0.0], [-96.0, 112.0, HIGH])],
        );
        let map = Room {
            world,
            entities: vec![door, trigger],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let start = ground.spawns()[0];
        let graph = ground.graph(&[start]).unwrap();
        let from = graph.nearest(start).unwrap();
        let to = graph.nearest(Vec3::new(200.0, 0.0, 24.0)).unwrap();
        let shut = graph.shut(|_| Some(STILL), |_| 1, Vec3::ZERO);
        let avoid = Avoid::default().and_shut(shut);
        graph
            .route_avoiding(from, to, &avoid, Wading::Through)
            .is_some()
    };
    assert!(routed(32.0), "32 deep");
    assert!(!routed(1.0), "1 deep");
}

// spec BOT-2.21: a running game knows a trigger only by its box, so a trigger that shares its box
// with another of the map stands only while both do: with one of the two gone, the door it opens
// is passed by no route
#[test]
fn a_trigger_that_shares_its_box_stands_only_with_its_twin() {
    let (world, door) = walled(&[("targetname", "gate")]);
    let brush = || vec![cuboid([-112.0, -WIDE, 0.0], [-96.0, WIDE, HIGH])];
    let map = Room {
        world,
        entities: vec![
            door,
            entity("trigger_once", &[("target", "gate")], brush()),
            entity("trigger_multiple", &[("message", "hello")], brush()),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let start = ground.spawns()[0];
    let graph = ground.graph(&[start]).unwrap();
    let from = graph.nearest(start).unwrap();
    let to = graph.nearest(Vec3::new(200.0, 0.0, 24.0)).unwrap();
    let routed = |standing: usize| {
        let shut = graph.shut(|_| Some(STILL), |_| standing, Vec3::ZERO);
        let avoid = Avoid::default().and_shut(shut);
        graph
            .route_avoiding(from, to, &avoid, Wading::Through)
            .is_some()
    };
    assert!(routed(2), "both stand");
    assert!(!routed(1), "one is gone");
}

// spec BOT-2.21: a route passes a door that only a trigger opens once it passes the trigger, and
// only while the trigger still stands: one that has fired and is gone, or waits, opens nothing
#[test]
fn a_spent_trigger_opens_no_door_on_the_way() {
    assert!(routed_past_gate(BspFormat::Quake, &[], true));
    assert!(!routed_past_gate(BspFormat::Quake, &[], false));
}

// spec BOT-2.21: a Hexen II trigger that needs a puzzle piece counts for a route as opening the door
// it opens at once: a route cannot tell what the walker holds
#[test]
fn a_trigger_that_needs_a_piece_opens_its_door_for_a_route() {
    let needs = [("puzzle_piece_1", "soul")];
    assert!(routed_past_fired_gate(BspFormat::Hexen2, &[], &needs, true));
    assert!(!routed_past_fired_gate(
        BspFormat::Hexen2,
        &[],
        &needs,
        false
    ));
}

// spec BOT-2.21: a door entered twice, its second entry standing nearer a trigger that opens it,
// is opened by that trigger: each entry adds the places near it to the door's triggers
#[test]
fn a_door_entered_twice_counts_the_triggers_near_each() {
    let (world, door) = walled(&[("targetname", "gate")]);
    let trigger = entity(
        "trigger_multiple",
        &[("target", "gate")],
        vec![cuboid([-200.0, -WIDE, 0.0], [-184.0, WIDE, HIGH])],
    );
    let map = Room {
        world,
        entities: vec![door, trigger],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let mut ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let start = ground.spawns()[0];
    let routed = |ground: &Ground<'_>| {
        let graph = ground.graph(&[start]).unwrap();
        let from = graph.nearest(start).unwrap();
        let to = graph.nearest(Vec3::new(200.0, 0.0, 24.0)).unwrap();
        let shut = graph.shut(|_| Some(STILL), |_| 1, Vec3::ZERO);
        let avoid = Avoid::default().and_shut(shut);
        graph
            .route_avoiding(from, to, &avoid, Wading::Through)
            .is_some()
    };
    assert!(!routed(&ground), "too far from the door");
    let gate = *ground
        .doors
        .iter()
        .find(|door| door.through == Through::Shut)
        .unwrap();
    ground.doors.push(Door {
        from: Vec3::new(-80.0, 0.0, 0.0),
        ..gate
    });
    assert!(routed(&ground), "near its second entry");
}

// spec BOT-2.20: a move passes the triggers its crossings passed, each by its firing, and no other,
// though one lies between them
#[test]
fn a_crossing_passes_only_its_own_triggers() {
    let one = |n: usize, door: usize| Crossing {
        opens: Held::door(door),
        triggers: vec![n],
    };
    let both = one(3, 1).with(&one(1, 2));
    assert_eq!(both.triggers, vec![1, 3]);
    assert_eq!(both.opens, Held::door(1).with(Held::door(2)));
    assert!(both.passes(1) && both.passes(3));
    assert!(!both.passes(2), "between them");
    assert!(!Crossing::default().passes(0));
}

// spec BOT-2.21: a door clears the way while it moves away from where it is drawn, from there or
// from on its way, measured from its origin there; not while it moves back there, nor while it
// stands, with a move due or not
#[test]
fn a_door_clears_the_way_only_moving_away_from_where_it_is_drawn() {
    let up = Vec3::new(0.0, 0.0, 100.0);
    let mover = |origin: Vec3, velocity: Vec3, nextthink: f32| Mover {
        origin,
        nextthink,
        velocity,
    };
    let clears = |origin: [f32; 3], velocity: Vec3, rest: Vec3| {
        mover(Vec3::from(origin), velocity, 1.0).clears(rest)
    };
    let rest = Vec3::ZERO;
    assert!(clears([0.0, 0.0, 0.0], up, rest), "from where it is drawn");
    assert!(clears([0.0, 0.0, 40.0], up, rest), "on its way");
    assert!(!clears([0.0, 0.0, 40.0], -up, rest), "coming back");
    assert!(
        !clears([-16.0, 0.0, 0.0], Vec3::ZERO, rest),
        "between moves"
    );
    assert!(!STILL.clears(rest), "standing");
    let rest = Vec3::new(512.0, 0.0, 0.0);
    let west = Vec3::new(-100.0, 0.0, 0.0);
    assert!(clears([480.0, 0.0, 0.0], west, rest), "from its own origin");
    assert!(!clears([480.0, 0.0, 0.0], -west, rest), "back to it");
}

// spec BOT-2.21: a door stands where its origin key puts its brush model: one built away from
// the doorway and moved into it by its origin key is kept out of there while it stands closed, and
// one left away from it is not
#[test]
fn a_door_stands_where_its_origin_puts_it() {
    let (world, _) = walled(&[]);
    let away = cuboid([0.0, 968.0, 0.0], [16.0, 1032.0, 128.0]);
    let moved = |origin: [f32; 3]| {
        let at = origin.map(|c| c.to_string()).join(" ");
        let pairs = [
            ("targetname", "gate"),
            ("angle", "-1"),
            ("origin", at.as_str()),
        ];
        let trigger = entity(
            "trigger_multiple",
            &[("target", "gate")],
            vec![cuboid([-112.0, -WIDE, 0.0], [-96.0, WIDE, HIGH])],
        );
        let map = Room {
            world: world.clone(),
            entities: vec![entity("func_door", &pairs, vec![away.clone()]), trigger],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let start = ground.spawns()[0];
        let graph = ground.graph(&[start]).unwrap();
        let from = graph.nearest(start).unwrap();
        let to = graph.nearest(Vec3::new(200.0, 0.0, 24.0)).unwrap();
        let now = Mover {
            origin: Vec3::from(origin),
            ..STILL
        };
        let shut = graph.shut(|_| Some(now), |_| 0, Vec3::ZERO);
        let avoid = Avoid::default().and_shut(shut);
        graph
            .route_avoiding(from, to, &avoid, Wading::Through)
            .is_some()
    };
    assert!(!moved([0.0, -1000.0, 0.0]), "in the doorway");
    assert!(moved([0.0, 0.0, 0.0]), "away from it");
}

// spec BOT-2.21: a move into a door counts the triggers it touches itself, so a door with its
// trigger over it is walked through wherever the wall stands against the places
#[test]
fn a_trigger_over_its_door_opens_it() {
    let through = |dx: f64| {
        let wall = vec![
            cuboid([dx, -WIDE, 0.0], [dx + 16.0, -32.0, HIGH]),
            cuboid([dx, 32.0, 0.0], [dx + 16.0, WIDE, HIGH]),
            cuboid([dx, -32.0, 128.0], [dx + 16.0, 32.0, HIGH]),
        ];
        let door = cuboid([dx, -32.0, 0.0], [dx + 16.0, 32.0, 128.0]);
        let map = Room {
            world: wall,
            entities: vec![
                entity(
                    "func_door",
                    &[("targetname", "gate"), ("angle", "-1")],
                    vec![door.clone()],
                ),
                entity("trigger_multiple", &[("target", "gate")], vec![door]),
            ],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let start = ground.spawns()[0];
        let graph = ground.graph(&[start]).unwrap();
        let from = graph.nearest(start).unwrap();
        let to = graph.nearest(Vec3::new(200.0, 0.0, 24.0)).unwrap();
        let shut = graph.shut(|_| Some(STILL), |_| 1, Vec3::ZERO);
        let avoid = Avoid::default().and_shut(shut);
        let past = graph.point(to).is_some_and(|at| at.x() > 100.0);
        past && graph
            .route_avoiding(from, to, &avoid, Wading::Through)
            .is_some()
    };
    for dx in [0.0, 1.0, 4.0, 8.0, 12.0, 15.0] {
        assert!(through(dx), "the wall at {dx}");
    }
}

// spec BOT-2.21: a walker does not walk up to a trigger through a closed door: one just behind a
// thin door, a pace from the place before it, which only it opens, leaves the far side out of
// reach from the near side
#[test]
fn a_trigger_behind_its_door_is_not_walked_up_to() {
    let (world, _) = walled(&[]);
    let map = Room {
        world,
        entities: vec![
            entity(
                "func_door",
                &[("targetname", "gate"), ("angle", "-1")],
                vec![cuboid([4.0, -32.0, 0.0], [12.0, 32.0, 128.0])],
            ),
            entity(
                "trigger_multiple",
                &[("target", "gate")],
                vec![cuboid([12.0, -32.0, 0.0], [20.0, 32.0, 128.0])],
            ),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let graph = ground.graph(&[ground.spawns()[0]]).unwrap();
    let to = graph.nearest(Vec3::new(200.0, 0.0, 24.0)).unwrap();
    assert!(graph.point(to).is_some_and(|at| at.x() < 0.0));
}

// spec BOT-2.21: a walk up to a trigger stops at what is solid in the player's own state: a trigger
// just behind a door is walked up to once the door is open, and not while it is shut
#[test]
fn a_walk_up_to_a_trigger_reads_the_state_it_is_in() {
    let (world, _) = walled(&[]);
    let map = Room {
        world,
        entities: vec![
            entity(
                "func_door",
                &[("targetname", "gate"), ("angle", "-1")],
                vec![cuboid([4.0, -32.0, 0.0], [12.0, 32.0, 128.0])],
            ),
            entity(
                "trigger_multiple",
                &[("target", "gate")],
                vec![cuboid([12.0, -32.0, 0.0], [20.0, 32.0, 128.0])],
            ),
        ],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let opened = ground.doors.iter().find_map(|door| door.opener).unwrap();
    let trigger = ground
        .firings
        .iter()
        .find_map(|firing| match firing.at {
            Where::Inside(volume) => Some(volume),
            _ => None,
        })
        .unwrap();
    let at = Vec3::new(-16.0, 0.0, 24.0);
    assert_eq!(ground.approach(Held::default(), trigger, at), None);
    assert_eq!(ground.approach(opened, trigger, at), Some(Approach::WalkUp));
}

// spec BOT-2.21: a plat stands where its origin key puts its brush model: one built above the room
// and moved down by its origin key bridges the pit, and one left above it does not
#[test]
fn a_plat_stands_where_its_origin_puts_it() {
    let bridges = |origin: &str| {
        let bottom = -HIGH;
        let floor = vec![
            cuboid([-LONG, -WIDE, bottom], [-64.0, WIDE, 0.0]),
            cuboid([64.0, -WIDE, bottom], [LONG, WIDE, 0.0]),
            cuboid([-64.0, -WIDE, bottom], [64.0, WIDE, -200.0]),
        ];
        let plat = entity(
            "func_plat",
            &[
                ("targetname", "lift"),
                ("height", "190"),
                ("origin", origin),
            ],
            vec![cuboid([-64.0, -WIDE, 992.0], [64.0, WIDE, 1000.0])],
        );
        let map = Room {
            floor,
            entities: vec![plat],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let start = ground.spawns()[0];
        let graph = ground.graph(&[start]).unwrap();
        let over = Vec3::new(0.0, 0.0, 24.0);
        let place = graph.nearest(over).unwrap();
        graph
            .point(place)
            .is_some_and(|at| (at - over).length() < 16.0)
    };
    assert!(bridges("0 0 -1000"), "moved onto the pit");
    assert!(!bridges("0 0 0"), "left above the room");
}

// spec BOT-2.21: a door that bears a player (BOT-2.7) is placed by its origin key, so the places on
// it are not kept out of while the game has it at that origin; elsewhere they are
#[test]
fn a_door_bears_where_its_origin_puts_it() {
    let bottom = -HIGH;
    let floor = vec![
        cuboid([-LONG, -WIDE, bottom], [-64.0, WIDE, 0.0]),
        cuboid([64.0, -WIDE, bottom], [LONG, WIDE, 0.0]),
        cuboid([-64.0, -WIDE, bottom], [64.0, WIDE, -200.0]),
    ];
    let door = entity(
        "func_door",
        &[
            ("angle", "-2"),
            ("targetname", "bridge"),
            ("wait", "-1"),
            ("origin", "0 0 -1000"),
        ],
        vec![cuboid([-64.0, -WIDE, 992.0], [64.0, WIDE, 1000.0])],
    );
    let trigger = entity(
        "trigger_multiple",
        &[("target", "bridge")],
        vec![cuboid([-400.0, -WIDE, 0.0], [-384.0, WIDE, HIGH])],
    );
    let map = Room {
        floor,
        entities: vec![door, trigger],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let start = ground.spawns()[0];
    let graph = ground.graph(&[start]).unwrap();
    let from = graph.nearest(start).unwrap();
    let over = Vec3::new(0.0, 0.0, 24.0);
    let on = graph.nearest(over).unwrap();
    assert!(
        graph
            .point(on)
            .is_some_and(|at| (at - over).length() < 16.0)
    );
    let borne = |origin: Vec3| {
        let avoid = graph.away(|_| Some(Mover { origin, ..STILL }));
        graph
            .route_avoiding(from, on, &avoid, Wading::Through)
            .is_some()
    };
    assert!(borne(Vec3::new(0.0, 0.0, -1000.0)), "at its origin key");
    assert!(!borne(Vec3::ZERO), "at origin 0");
}

// No spec statement: doors are linked as `LinkDoors` compares their boxes (`EntitiesTouching`), in
// their models' own coordinates: a door that touches another only once its origin key moves it is
// not linked to it, so it opens to a touch while the other waits for its trigger
#[test]
fn doors_link_by_their_models_boxes() {
    let wall = vec![
        cuboid([0.0, -WIDE, 0.0], [16.0, -64.0, HIGH]),
        cuboid([0.0, 64.0, 0.0], [16.0, WIDE, HIGH]),
        cuboid([0.0, -64.0, 128.0], [16.0, 64.0, HIGH]),
    ];
    let linked = |origin: &str, built: f64| {
        let fired = entity(
            "func_door",
            &[("targetname", "gate"), ("angle", "-1")],
            vec![cuboid([0.0, -64.0, 0.0], [16.0, 0.0, 128.0])],
        );
        let touched = entity(
            "func_door",
            &[("angle", "-1"), ("origin", origin)],
            vec![cuboid([0.0, built, 0.0], [16.0, built + 64.0, 128.0])],
        );
        let trigger = entity(
            "trigger_multiple",
            &[("target", "gate")],
            vec![cuboid([-112.0, -WIDE, 0.0], [-96.0, WIDE, HIGH])],
        );
        let map = Room {
            world: wall.clone(),
            entities: vec![fired, touched, trigger],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let start = ground.spawns()[0];
        let graph = ground.graph(&[start]).unwrap();
        let from = graph.nearest(start).unwrap();
        let to = graph.nearest(Vec3::new(200.0, 0.0, 24.0)).unwrap();
        // The game has the touched door at its origin key, in the doorway's right half.
        let touched = |model: usize| {
            Volume::of_model(&bsp, model).is_some_and(|volume| volume.bounds.mins().y() > -32.0)
        };
        let at = |linked: Linked| Mover {
            origin: match linked {
                Linked::Model(model) if touched(model) => Vec3::new(0.0, -built as f32, 0.0),
                Linked::Model(_) | Linked::Box(_) => Vec3::ZERO,
            },
            ..STILL
        };
        let shut = graph.shut(|linked| Some(at(linked)), |_| 0, Vec3::ZERO);
        let avoid = Avoid::default().and_shut(shut);
        graph
            .route_avoiding(from, to, &avoid, Wading::Through)
            .is_none()
    };
    assert!(!linked("0 -1000 0", 1000.0), "moved beside it");
    assert!(linked("0 0 0", 0.0), "built beside it");
}

// spec BOT-2.21: a plat's trigger is spawned at origin 0 from its model's own bounds
// (`plat_spawn_inside_trigger`), so a plat moved by its origin key leaves its trigger where its
// model's coordinates put it
#[test]
fn a_plats_trigger_stays_at_its_models_coordinates() {
    let plat = entity(
        "func_plat",
        &[("height", "190"), ("origin", "-1000 0 0")],
        vec![cuboid([936.0, -WIDE, -8.0], [1064.0, WIDE, 0.0])],
    );
    let map = Room {
        entities: vec![plat],
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let trigger = ground.lifts.iter().find_map(|lift| lift.trigger).unwrap();
    assert!(
        trigger.touched_near(Vec3::new(1000.0, 0.0, 24.0)),
        "its model's place"
    );
    assert!(
        !trigger.touched_near(Vec3::new(0.0, 0.0, 24.0)),
        "where the plat is"
    );
}

// spec BOT-2.21: a Hexen II door that turns on its hinges stands where it is drawn, open or shut,
// so a route is not kept out of it
#[test]
fn a_door_that_turns_is_not_kept_out_of() {
    let turns = [("v_angle", "0 90 0")];
    assert!(routed_past_gate(BspFormat::Hexen2, &turns, false));
    assert!(!routed_past_gate(BspFormat::Hexen2, &[], false));
    assert!(routed_past_gate(BspFormat::Hexen2, &[], true));
}

// spec BOT-2.20: a train comes to its stops after the one it is at in the order its corners
// target each other, from its last to the corner that one targets, each once; one that waits to
// be fired comes to none
#[test]
fn a_train_rides_its_corners_in_their_order() {
    let train = Train {
        model: 1,
        volume: Volume {
            bounds: Bounds::new(Vec3::ZERO, Vec3::splat(64.0)),
        },
        stops: vec![
            Vec3::ZERO,
            Vec3::splat(100.0),
            Vec3::splat(200.0),
            Vec3::splat(300.0),
        ],
        after: After::Back(0),
        opener: Some(Held::door(2)),
    };
    let fired = Held::door(2);
    assert_eq!(train.ahead(0, fired), [1, 2, 3]);
    assert_eq!(train.ahead(2, fired), [3, 0, 1]);
    assert_eq!(train.ahead(0, Held::default()), Vec::<usize>::new());
    // Its last corner targets its second, so it never comes back to its first.
    let looped = Train {
        after: After::Back(1),
        ..train
    };
    assert_eq!(looped.ahead(3, fired), [1, 2]);
    assert_eq!(looped.ahead(1, fired), [2, 3]);
    assert_eq!(looped.ahead(0, fired), [1, 2, 3]);
    // Its corners end, or are more than the check follows: it goes on from none of its last.
    let ends = Train {
        after: After::Ends,
        ..looped
    };
    assert_eq!(ends.ahead(3, fired), Vec::<usize>::new());
    assert_eq!(ends.ahead(1, fired), [2, 3]);
}

// spec BOT-2.20: a train whose last corner targets one partway along goes back to that one
#[test]
fn a_train_loops_back_to_the_corner_its_last_targets() {
    let corner = |name: &str, next: &str, origin: &str| {
        let pairs = [("targetname", name), ("target", next), ("origin", origin)];
        entity("path_corner", &pairs, Vec::new())
    };
    let deck = cuboid([-32.0, -32.0, 0.0], [32.0, 32.0, 16.0]);
    let map = Room {
        world: Vec::new(),
        floor: Vec::new(),
        entities: vec![
            entity("func_train", &[("target", "a")], vec![deck]),
            corner("a", "b", "-32 -32 0"),
            corner("b", "c", "64 -32 0"),
            corner("c", "b", "160 -32 0"),
        ],
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let train = &ground.trains[0];
    assert_eq!(train.stops.len(), 3);
    assert_eq!(train.after, After::Back(1));
    assert_eq!(train.ahead(2, Held::default()), [1]);
}

// spec BOT-2.20: a train's corners are known by name, so one at another's point is a stop of its
// own, and a chain through it comes back to the first corner
#[test]
fn a_trains_corners_are_known_by_name() {
    let corner = |name: &str, next: &str, origin: &str| {
        let pairs = [("targetname", name), ("target", next), ("origin", origin)];
        entity("path_corner", &pairs, Vec::new())
    };
    let deck = cuboid([-32.0, -32.0, 0.0], [32.0, 32.0, 16.0]);
    let map = Room {
        world: Vec::new(),
        floor: Vec::new(),
        entities: vec![
            entity("func_train", &[("target", "a")], vec![deck]),
            corner("a", "b", "-32 -32 0"),
            corner("b", "c", "64 -32 0"),
            corner("c", "b2", "160 -32 0"),
            corner("b2", "a", "64 -32 0"),
        ],
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let train = &ground.trains[0];
    assert_eq!(train.stops.len(), 4);
    assert_eq!(train.after, After::Back(0));
    assert_eq!(train.ahead(2, Held::default()), [3, 0, 1]);
}

// spec BOT-2.20: a train stopped where two of its corners stand may be at either, so a ride from
// there passes only what the ride from each passes: a trigger on the leg out of one counts for the
// stop that leg leads to, which both rides cross it to come to, and not for a stop the other's
// ride comes to first
#[test]
fn a_ride_from_corners_at_one_point_passes_what_each_passes() {
    let corner = |name: &str, next: &str, origin: &str| {
        let pairs = [("targetname", name), ("target", next), ("origin", origin)];
        entity("path_corner", &pairs, Vec::new())
    };
    let deck = cuboid([-32.0, -32.0, 0.0], [32.0, 32.0, 16.0]);
    let map = Room {
        world: Vec::new(),
        floor: Vec::new(),
        entities: vec![
            entity("func_train", &[("target", "a")], vec![deck]),
            corner("a", "b", "-32 -32 0"),
            corner("b", "c", "128 -32 0"),
            corner("c", "b2", "288 -32 0"),
            corner("b2", "a", "128 -32 0"),
            entity(
                "func_door",
                &[("targetname", "g"), ("angle", "-1")],
                vec![cuboid([0.0, 400.0, 0.0], [16.0, 464.0, 128.0])],
            ),
            entity(
                "trigger_multiple",
                &[("target", "g")],
                vec![cuboid([248.0, -WIDE, 0.0], [264.0, WIDE, 128.0])],
            ),
        ],
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let train = &ground.trains[0];
    let (mins, maxs) = (train.volume.bounds.mins(), train.volume.bounds.maxs());
    let over = |stop: usize| {
        let by = train.stops[stop];
        Vec3::new(
            (mins.x() + maxs.x()) / 2.0 + by.x(),
            (mins.y() + maxs.y()) / 2.0 + by.y(),
            maxs.z() + by.z() + FEET,
        )
    };
    let rides = ground.on_trains(Held::default(), over(1));
    let opens_at = |stop: usize| {
        let to = over(stop);
        let landed: Vec<&super::Landing> = rides
            .iter()
            .filter(|landing| (landing.at - to).with_z(0.0).length() < PACE)
            .collect();
        assert!(!landed.is_empty(), "a ride to stop {stop}: {rides:?}");
        landed
            .iter()
            .all(|landing| landing.crossed.opens != Held::default())
    };
    assert!(opens_at(2), "both rides cross the trigger to come to c");
    assert!(!opens_at(0), "the ride from b2 comes to a first");
}

// spec BOT-2.20: a ride from corners at one point that only one of them makes is still made, and
// passes no trigger the route can count on: from b, where the path ends at b2, the train still
// goes on to c
#[test]
fn a_ride_only_one_corner_makes_is_still_made() {
    let corner = |pairs: &[(&str, &str)]| entity("path_corner", pairs, Vec::new());
    let deck = cuboid([-32.0, -32.0, 0.0], [32.0, 32.0, 16.0]);
    let map = Room {
        world: Vec::new(),
        floor: Vec::new(),
        entities: vec![
            entity("func_train", &[("target", "a")], vec![deck]),
            corner(&[
                ("targetname", "a"),
                ("target", "b"),
                ("origin", "-32 -32 0"),
            ]),
            corner(&[
                ("targetname", "b"),
                ("target", "c"),
                ("origin", "128 -32 0"),
            ]),
            corner(&[
                ("targetname", "c"),
                ("target", "b2"),
                ("origin", "288 -32 0"),
            ]),
            corner(&[("targetname", "b2"), ("origin", "128 -32 0")]),
            entity(
                "func_door",
                &[("targetname", "g"), ("angle", "-1")],
                vec![cuboid([0.0, 400.0, 0.0], [16.0, 464.0, 128.0])],
            ),
            entity(
                "trigger_multiple",
                &[("target", "g")],
                vec![cuboid([248.0, -WIDE, 0.0], [264.0, WIDE, 128.0])],
            ),
        ],
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let train = &ground.trains[0];
    let (mins, maxs) = (train.volume.bounds.mins(), train.volume.bounds.maxs());
    let over = |stop: usize| {
        let by = train.stops[stop];
        Vec3::new(
            (mins.x() + maxs.x()) / 2.0 + by.x(),
            (mins.y() + maxs.y()) / 2.0 + by.y(),
            maxs.z() + by.z() + FEET,
        )
    };
    let rides = ground.on_trains(Held::default(), over(1));
    let to = over(2);
    let landed: Vec<&super::Landing> = rides
        .iter()
        .filter(|landing| (landing.at - to).with_z(0.0).length() < PACE)
        .collect();
    assert!(!landed.is_empty(), "a ride to c: {rides:?}");
    assert!(
        landed
            .iter()
            .all(|landing| landing.crossed.opens == Held::default())
    );
}

// spec BOT-2.21: a running game finds a trigger within TRIGGER_SLACK of its box, so a trigger whose
// box is that near another's stands in for it as a twin; one farther off does not
#[test]
fn a_trigger_within_the_games_slack_is_a_twin() {
    let twins = |off: f64| {
        let map = Room {
            entities: vec![
                entity(
                    "trigger_once",
                    &[("target", "gate")],
                    vec![cuboid([-112.0, -64.0, 0.0], [-96.0, 64.0, 64.0])],
                ),
                entity(
                    "trigger_multiple",
                    &[("message", "hello")],
                    vec![cuboid([-112.0 - off, -64.0, 0.0], [-96.0, 64.0, 64.0])],
                ),
            ],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        // The room's exit is a trigger too: the trigger_once is the one whose box ends at -96.
        let once = ground
            .trigger_boxes
            .iter()
            .find(|b| (b.maxs().x() + 96.0).abs() < 2.0 && b.mins().x() > -114.0)
            .unwrap();
        ground.twins(*once)
    };
    assert_eq!(twins(0.0), 2);
    assert_eq!(twins(2.0), 2, "2 units off");
    assert_eq!(twins(16.0), 1, "16 units off");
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
        after: After::Back(0),
        opener: Some(fired),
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

// spec BOT-2.20: a train carries the player along the line between its corners, through a trigger
// hung over the pit it crosses, which opens the door on the far side; with the trigger beside that
// line the bots' graph has no way through the door
#[test]
fn a_train_ride_fires_the_triggers_on_its_way() {
    let route = |trigger_y: f64| {
        // A ledge a step down on each side of a pit 400 wide, too wide to leap, where the train
        // stops and is boarded, and the door's wall past the far one.
        let bottom = -HIGH;
        let floor = vec![
            cuboid([-LONG, -WIDE, bottom], [-328.0, WIDE, 0.0]),
            cuboid([-328.0, -WIDE, bottom], [-200.0, WIDE, -16.0]),
            cuboid([-200.0, -WIDE, bottom], [200.0, WIDE, -200.0]),
            cuboid([200.0, -WIDE, bottom], [328.0, WIDE, -16.0]),
            cuboid([328.0, -WIDE, bottom], [LONG, WIDE, 0.0]),
        ];
        let wall = vec![
            cuboid([360.0, -WIDE, 0.0], [376.0, -32.0, HIGH]),
            cuboid([360.0, 32.0, 0.0], [376.0, WIDE, HIGH]),
            cuboid([360.0, -32.0, 128.0], [376.0, 32.0, HIGH]),
        ];
        let corner = |name: &str, next: &str, origin: &str| {
            let pairs = [("targetname", name), ("target", next), ("origin", origin)];
            entity("path_corner", &pairs, Vec::new())
        };
        let deck = cuboid([-64.0, -64.0, -16.0], [64.0, 64.0, 0.0]);
        let gate = cuboid([360.0, -32.0, 0.0], [376.0, 32.0, 128.0]);
        let trigger = cuboid([-20.0, trigger_y, 8.0], [20.0, trigger_y + 16.0, 40.0]);
        let map = Room {
            world: wall,
            floor,
            entities: vec![
                entity("func_train", &[("target", "west")], vec![deck]),
                corner("west", "east", "-328 -64 -16"),
                corner("east", "west", "200 -64 -16"),
                entity(
                    "func_door",
                    &[("targetname", "gate"), ("angle", "-1")],
                    vec![gate],
                ),
                entity("trigger_multiple", &[("target", "gate")], vec![trigger]),
            ],
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let start = ground.spawns()[0];
        let beyond = ground.path(start, Vec3::new(400.0, 0.0, 24.0));
        beyond.and_then(|route| route.points().last().copied())
    };
    let past_the_door = |end: Option<Vec3>| end.is_some_and(|end| end.x() > 376.0);
    assert!(past_the_door(route(-8.0)), "over the train's way");
    assert!(!past_the_door(route(96.0)), "beside it");
}

// spec BOT-2.21: a ride goes into a shut door only where the train's corners take it: a train that
// rises over a door standing in the pit and comes down past it carries the player across, though
// the straight line from where it is boarded to where it is left goes through the door
#[test]
fn a_ride_meets_a_shut_door_only_on_its_own_way() {
    let route = |door_top: f64| {
        let bottom = -HIGH;
        let floor = vec![
            cuboid([-LONG, -WIDE, bottom], [-328.0, WIDE, 0.0]),
            cuboid([-328.0, -WIDE, bottom], [-200.0, WIDE, -16.0]),
            cuboid([-200.0, -WIDE, bottom], [200.0, WIDE, -200.0]),
            cuboid([200.0, -WIDE, bottom], [328.0, WIDE, -16.0]),
            cuboid([328.0, -WIDE, bottom], [LONG, WIDE, 0.0]),
        ];
        // A low roof over where the train is up, so no player gets off it there.
        let world = vec![
            cuboid([-340.0, -WIDE, 200.0], [-188.0, WIDE, HIGH]),
            cuboid([188.0, -WIDE, 200.0], [340.0, WIDE, HIGH]),
        ];
        let corner = |name: &str, next: &str, origin: &str| {
            let pairs = [("targetname", name), ("target", next), ("origin", origin)];
            entity("path_corner", &pairs, Vec::new())
        };
        let deck = cuboid([-64.0, -64.0, -16.0], [64.0, 64.0, 0.0]);
        let door = cuboid([-8.0, -WIDE, -200.0], [8.0, WIDE, door_top]);
        let map = Room {
            world,
            floor,
            entities: vec![
                entity("func_train", &[("target", "west")], vec![deck]),
                corner("west", "up", "-328 -64 -16"),
                corner("up", "over", "-328 -64 150"),
                corner("over", "east", "200 -64 150"),
                corner("east", "west", "200 -64 -16"),
                entity(
                    "func_door",
                    &[("targetname", "never"), ("angle", "-1")],
                    vec![door],
                ),
            ],
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let start = ground.spawns()[0];
        let graph = ground.graph(&[start]).unwrap();
        let from = graph.nearest(start).unwrap();
        let to = graph.nearest(Vec3::new(400.0, 0.0, 24.0)).unwrap();
        assert!(graph.point(to).unwrap().x() > 328.0);
        let shut = graph.shut(|_| Some(STILL), |_| 1, Vec3::ZERO);
        let avoid = Avoid::default().and_shut(shut);
        graph
            .route_avoiding(from, to, &avoid, Wading::Through)
            .is_some()
    };
    assert!(route(100.0), "the ride goes over the door");
    assert!(!route(180.0), "the ride goes through the door");
}

// spec BOT-2.20: a leap fires a trigger its arc passes through, hung over the middle of the gap it
// clears above standing height, which opens the door on the far side; one hung above the arc does
// not
#[test]
fn a_leap_fires_the_triggers_on_its_arc() {
    let route = |trigger_z: f64| {
        let bottom = -HIGH;
        let floor = vec![
            cuboid([-LONG, -WIDE, bottom], [-64.0, WIDE, 0.0]),
            cuboid([-64.0, -WIDE, bottom], [64.0, WIDE, -200.0]),
            cuboid([64.0, -WIDE, bottom], [LONG, WIDE, 0.0]),
        ];
        let wall = vec![
            cuboid([200.0, -WIDE, 0.0], [216.0, -32.0, HIGH]),
            cuboid([200.0, 32.0, 0.0], [216.0, WIDE, HIGH]),
            cuboid([200.0, -32.0, 128.0], [216.0, 32.0, HIGH]),
        ];
        let gate = cuboid([200.0, -32.0, 0.0], [216.0, 32.0, 128.0]);
        let trigger = cuboid([-8.0, -WIDE, trigger_z], [8.0, WIDE, trigger_z + 16.0]);
        let map = Room {
            world: wall,
            floor,
            entities: vec![
                entity(
                    "func_door",
                    &[("targetname", "gate"), ("angle", "-1")],
                    vec![gate],
                ),
                entity("trigger_once", &[("target", "gate")], vec![trigger]),
            ],
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let start = ground.spawns()[0];
        let beyond = ground.path(start, Vec3::new(300.0, 0.0, 24.0));
        beyond.and_then(|route| route.points().last().copied())
    };
    let past_the_door = |end: Option<Vec3>| end.is_some_and(|end| end.x() > 216.0);
    assert!(past_the_door(route(64.0)), "on the arc");
    assert!(!past_the_door(route(160.0)), "above it");
}

// spec BOT-2.20: a leap goes on as it rises, to the top of its jump halfway along its run: a
// trigger hung high over the place it leaves from is on no part of its arc, and one as high over
// the middle of the gap is on it
#[test]
fn a_leap_rises_as_it_goes_on() {
    let passes = |trigger_x: f64| {
        let bottom = -HIGH;
        let floor = vec![
            cuboid([-LONG, -WIDE, bottom], [-104.0, WIDE, 0.0]),
            cuboid([-104.0, -WIDE, bottom], [104.0, WIDE, -200.0]),
            cuboid([104.0, -WIDE, bottom], [LONG, WIDE, 0.0]),
        ];
        // Above a standing player's head, within a jump's reach.
        let trigger = cuboid([trigger_x, -WIDE, 86.0], [trigger_x + 16.0, WIDE, 96.0]);
        let map = Room {
            floor,
            entities: vec![entity("trigger_once", &[("target", "gate")], vec![trigger])],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let across = ground
            .leaps(Held::default(), Vec3::new(-112.0, 0.0, 24.0), [16.0, 0.0])
            .into_iter()
            .find(|landing| landing.at.x() > 80.0 && landing.at.z() > 0.0)
            .unwrap();
        !across.crossed.triggers.is_empty()
    };
    assert!(passes(-8.0), "over the middle of the gap");
    assert!(!passes(-120.0), "over where it leaves");
}

// spec BOT-2.20, BOT-2.21: a ride opens a door only by the triggers it passes. A train ride from
// the west ledge to the east one goes by a corner off the straight line between them, through the
// one trigger there, near the door. A second trigger of the door, hung out of reach, opens nothing
// by the ride:
// with only that one standing, no route passes the door
#[test]
fn a_ride_opens_a_door_only_by_the_triggers_it_passes() {
    let bottom = -HIGH;
    let floor = vec![
        cuboid([-LONG, -WIDE, bottom], [-328.0, WIDE, 0.0]),
        cuboid([-328.0, -WIDE, bottom], [-200.0, WIDE, -16.0]),
        cuboid([-200.0, -WIDE, bottom], [200.0, WIDE, -200.0]),
        cuboid([200.0, -WIDE, bottom], [328.0, WIDE, -16.0]),
        cuboid([328.0, -WIDE, bottom], [LONG, WIDE, 0.0]),
    ];
    let wall = vec![
        cuboid([360.0, -WIDE, 0.0], [376.0, -32.0, HIGH]),
        cuboid([360.0, 32.0, 0.0], [376.0, WIDE, HIGH]),
        cuboid([360.0, -32.0, 128.0], [376.0, 32.0, HIGH]),
    ];
    let corner = |name: &str, next: &str, origin: &str| {
        let pairs = [("targetname", name), ("target", next), ("origin", origin)];
        entity("path_corner", &pairs, Vec::new())
    };
    let ridden = Bounds::new(Vec3::new(206.0, 56.0, 8.0), Vec3::new(222.0, 72.0, 40.0));
    let hung = Bounds::new(
        Vec3::new(300.0, -WIDE as f32, 200.0),
        Vec3::new(340.0, WIDE as f32, 240.0),
    );
    let brush = |b: Bounds| {
        let [x0, y0, z0] = b.mins().get().map(f64::from);
        let [x1, y1, z1] = b.maxs().get().map(f64::from);
        cuboid([x0, y0, z0], [x1, y1, z1])
    };
    let map = Room {
        world: wall,
        floor,
        entities: vec![
            entity(
                "func_train",
                &[("target", "west")],
                vec![cuboid([-64.0, -64.0, -16.0], [64.0, 64.0, 0.0])],
            ),
            corner("west", "middle", "-328 -64 -16"),
            corner("middle", "east", "150 0 -16"),
            corner("east", "west", "200 -64 -16"),
            entity(
                "func_door",
                &[("targetname", "gate"), ("angle", "-1")],
                vec![cuboid([360.0, -32.0, 0.0], [376.0, 32.0, 128.0])],
            ),
            entity(
                "trigger_multiple",
                &[("target", "gate")],
                vec![brush(ridden)],
            ),
            entity("trigger_multiple", &[("target", "gate")], vec![brush(hung)]),
        ],
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let start = ground.spawns()[0];
    let graph = ground.graph(&[start]).unwrap();
    let from = graph.nearest(start).unwrap();
    let to = graph.nearest(Vec3::new(400.0, 0.0, 24.0)).unwrap();
    assert!(graph.point(to).unwrap().x() > 376.0, "past the door");
    let passed = |standing: Bounds| {
        let near = |a: Bounds| usize::from((a.mins() - standing.mins()).length() < 4.0);
        let shut = graph.shut(|_| Some(STILL), near, Vec3::ZERO);
        let avoid = Avoid::default().and_shut(shut);
        graph
            .route_avoiding(from, to, &avoid, Wading::Through)
            .is_some()
    };
    assert!(passed(ridden), "the ridden one stands");
    assert!(!passed(hung), "only the hung one stands");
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

// spec BOT-2.20: a move made several ways passes only the triggers every way of it passes, and
// none once one way passes nothing.
#[test]
fn a_move_passes_only_what_every_way_of_it_passes() {
    let crossing = |triggers: &[usize]| Crossing {
        opens: triggers
            .iter()
            .fold(Held::default(), |held, &n| held.with(Held::door(n))),
        triggers: triggers.to_vec(),
    };
    let mut crossings = Crossings::default();
    crossings.add((1, 2), &crossing(&[3, 5]));
    crossings.add((1, 2), &crossing(&[5, 7]));
    assert_eq!(crossings.get((1, 2)), Some(&crossing(&[5])));
    crossings.add((1, 2), &Crossing::default());
    assert_eq!(crossings.get((1, 2)), None);
    crossings.add((1, 2), &crossing(&[5]));
    assert_eq!(crossings.get((1, 2)), None);
    crossings.add((2, 1), &Crossing::default());
    crossings.add((2, 1), &crossing(&[3]));
    assert_eq!(crossings.get((2, 1)), None);
}

// spec BOT-2.21: a place counts a trigger it only walks up to on the moves that come up against it,
// so a trigger set into a pillar beside the way, which every move passes a few units off, opens no
// door for a route
#[test]
fn a_trigger_passed_alongside_opens_nothing() {
    let routed = |face: f64| {
        let (mut world, door) = walled(&[("targetname", "gate")]);
        world.push(cuboid([-24.0, 48.0, 0.0], [0.0, 80.0, 128.0]));
        let map = Room {
            world,
            entities: vec![
                door,
                entity(
                    "trigger_multiple",
                    &[("target", "gate")],
                    vec![cuboid([face, 56.0, 0.0], [-16.0, 72.0, 128.0])],
                ),
            ],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let start = ground.spawns()[0];
        let graph = ground.graph(&[start]).unwrap();
        let from = graph.nearest(start).unwrap();
        let to = graph.nearest(Vec3::new(200.0, 0.0, 24.0)).unwrap();
        assert!(graph.point(to).is_some_and(|at| at.x() > 100.0));
        let shut = graph.shut(|_| Some(STILL), |_| 1, Vec3::ZERO);
        let avoid = Avoid::default().and_shut(shut);
        graph
            .route_avoiding(from, to, &avoid, Wading::Through)
            .is_some()
    };
    // The trigger standing out of the pillar 8 units into the nearest place's box: touched there
    // by a walker within FIRED_ACROSS of it.
    assert!(routed(-40.0));
    // The trigger standing out of the pillar to that box's side: a walker FIRED_ACROSS short of the
    // place misses it.
    assert!(!routed(-32.0));
    // The trigger flush with the pillar, 8 units off that box: walked up to, never come up
    // against.
    assert!(!routed(-24.0));
}

// spec BOT-2.21: a route opens a door at a trigger only when the trigger opens it at once: one
// that fires the door through a `trigger_counter`, or through a relay with a `delay`, opens it for
// no route, though the check counts the door opened
#[test]
fn a_counter_or_a_delay_opens_no_door_for_a_route() {
    let routed = |class: &str, delay: Option<&str>, waits: Option<&str>| {
        let (world, door) = walled(&[("targetname", "gate")]);
        let mut trigger = vec![("target", "pass")];
        trigger.extend(waits.map(|delay| ("delay", delay)));
        let mut relay = vec![
            ("origin", "-300 0 300"),
            ("targetname", "pass"),
            ("target", "gate"),
        ];
        relay.extend(delay.map(|delay| ("delay", delay)));
        let map = Room {
            world,
            entities: vec![
                door,
                entity(class, &relay, Vec::new()),
                entity(
                    "trigger_multiple",
                    &trigger,
                    vec![cuboid([-128.0, -32.0, 0.0], [-64.0, 32.0, 128.0])],
                ),
            ],
            ..Room::default()
        }
        .map();
        let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
        let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let start = ground.spawns()[0];
        let graph = ground.graph(&[start]).unwrap();
        let from = graph.nearest(start).unwrap();
        let to = graph.nearest(Vec3::new(200.0, 0.0, 24.0)).unwrap();
        assert!(graph.point(to).is_some_and(|at| at.x() > 100.0));
        let shut = graph.shut(|_| Some(STILL), |_| 1, Vec3::ZERO);
        let avoid = Avoid::default().and_shut(shut);
        graph
            .route_avoiding(from, to, &avoid, Wading::Through)
            .is_some()
    };
    assert!(routed("trigger_relay", None, None));
    assert!(routed("trigger_relay", Some("0"), None));
    assert!(!routed("trigger_relay", Some("2"), None));
    assert!(!routed("trigger_counter", None, None));
    assert!(!routed("trigger_relay", None, Some("2")));
}

// spec BOT-2.22: a move a landing makes on foot is walked, though another landing in the same
// place leaps it: off a ledge, the walk off its edge and a leap from it land alike, and the route
// down counts the drop at its own length, not as a leap
#[test]
fn a_move_walked_and_leapt_is_walked() {
    let bottom = -HIGH;
    let floor = vec![
        cuboid([-LONG, -WIDE, bottom], [0.0, WIDE, 0.0]),
        cuboid([0.0, -WIDE, bottom], [LONG, WIDE, -64.0]),
    ];
    let map = Room {
        floor,
        ..Room::default()
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let start = ground.spawns()[0];
    let graph = ground.graph(&[start]).unwrap();
    let from = graph.nearest(start).unwrap();
    let to = graph.nearest(Vec3::new(200.0, 0.0, -40.0)).unwrap();
    assert!(graph.point(to).is_some_and(|at| at.z() < -30.0));
    let route = graph
        .route_avoiding(from, to, &Avoid::default(), Wading::Dry)
        .unwrap();
    let walked: f32 = route
        .points()
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).length())
        .sum();
    // The pace onto the ledge's edge counts four times (`BRINK_WEIGHT`): 48 more. A leap would
    // count the drop twice.
    let brink = 16.0 * 3.0;
    assert!(
        (route.length() - walked - brink).abs() < 0.01,
        "{} against {walked}",
        route.length()
    );
}

// spec BOT-2.21: a walk up to a trigger where a move lands goes through the doors that move opened
// on its way: a fall through trigger A, which opens door a, lands in front of door a, where a walk
// through it touches trigger B, so every state there holds B's door too
#[test]
fn a_landing_walks_up_through_the_doors_its_move_opened() {
    let bottom = -HIGH;
    let floor = vec![
        cuboid([-LONG, -WIDE, bottom], [-32.0, WIDE, 0.0]),
        cuboid([-32.0, -WIDE, bottom], [LONG, WIDE, -128.0]),
    ];
    // East of the strip below the ledge: door a, and behind it a niche too shallow to stand in.
    let world = vec![
        cuboid([4.0, -WIDE, -128.0], [LONG, -32.0, HIGH]),
        cuboid([4.0, 32.0, -128.0], [LONG, WIDE, HIGH]),
        cuboid([4.0, -32.0, -64.0], [LONG, 32.0, HIGH]),
        cuboid([28.0, -32.0, -128.0], [LONG, 32.0, -64.0]),
    ];
    let map = Room {
        world,
        floor,
        entities: vec![
            entity(
                "func_door",
                &[("targetname", "a"), ("angle", "-1"), ("lip", "-16")],
                vec![cuboid([4.0, -32.0, -128.0], [12.0, 32.0, -64.0])],
            ),
            entity(
                "func_door",
                &[("targetname", "b"), ("angle", "-1")],
                vec![cuboid([-300.0, 64.0, 0.0], [-284.0, 96.0, 64.0])],
            ),
            entity(
                "trigger_multiple",
                &[("target", "a")],
                vec![cuboid([-32.0, -WIDE, -90.0], [0.0, WIDE, -60.0])],
            ),
            entity(
                "trigger_multiple",
                &[("target", "b")],
                vec![cuboid([12.0, -32.0, -128.0], [28.0, 32.0, -64.0])],
            ),
        ],
    }
    .map();
    let compiled = qs_map_bsp::Compiler::default().compile(&map, None).unwrap();
    let bsp = Bsp::read(&compiled.bsp, BspLoader::default()).unwrap();
    let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
    let opener = |x: f32| {
        ground
            .doors
            .iter()
            .find(|door| {
                Volume::of_model(&bsp, door.model)
                    .is_some_and(|volume| (volume.bounds.mins().x() - x).abs() < 2.0)
            })
            .and_then(|door| door.opener)
            .unwrap()
    };
    let (a, b) = (opener(4.0), opener(-300.0));
    let explored = ground.explore(ground.spawns()[0], Search::Whole).unwrap();
    let below: Vec<_> = explored
        .nodes
        .iter()
        .filter(|&&(_, at)| at.z() < -50.0 && at.y().abs() < 8.0)
        .map(|&((_, held), _)| held)
        .collect();
    assert!(!below.is_empty());
    assert!(
        below.iter().all(|held| held.has(a) && held.has(b)),
        "{below:?}"
    );
}
