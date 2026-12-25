// SPDX-License-Identifier: GPL-3.0-or-later

//! A level played by one bot to find out whether it can be finished (BOT-12), in the rooms and with the
//! QuakeC of the navigation tests.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use std::rc::Rc;

use qc_progs::Progs;
use qs_bots::{Ending, Playthrough, Seen};
use qs_bsp::{Bsp, BspLoader};
use qs_map::{Entity, MapFile};
use qs_sim::{EdictNumber, LoadOptions, MapPlace, World};

use crate::navigation::{GAME, compiled, put, room_map, shut_room};
use crate::shape_stairs::progs_of;

/// The longest a level is played, in seconds.
const MOST: f64 = 1200.0;

/// The playthrough of `map` for at most `most` seconds, and the edicts of its last `last` entities.
fn played(map: &MapFile, most: f64, last: usize) -> (Playthrough, Vec<EdictNumber>) {
    played_in(GAME, map, most, last)
}

/// [`played`] with the QuakeC `game`.
fn played_in(game: &str, map: &MapFile, most: f64, last: usize) -> (Playthrough, Vec<EdictNumber>) {
    let progs_bytes = progs_of(game);
    let progs = Progs::read(&progs_bytes).unwrap();
    let bytes = compiled(map);
    let bsp = Bsp::read(&bytes, BspLoader::default()).unwrap();
    let files = Rc::new(|_: &str| None);
    let world = World::load(&progs, "room", &bsp, files, LoadOptions::default()).unwrap();
    let first = map.entities.len().saturating_sub(last);
    let edicts = (first..map.entities.len())
        .map(|place| EdictNumber::new(world.map_edict(MapPlace::new(place)).unwrap()))
        .collect();
    let found = Playthrough::of(&world, &progs, &bsp, &|seconds| seconds < most).unwrap();
    (found, edicts)
}

/// Puts a key at `origin` in `map`.
fn put_key(map: &mut MapFile, origin: &[u8]) {
    put_at(map, b"item_key", origin);
}

/// Puts a `classname` at `origin` in `map`.
fn put_at(map: &mut MapFile, classname: &[u8], origin: &[u8]) {
    let mut entity = Entity::new();
    entity.set(b"classname", classname).unwrap();
    entity.set(b"origin", origin).unwrap();
    map.push_entity(entity);
}

// spec BOT-12.1, BOT-12.4: a player presses the button that opens the door, takes the key on the floor and
// leaves; the key on a shelf too high to come to is not among what it met
#[test]
fn a_level_is_played_to_its_exit() {
    let mut map = shut_room();
    put(
        &mut map,
        b"func_pressed",
        [-60.0, 100.0, 0.0],
        [-30.0, 127.0, 60.0],
    );
    put(
        &mut map,
        b"func_wall",
        [-300.0, 60.0, 0.0],
        [-200.0, 127.0, 120.0],
    );
    put_key(&mut map, b"-250 -90 25");
    put_key(&mut map, b"-250 95 145");
    let (found, keys) = played(&map, MOST, 2);
    assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
    assert_eq!(found.traps, []);
    let met: Vec<bool> = keys.iter().map(|key| found.met.contains(key)).collect();
    assert_eq!(met, [true, false], "{keys:?}");
}

// spec BOT-12.2: a player goes through what would kill it, as it is in `god`, and leaves behind it
#[test]
fn nothing_kills_the_player() {
    let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
    put(
        &mut map,
        b"trigger_sting",
        [-100.0, -127.0, 0.0],
        [-80.0, 127.0, 250.0],
    );
    put(
        &mut map,
        b"trigger_changelevel",
        [480.0, -120.0, 0.0],
        [510.0, 120.0, 100.0],
    );
    let (found, _) = played(&map, MOST, 0);
    assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
}

// spec BOT-12.5: a player that is thrown out of the level as it comes in has left it, but not seen it all,
// though it begins three times. What throws it does so all the way, as it would brake in the air
#[test]
fn a_player_thrown_out_has_not_seen_the_level() {
    let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
    put(
        &mut map,
        b"trigger_push",
        [-420.0, -20.0, 0.0],
        [-340.0, 20.0, 250.0],
    );
    put(
        &mut map,
        b"trigger_changelevel",
        [-360.0, -127.0, 0.0],
        [-340.0, 127.0, 250.0],
    );
    let (found, _) = played(&map, MOST, 0);
    assert_eq!((found.ending, found.seen), (Ending::Left, Seen::Part));
    // Each time it is out within a third of a second.
    assert!((0.75..1.0).contains(&found.seconds), "{}", found.seconds);
}

// spec BOT-12.3: a player falls into a pit that nothing leads out of, begins again, and leaves by the exit
// that lies on the floor above
#[test]
fn a_pit_with_no_way_out_is_a_trap() {
    let mut map = room_map(&[([0.0, 512.0], -200.0)], None);
    put(
        &mut map,
        b"trigger_changelevel",
        [-511.0, -120.0, 0.0],
        [-490.0, 120.0, 100.0],
    );
    let (found, _) = played(&map, MOST, 0);
    assert_eq!(found.ending, Ending::Left);
    assert_eq!(found.traps.len(), 1, "{found:?}");
    assert!(
        found.traps.iter().all(|at| at.z() < -100.0),
        "{:?}",
        found.traps
    );
}

// spec BOT-12.3: a player shut in with a door that never opens finds no way out
#[test]
fn a_level_with_no_way_out_is_said_to_have_none() {
    let (found, _) = played(&shut_room(), MOST, 0);
    assert_eq!(found.ending, Ending::NoWayOut);
    assert!(!found.traps.is_empty());
}

// spec BOT-4.30: a door opens when a monster is dead, which cannot be killed when the player first meets
// it: with nothing else left, the player goes back to it, and leaves by the door
#[test]
fn a_player_goes_back_to_a_foe_that_it_left() {
    let mut map = shut_room();
    put_at(&mut map, b"monster_shy", b"-470 90 24");
    let (found, _) = played(&map, MOST, 0);
    assert_eq!(found.ending, Ending::Left, "{found:?}");
    assert_eq!(found.traps, []);
}

// spec BOT-12.6: in a game that asks for its level again when the player sends `kill`, as id's does in
// single player, that is no way out: the player goes on with what it knows, in the level as it was
#[test]
fn a_level_that_begins_again_is_not_left() {
    let kill = "void() ClientKill = { PutClientInServer(); };";
    assert!(GAME.contains(kill));
    let restarts = "void(string s) localcmd = #46;
void() ClientKill = { localcmd(\"restart\\n\"); };";
    let game = GAME.replace(kill, restarts);
    // A pit, and no exit.
    let map = room_map(&[([0.0, 512.0], -200.0)], None);
    let (found, _) = played_in(&game, &map, MOST, 0);
    assert_eq!(found.ending, Ending::NoWayOut);
}

// spec BOT-12.1: the playthrough ends when its time is over
#[test]
fn a_playthrough_ends_when_its_time_is_over() {
    let (found, _) = played(&shut_room(), 1.0, 0);
    assert_eq!((found.ending, found.seen), (Ending::OutOfTime, Seen::Part));
    assert!((1.0..1.1).contains(&found.seconds), "{}", found.seconds);
}
