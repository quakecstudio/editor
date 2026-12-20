// SPDX-License-Identifier: GPL-3.0-or-later

//! Doors and triggers that need a key or a puzzle piece, as each game reads them (BOT-2.17).

use qs_bsp::{Bsp, BspFormat, BspLoader};
use qs_map::Entity;
use qs_units::{Bounds, Vec3};

use super::super::locks::Rules;
use super::super::{
    ExitReach, Ground, MOST_DOORS, Mover, Moves, Playability, Read, Skill, Sought, Volume, Wading,
};
use super::{HIGH, Room, WIDE, cuboid, entity, walled};

/// What a test puts in the room with the wall and its door.
type Placed<'a> = (&'a str, &'a [(&'a str, &'a str)]);

/// Whether the exit is reached past a door of `pairs` in a map for `format`, with `placed` in the
/// room, all of which is judged.
fn exit(format: BspFormat, pairs: &[(&str, &str)], placed: &[Placed<'_>]) -> ExitReach {
    let found = played(format, pairs, placed);
    assert_eq!(found.not_judged, Vec::new());
    found.exit
}

/// What is found of a map for `format` with a door of `pairs` and with `placed` in the room.
fn played(format: BspFormat, pairs: &[(&str, &str)], placed: &[Placed<'_>]) -> Playability<usize> {
    let (world, door) = walled(pairs);
    let things = placed.iter().map(|&(class, pairs)| {
        let touched = class.starts_with("trigger_");
        let brush = touched.then(|| cuboid([-300.0, -WIDE, 0.0], [-284.0, WIDE, HIGH]));
        entity(class, pairs, brush.into_iter().collect())
    });
    Room {
        world,
        entities: core::iter::once(door).chain(things).collect(),
        ..Room::default()
    }
    .checked_in(format, Moves::Player)
    .unwrap()
}

/// Where a piece lies before the door, and behind it.
const BEFORE: (&str, &str) = ("origin", "-200 0 24");
const BEHIND: (&str, &str) = ("origin", "200 0 24");
const SOUL: (&str, &str) = ("puzzle_id", "soul");
const MASK: (&str, &str) = ("puzzle_id", "mask");

// spec BOT-2.17: a Hexen II door that names a puzzle piece opens to a player that has it, so the
// exit is reached with the piece before the door, and not with it behind the door
#[test]
fn a_puzzle_piece_behind_its_own_door_keeps_the_exit_out_of_reach() {
    let door = [("puzzle_piece_1", "soul")];
    let with = |piece: &[(&str, &str)]| exit(BspFormat::Hexen2, &door, &[("puzzle_piece", piece)]);
    assert_eq!(with(&[SOUL, BEFORE]), ExitReach::Reached);
    assert_eq!(with(&[SOUL, BEHIND]), ExitReach::NotReached);
    assert_eq!(
        with(&[MASK, BEFORE]),
        ExitReach::NotReached,
        "another piece"
    );
}

// spec BOT-2.17: a piece no player reaches is told of as a key is
#[test]
fn a_puzzle_piece_out_of_reach_is_a_key_out_of_reach() {
    let (world, door) = walled(&[("puzzle_piece_1", "soul")]);
    let found = Room {
        world,
        entities: vec![door, entity("puzzle_piece", &[SOUL, BEHIND], Vec::new())],
        ..Room::default()
    }
    .checked_in(BspFormat::Hexen2, Moves::Player)
    .unwrap();
    assert_eq!(found.unreached.len(), 1, "{:?}", found.unreached);
    assert_eq!(found.unreached[0].kind, Sought::Key);
}

// spec BOT-2.17: a door that names several pieces needs all of them, and one flagged DOOR_NO_PP
// opens to a player that does not have them
#[test]
fn a_door_needs_every_piece_it_names() {
    let door = [("puzzle_piece_1", "soul"), ("puzzle_piece_3", "mask")];
    let soul = ("puzzle_piece", &[SOUL, BEFORE][..]);
    let mask = ("puzzle_piece", &[MASK, BEFORE][..]);
    let reached = |placed: &[Placed<'_>]| exit(BspFormat::Hexen2, &door, placed);
    assert_eq!(reached(&[soul]), ExitReach::NotReached);
    assert_eq!(reached(&[mask]), ExitReach::NotReached);
    assert_eq!(reached(&[soul, mask]), ExitReach::Reached);
    let without = [("puzzle_piece_1", "soul"), ("spawnflags", "128")];
    assert_eq!(exit(BspFormat::Hexen2, &without, &[]), ExitReach::Reached);
}

// spec BOT-2.17: spawnflags 8 and 16 are DOOR_TOGGLE and DOOR_SLIDE in Hexen II, where they lock
// nothing, and the gold and the silver key in Quake
#[test]
fn the_flags_of_quakes_keys_lock_no_hexen_ii_door() {
    for (flags, key) in [("8", "item_key2"), ("16", "item_key1")] {
        let door = [("spawnflags", flags)];
        assert_eq!(exit(BspFormat::Hexen2, &door, &[]), ExitReach::Reached);
        assert_eq!(exit(BspFormat::Quake, &door, &[]), ExitReach::NotReached);
        let keyed = exit(BspFormat::Quake, &door, &[(key, &[BEFORE])]);
        assert_eq!(keyed, ExitReach::Reached, "{key}");
    }
}

// spec BOT-2.17: a Hexen II trigger that names a piece fires to a player that touches it and has the
// piece, and one that something else fires is not judged and opens nothing by that
#[test]
fn a_trigger_that_names_a_piece_fires_to_a_player_that_has_it() {
    let door = [("targetname", "gate")];
    let trigger = [("target", "gate"), ("puzzle_piece_2", "soul")];
    let soul = ("puzzle_piece", &[SOUL, BEFORE][..]);
    let reached = |placed: &[Placed<'_>]| exit(BspFormat::Hexen2, &door, placed);
    let once = ("trigger_once", &trigger[..]);
    assert_eq!(reached(&[once]), ExitReach::NotReached);
    assert_eq!(reached(&[once, soul]), ExitReach::Reached);
    // Flagged notouch, it waits for another to fire it.
    let notouch = [
        &trigger[..],
        &[("targetname", "altar"), ("spawnflags", "1")],
    ]
    .concat();
    let waits = ("trigger_multiple", &notouch[..]);
    assert_eq!(reached(&[waits, soul]), ExitReach::NotReached);
    let first = ("trigger_once", &[("target", "altar")][..]);
    let found = played(BspFormat::Hexen2, &door, &[waits, first, soul]);
    assert_eq!(found.exit, ExitReach::NotReached);
    assert_eq!(found.not_judged.len(), 1, "{:?}", found.not_judged);
    assert_eq!(found.not_judged[0].classname, "trigger_multiple");
}

// spec BOT-2.21: the graph does not know what pieces a walker holds, so a Hexen II trigger that needs
// a piece opens nothing for a route, whether or not the piece is in the level
#[test]
fn a_route_goes_by_no_trigger_that_needs_a_piece() {
    let reached = |piece: &[Entity]| {
        let (world, door) = walled(&[("targetname", "gate")]);
        let trigger = entity(
            "trigger_once",
            &[("target", "gate"), ("puzzle_piece_2", "soul")],
            vec![cuboid([-300.0, -WIDE, 0.0], [-200.0, WIDE, HIGH])],
        );
        let map = Room {
            world,
            entities: [door, trigger]
                .into_iter()
                .chain(piece.iter().cloned())
                .collect(),
            ..Room::default()
        }
        .map();
        let format = BspFormat::Hexen2;
        let compiled = qs_map_bsp::Compiler::default()
            .for_game(format)
            .compile(&map, None)
            .unwrap();
        let bsp = Bsp::read_format(&compiled.bsp, BspLoader::default(), format, &[]).unwrap();
        let ground = Ground::new(&bsp, Moves::Player, Skill::Normal).unwrap();
        let start = ground.spawns()[0];
        let graph = ground.graph(&[start]).unwrap();
        let away = graph.away(|_| {
            Some(Mover {
                origin: Vec3::default(),
                nextthink: 0.0,
                velocity: Vec3::default(),
            })
        });
        let from = graph.nearest(start).unwrap();
        let to = graph.nearest(Vec3::new(200.0, 0.0, 24.0)).unwrap();
        graph.point(to).unwrap().x() > 16.0
            && graph
                .route_avoiding(from, to, &away, Wading::Through)
                .is_some()
    };
    let soul = entity(
        "puzzle_piece",
        &[SOUL, ("origin", "-380 64 24")],
        Vec::new(),
    );
    assert!(!reached(&[soul]), "with the piece");
    assert!(!reached(&[]), "without it");
}

// spec BOT-2.17: a Hexen II trigger with health is shot, and fires to a player that has no piece
#[test]
fn a_trigger_that_is_shot_needs_no_piece() {
    let shot = [
        ("target", "gate"),
        ("puzzle_piece_1", "soul"),
        ("health", "10"),
    ];
    let found = exit(
        BspFormat::Hexen2,
        &[("targetname", "gate")],
        &[("trigger_once", &shot)],
    );
    assert_eq!(found, ExitReach::Reached);
}

// spec BOT-2.17: a trigger that needs a piece and is past the doors the search tells apart is not
// judged, and opens nothing
#[test]
fn a_trigger_past_the_doors_told_apart_opens_nothing() {
    let trigger = [("target", "gate"), ("puzzle_piece_1", "soul")];
    let placed = vec![("trigger_once", &trigger[..]); MOST_DOORS];
    let found = played(BspFormat::Hexen2, &[("targetname", "gate")], &placed);
    assert_eq!(found.exit, ExitReach::NotReached);
    // The piece and the gate have a bit each.
    assert_eq!(found.not_judged.len(), 2);
}

// spec BOT-2.17: a piece flagged 2 floats where it is placed, and one without falls to the floor
#[test]
fn a_piece_that_floats_stays_where_it_is_placed() {
    let door = [("puzzle_piece_1", "soul")];
    let high = ("origin", "-200 0 150");
    let with = |flags| {
        let piece = [SOUL, high, ("spawnflags", flags)];
        exit(BspFormat::Hexen2, &door, &[("puzzle_piece", &piece)])
    };
    assert_eq!(with("0"), ExitReach::Reached);
    assert_eq!(with("2"), ExitReach::NotReached);
}

// spec BOT-2.17: a Hexen II door opens as far as its level says, and one with health that also has a
// thingtype opens when touched
#[test]
fn a_hexen_ii_door_opens_as_far_as_its_level() {
    let opened = |pairs: &[(&str, &str)]| exit(BspFormat::Hexen2, pairs, &[]);
    assert_eq!(opened(&[("level", "24")]), ExitReach::NotReached, "16 up");
    assert_eq!(opened(&[("level", "100")]), ExitReach::Reached);
    let breaks = [("health", "20"), ("thingtype", "2")];
    assert_eq!(opened(&breaks), ExitReach::Reached);
}

// spec BOT-2.17: how far a door moves to open: its size along its way less its lip, or in Hexen II its
// level less its lip, the other way with REVERSE; a Hexen II door with a v_angle turns instead
#[test]
fn a_door_opens_its_own_way() {
    let volume = Volume {
        bounds: Bounds::new(Vec3::new(0.0, -32.0, 0.0), Vec3::new(16.0, 32.0, 128.0)),
    };
    let by = |rules: Rules, pairs: &[(&str, &str)]| {
        let door = entity("func_door", pairs, Vec::new());
        let read = Read {
            place: 0,
            entity: &door,
            classname: "func_door".to_owned(),
            model: None,
        };
        rules.opens_by(&read, volume)
    };
    let up = ("angle", "-1");
    let reversed = [up, ("spawnflags", "2")];
    let levelled = [up, ("level", "40"), ("lip", "10")];
    for (rules, pairs, opens) in [
        (
            Rules::Quake,
            &reversed[..],
            Some(Vec3::new(0.0, 0.0, 120.0)),
        ),
        (Rules::Hexen2, &reversed, Some(Vec3::new(0.0, 0.0, -120.0))),
        (Rules::Quake, &levelled, Some(Vec3::new(0.0, 0.0, 118.0))),
        (Rules::Hexen2, &levelled, Some(Vec3::new(0.0, 0.0, 30.0))),
        (
            Rules::Quake,
            &[up, ("v_angle", "0 90 0")],
            Some(Vec3::new(0.0, 0.0, 120.0)),
        ),
        (Rules::Hexen2, &[up, ("v_angle", "0 90 0")], None),
    ] {
        assert_eq!(by(rules, pairs), opens, "{rules:?} {pairs:?}");
    }
}
