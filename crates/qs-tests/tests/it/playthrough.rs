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
use qs_map::{Brush, Entity, Item, MapFile};
use qs_sim::{EdictNumber, LoadOptions, MapPlace, World};
use qs_units::Vec3;

use crate::navigation::{GAME, compiled, cuboid, put, room_map, shut_room};
use crate::shape_stairs::progs_of;

/// The longest a level is played, in seconds.
const MOST: f64 = 1200.0;

/// Walls across a room from x -420 to -110, each with its south and north end, that make the way there
/// wind.
const WINDING: [(f64, [f64; 2]); 4] = [
    (-120.0, [-60.0, 127.0]),
    (-220.0, [-127.0, 60.0]),
    (-320.0, [-60.0, 127.0]),
    (-420.0, [-127.0, 60.0]),
];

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
    let edicts: Vec<EdictNumber> = (first..map.entities.len())
        .map(|place| EdictNumber::new(world.map_edict(MapPlace::new(place)).unwrap()))
        .collect();
    let found = Playthrough::of(&world, &progs, &bsp, &edicts, &|seconds| seconds < most).unwrap();
    (found, edicts)
}

/// Puts a key at `origin` in `map`.
fn put_key(map: &mut MapFile, origin: &[u8]) {
    put_at(map, b"item_key", origin);
}

/// Adds `brush` to the world of `map`.
fn put_in_world(map: &mut MapFile, brush: Brush) {
    let world = map.entities.first_mut().unwrap();
    world.items.push(Item::Brush(brush));
}

/// Has the player of `map` begin at `origin`.
fn begin_at(map: &mut MapFile, origin: &[u8]) {
    let is_start = |entity: &&mut Entity| entity.classname() == Some(b"info_player_start");
    let start = map.entities.iter_mut().find(is_start).unwrap();
    start.set(b"origin", origin).unwrap();
}

/// Puts a `classname` at `origin` in `map`.
fn put_at(map: &mut MapFile, classname: &[u8], origin: &[u8]) {
    let mut entity = Entity::new();
    entity.set(b"classname", classname).unwrap();
    entity.set(b"origin", origin).unwrap();
    map.push_entity(entity);
}

// spec BOT-12.7, BOT-12.4, BOT-12.9: a player presses the button that opens the door and leaves; it can
// come to the key on the floor, and not to the one on a shelf too high for it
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
    assert_eq!(Some(found.missed.as_slice()), keys.get(1..), "{keys:?}");
}

/// [`GAME`] with id's lava, which takes 10 times the player's `waterlevel` every fifth of a second
/// (`client.qc`, `WaterMove`), a trigger that takes 30 once, a monster that kills at any distance, and
/// others that a test says more of.
fn game_that_harms() -> String {
    let idle = "void() PlayerPostThink = {};";
    let moves = "void() PlayerPreThink = {";
    assert!(GAME.contains(idle) && GAME.contains(moves));
    let burns = ".float burns_at;
void(entity who, float much) harms = {
    if (who.flags & 64) return;
    who.health = who.health - much;
};
void() PlayerPostThink = {
    if (self.watertype != -5 || !self.waterlevel || time < self.burns_at) return;
    self.burns_at = time + 0.2;
    harms(self, 10 * self.waterlevel);
};
.float air_finished;
void(string s) localcmd = #46;
void(string s) objerror = #11;";
    format!(
        "{}
void() PlayerPreThink = {{
    if (self.waterlevel == 3 && self.air_finished < time) harms(self, 1000);
    swims_or_jumps();
}};
void() burns_once = {{ self.touch = does_nothing; harms(other, 30); }};
void() trigger_burn = {{ becomes_trigger(burns_once); }};
void() burns_all = {{ self.touch = does_nothing; other.health = other.health - 30; }};
void() trigger_burn_all = {{ becomes_trigger(burns_all); }};
void() asks_again = {{ localcmd(\"restart\\n\"); }};
void() trigger_again = {{ becomes_trigger(asks_again); }};
void() stops = {{ objerror(\"nowhere\"); }};
void() trigger_stops = {{ becomes_trigger(stops); }};
void() kills_early = {{ if (time < 2) harms(other, 1000); }};
void() trigger_early = {{ becomes_trigger(kills_early); }};
void() robs_early = {{ if (time < 8) if (other.has_key) harms(other, 1000); }};
void() trigger_robber = {{ becomes_trigger(robs_early); }};
void() hisses = {{ harms(find(world, classname, \"player\"), 1000); self.nextthink = time + 0.1; }};
void() still_grenade = {{
    self.solid = 2;
    setsize(self, '-4 -4 -4', '4 4 4');
    self.think = hisses;
    self.nextthink = time + 0.5;
}};
void() kills_all = {{
    local entity who;
    who = find(world, classname, \"player\");
    harms(who, 1000);
    self.nextthink = time + 0.1;
}};
void() heals_all = {{
    local entity who;
    who = find(world, classname, \"player\");
    if (who.health < 100) who.health = who.health + 10;
    self.nextthink = time + 0.1;
}};
void() healer = {{
    self.solid = 2;
    setsize(self, '-4 -4 -4', '4 4 4');
    self.think = heals_all;
    self.nextthink = time + 0.5;
}};
void() stops_later = {{ self.think = stops; self.nextthink = time + 3; }};
void() trigger_quiet = {{ becomes_trigger(does_nothing); }};
void() monster_killer = {{ self.flags = 32; self.think = kills_all; self.nextthink = time + 1; }};",
        GAME.replace(idle, burns)
            .replace(moves, "void() swims_or_jumps = {")
    )
}

/// A room with its way out at its far east end, `east` its floors from x 0.
fn long_room(east: &[([f64; 2], f64)]) -> MapFile {
    let mut map = room_map(east, None);
    put(
        &mut map,
        b"trigger_changelevel",
        [480.0, -120.0, 0.0],
        [510.0, 120.0, 100.0],
    );
    map
}

/// Fills the pit of `map` with lava up to `top`, from x 0 to 448.
fn put_lava(map: &mut MapFile, top: f64) {
    let pool = cuboid([0.0, -128.0, -256.0], [448.0, 128.0, top], "*lava1");
    put_in_world(map, pool);
}

// spec BOT-12.2: a monster that kills a player does not end the playthrough, though the player is in a
// trigger as well
#[test]
fn a_foe_does_not_kill_the_player() {
    for foe in [b"monster_killer".as_slice(), b"still_grenade"] {
        let mut map = long_room(&[([0.0, 512.0], 0.0)]);
        put_at(&mut map, foe, b"300 100 24");
        put(
            &mut map,
            b"trigger_burn",
            [-500.0, -127.0, 0.0],
            [400.0, 127.0, 250.0],
        );
        let (found, _) = played_in(&game_that_harms(), &map, MOST, 0);
        assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
        assert_eq!(found.traps, []);
    }
}

// spec BOT-12.11: that a player drowns is not counted, as it does not come up for air
#[test]
fn a_player_does_not_drown() {
    let mut map = long_room(&[([0.0, 512.0], 0.0)]);
    let water = cuboid([-512.0, -128.0, 0.0], [512.0, 128.0, 200.0], "*water1");
    put_in_world(&mut map, water);
    let (found, _) = played_in(&game_that_harms(), &map, MOST, 0);
    assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
}

// spec BOT-12.6: a player that dies with a key begins again without it, takes it once more and leaves by
// the door that it opens
#[test]
fn a_player_that_dies_takes_its_key_again() {
    let mut map = long_room(&[([0.0, 512.0], 0.0)]);
    put(
        &mut map,
        b"func_locked",
        [-200.0, -127.0, 0.0],
        [-184.0, 127.0, 200.0],
    );
    put(
        &mut map,
        b"trigger_robber",
        [-280.0, -127.0, 0.0],
        [-270.0, 127.0, 250.0],
    );
    begin_at(&mut map, b"-320 -90 24");
    put_key(&mut map, b"-480 90 25");
    let (found, _) = played_in(&game_that_harms(), &map, MOST, 0);
    assert_eq!(found.ending, Ending::Left, "{found:?}");
    // It died once, and was not stuck at the door as well.
    assert_eq!(found.traps.len(), 1, "{found:?}");
}

// spec BOT-12.8: a place on the way that killed a player once does not hide the pit beside the way
#[test]
fn a_death_on_the_way_hides_no_pit() {
    let mut map = pit_room();
    put(
        &mut map,
        b"trigger_early",
        [-460.0, -127.0, 0.0],
        [-450.0, 127.0, 250.0],
    );
    let (found, _) = played_in(&game_that_harms(), &map, MOST, 0);
    assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
    let is_pit = |at: &&Vec3| at.z() < -100.0;
    assert_eq!(found.traps.iter().filter(is_pit).count(), 1, "{found:?}");
    assert_eq!(found.traps.len(), 2, "{found:?}");
}

// spec BOT-12.6, BOT-12.8: a pit where the game asks for its level again is a trap
// spec BOT-12.12: one where the game stops is named with what the game said, and does not stop the check
#[test]
fn a_pit_that_begins_the_level_again_is_a_trap() {
    for (class, traps, stops) in [
        (b"trigger_again".as_slice(), 1, 0),
        (b"trigger_stops", 0, 1),
    ] {
        let mut map = pit_room();
        put_lift(&mut map, [2.0, 130.0]);
        put(
            &mut map,
            class,
            [1.0, -127.0, -200.0],
            [511.0, 127.0, -100.0],
        );
        let (found, _) = played_in(&game_that_harms(), &map, MOST, 0);
        assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
        assert_eq!(found.traps.len(), traps, "{found:?}");
        assert_eq!(found.stops.len(), stops, "{found:?}");
        for stop in &found.stops {
            assert!(stop.at.z() < -50.0, "{found:?}");
            assert!(stop.message.contains("nowhere"), "{found:?}");
        }
    }
}

// spec BOT-12.10, BOT-12.11: a level whose way out is behind nothing but lava cannot be finished: the
// player dies in the lava, which is named
#[test]
fn a_level_across_lava_cannot_be_finished() {
    let mut map = long_room(&[([448.0, 512.0], 0.0)]);
    put_lava(&mut map, -16.0);
    let (found, _) = played_in(&game_that_harms(), &map, MOST, 0);
    assert_eq!(found.ending, Ending::NoWayOut, "{found:?}");
    assert!(
        found.traps.iter().any(|at| (0.0..448.0).contains(&at.x())),
        "{found:?}"
    );
}

// spec BOT-12.10, BOT-12.11: nor can one whose way out is behind a trigger that kills
#[test]
fn a_level_across_a_deadly_trigger_cannot_be_finished() {
    let mut map = long_room(&[([0.0, 512.0], 0.0)]);
    put(
        &mut map,
        b"trigger_sting",
        [-100.0, -127.0, 0.0],
        [-80.0, 127.0, 250.0],
    );
    let (found, _) = played(&map, MOST, 0);
    assert_eq!(found.ending, Ending::NoWayOut);
    assert!(!found.traps.is_empty());
}

// spec BOT-12.11: what the level takes adds up: a player of 100 health goes through three triggers that
// take 30 each, and dies at the fourth
#[test]
fn harm_adds_up_until_the_player_dies() {
    for (class, burns, ending) in [
        (b"trigger_burn".as_slice(), 3, Ending::Left),
        (b"trigger_burn", 4, Ending::NoWayOut),
        // One that does not ask whether the player is in `god`.
        (b"trigger_burn_all", 3, Ending::Left),
        (b"trigger_burn_all", 4, Ending::NoWayOut),
    ] {
        let mut map = long_room(&[([0.0, 512.0], 0.0)]);
        for at in 0..burns {
            let west = 60.0f64.mul_add(f64::from(at), -300.0);
            put(
                &mut map,
                class,
                [west, -127.0, 0.0],
                [west + 8.0, 127.0, 250.0],
            );
        }
        let (found, _) = played_in(&game_that_harms(), &map, MOST, 0);
        assert_eq!(found.ending, ending, "{burns}: {found:?}");
    }
}

// spec BOT-12.11: only what `god` kept from the player is taken from it, so what heals it does so though it
// is in a trigger all the while, and it lives through more than kills it otherwise
#[test]
fn what_heals_a_player_does_so_in_a_trigger() {
    for (heals, ending) in [(false, Ending::NoWayOut), (true, Ending::Left)] {
        let mut map = long_room(&[([0.0, 512.0], 0.0)]);
        put(
            &mut map,
            b"trigger_quiet",
            [-511.0, -127.0, 0.0],
            [470.0, 127.0, 250.0],
        );
        for west in [-300.0, -140.0, 20.0, 180.0] {
            put(
                &mut map,
                b"trigger_burn",
                [west, -127.0, 0.0],
                [west + 8.0, 127.0, 250.0],
            );
        }
        if heals {
            put_at(&mut map, b"healer", b"300 100 24");
        }
        let (found, _) = played_in(&game_that_harms(), &map, MOST, 0);
        assert_eq!(found.ending, ending, "{found:?}");
    }
}

// spec BOT-12.8, BOT-12.9, BOT-12.11: a key that only lava leads to is one that a player cannot come to.
// The pit of lava is a trap when its rim is too high to climb out over before the player dies
#[test]
fn a_key_across_lava_is_missed() {
    for (top, traps) in [(-100.0, 1), (-16.0, 0)] {
        let mut map = room_map(&[([448.0, 512.0], 0.0)], None);
        put_lava(&mut map, top);
        // A winding way to the exit, so that the player has looked round before it leaves.
        begin_at(&mut map, b"-60 100 32");
        for (x, [south, north]) in WINDING {
            let wall = cuboid([x, south, 0.0], [x + 10.0, north, 256.0], "rock");
            put_in_world(&mut map, wall);
        }
        put(
            &mut map,
            b"trigger_changelevel",
            [-511.0, -120.0, 0.0],
            [-490.0, 120.0, 100.0],
        );
        put_key(&mut map, b"480 0 25");
        let (found, keys) = played_in(&game_that_harms(), &map, MOST, 1);
        assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
        assert_eq!(found.missed, keys, "{top}");
        assert_eq!(found.traps.len(), traps, "{top}: {found:?}");
    }
}

/// The room with a pit 200 deep for its east half, and the exit across its west end.
fn pit_room() -> MapFile {
    let mut map = room_map(&[([0.0, 512.0], -200.0)], None);
    put(
        &mut map,
        b"trigger_changelevel",
        [-511.0, -120.0, 0.0],
        [-490.0, 120.0, 100.0],
    );
    map
}

/// Puts a lift that comes up out of the pit of [`pit_room`] in `map`, `across` from west to east.
fn put_lift(map: &mut MapFile, [west, east]: [f64; 2]) {
    put(
        map,
        b"func_lift",
        [west, -127.0, -216.0],
        [east, 127.0, -199.0],
    );
    let lift = map.entities.last_mut().unwrap();
    lift.set(b"rises", b"0 0 199").unwrap();
}

// spec BOT-12.8: a player that goes straight to the exit does not fall into the pit beside its way, from
// which nothing leads out; the pit is found to be a trap
#[test]
fn a_pit_with_no_way_out_is_a_trap() {
    let (found, _) = played(&pit_room(), MOST, 0);
    assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
    assert_eq!(found.traps.len(), 1, "{found:?}");
    assert!(
        found.traps.iter().all(|at| at.z() < -100.0),
        "{:?}",
        found.traps
    );
}

// spec NAV-6.23: a player sees a key for the door in a pit, and is trapped there. The next time it
// looks round the rest of the level first, finds another key behind a wall, and leaves by the door
#[test]
fn a_player_trapped_in_a_pit_takes_the_longer_way_the_next_time() {
    let mut map = room_map(&[([0.0, 512.0], -60.0)], None);
    put(
        &mut map,
        b"trigger_changelevel",
        [-511.0, -120.0, 0.0],
        [-490.0, 120.0, 100.0],
    );
    put(
        &mut map,
        b"func_locked",
        [-450.0, -127.0, 0.0],
        [-434.0, 127.0, 200.0],
    );
    // A closet with a wall inside, behind which its key is not seen from the room.
    for ([west, south], [east, north]) in [
        ([-300.0, 20.0], [-290.0, 127.0]),
        ([-240.0, 20.0], [-170.0, 30.0]),
        ([-240.0, 30.0], [-230.0, 85.0]),
        ([-180.0, 30.0], [-170.0, 127.0]),
    ] {
        let wall = cuboid([west, south, 0.0], [east, north, 255.0], "rock");
        put_in_world(&mut map, wall);
    }
    begin_at(&mut map, b"-400 -60 32");
    put_at(&mut map, b"item_shared", b"400 -60 -35");
    put_at(&mut map, b"item_shared", b"-205 55 25");
    let (found, _) = played(&map, MOST, 0);
    assert_eq!(found.ending, Ending::Left, "{found:?}");
    assert!(found.traps.iter().any(|at| at.z() < 0.0), "{found:?}");
}

// spec NAV-6.23: a player that the level killed on the nearer of two ledges goes over the other the
// next time
#[test]
fn a_player_killed_on_one_way_takes_the_other_the_next_time() {
    let mut map = long_room(&[([0.0, 512.0], 0.0)]);
    for (low, high, top) in [(-128.0, -8.0, 40.0), (8.0, 128.0, 40.0), (-8.0, 8.0, 255.0)] {
        put_in_world(
            &mut map,
            cuboid([-200.0, low, 0.0], [200.0, high, top], "rock"),
        );
    }
    put(
        &mut map,
        b"trigger_sting",
        [0.0, -127.0, 41.0],
        [20.0, -8.0, 200.0],
    );
    begin_at(&mut map, b"-300 -100 32");
    let (found, _) = played(&map, MOST, 0);
    assert_eq!(found.ending, Ending::Left, "{found:?}");
    assert_eq!(found.traps.len(), 1, "{found:?}");
}

// spec NAV-6.23: slime kills a player in the frame that takes it on to a shore. That shore is no trap: the
// next time the player goes to it at once, and so finds the way out there
#[test]
fn a_shore_that_a_player_dies_on_the_way_to_is_no_trap() {
    let mut map = room_map(&[([400.0, 512.0], 0.0)], None);
    let pool = cuboid([0.0, -128.0, -256.0], [400.0, 128.0, -16.0], "*slime0");
    put_in_world(&mut map, pool);
    put(
        &mut map,
        b"trigger_changelevel",
        [-511.0, -120.0, 0.0],
        [-490.0, 120.0, 100.0],
    );
    begin_at(&mut map, b"330 0 -60");
    let moves = "void() PlayerPreThink = {";
    let kills = format!(
        "{moves}
    if (self.waterlevel > 0) if (time > 1.8) if (time < 1.8139) {{
        if (!(self.flags & 64)) self.health = 0;
        setorigin(self, '-60 0 25');
    }}"
    );
    let game = GAME.replace(moves, &kills);
    let (found, _) = played_in(&game, &map, MOST, 0);
    assert_eq!(found.ending, Ending::Left, "{found:?}");
    assert_eq!(found.traps.len(), 1, "{found:?}");
    assert!(found.seconds < 20.0, "{found:?}");
}

// spec BOT-12.8: no move leads out of a pit but by a lift, which takes a player out: it is no trap
#[test]
fn a_pit_with_a_lift_is_no_trap() {
    let mut map = pit_room();
    put_lift(&mut map, [2.0, 130.0]);
    let (found, _) = played(&map, MOST, 0);
    assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
    assert_eq!(found.traps, []);
}

// spec BOT-12.8: a pit that a lift leads out of has a deeper one in it, which nothing leads out of: the
// deeper one is a trap, though the player gets out of the first
#[test]
fn a_deeper_pit_in_one_with_a_lift_is_a_trap() {
    let mut map = room_map(&[([0.0, 320.0], -100.0), ([320.0, 512.0], -250.0)], None);
    put(
        &mut map,
        b"trigger_changelevel",
        [-511.0, -120.0, 0.0],
        [-490.0, 120.0, 100.0],
    );
    put(
        &mut map,
        b"func_lift",
        [2.0, -127.0, -116.0],
        [130.0, 127.0, -99.0],
    );
    let lift = map.entities.last_mut().unwrap();
    lift.set(b"rises", b"0 0 99").unwrap();
    let (found, _) = played(&map, MOST, 0);
    assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
    assert_eq!(found.traps.len(), 1, "{found:?}");
    assert!(found.traps.iter().all(|at| at.z() < -200.0), "{found:?}");
}

// spec BOT-12.12: a pit with a hole in it where the game stops is looked at too, not taken for settled, and
// the hole is named. A pit that the game stops on the way into is named so too, and is no trap
#[test]
fn a_pit_that_the_game_stops_in_part_of_is_not_settled() {
    let hole = [([0.0, 320.0], -100.0), ([320.0, 512.0], -250.0)];
    for (floors, [low, high], stops) in [
        (hole.as_slice(), [-249.0, -180.0], 1),
        (&[([0.0, 512.0], -200.0)], [-80.0, -60.0], 1),
    ] {
        let mut map = room_map(floors, None);
        put(
            &mut map,
            b"trigger_changelevel",
            [-511.0, -120.0, 0.0],
            [-490.0, 120.0, 100.0],
        );
        put(
            &mut map,
            b"trigger_stops",
            [1.0, -127.0, low],
            [511.0, 127.0, high],
        );
        let (found, _) = played_in(&game_that_harms(), &map, MOST, 0);
        assert_eq!(
            (found.ending, found.seen),
            (Ending::Left, Seen::Part),
            "{found:?}"
        );
        let said = (found.traps.len(), found.stops.len());
        assert_eq!(said, (0, stops), "{found:?}");
    }
}

// spec BOT-12.12: a key that the player had not come to when the game stopped is not said to be out of reach
#[test]
fn a_key_is_not_missed_because_the_game_stops() {
    let mut map = long_room(&[([0.0, 512.0], 0.0)]);
    put_at(&mut map, b"stops_later", b"300 100 24");
    put(
        &mut map,
        b"func_wall",
        [-300.0, 60.0, 0.0],
        [-200.0, 127.0, 120.0],
    );
    begin_at(&mut map, b"300 0 24");
    put_key(&mut map, b"-250 95 145");
    let (found, _) = played_in(&game_that_harms(), &map, MOST, 1);
    assert_eq!(
        (found.ending, found.seen),
        (Ending::Left, Seen::Part),
        "{found:?}"
    );
    assert_eq!(found.missed, []);
    assert!(!found.stops.is_empty());
}

// spec BOT-12.8: with a thing over the middle of the pit's floor, a player is put beside it, and not in it
#[test]
fn a_lift_takes_a_player_out_past_what_stands_in_the_pit() {
    let mut map = pit_room();
    put(
        &mut map,
        b"func_wall",
        [160.0, -90.0, -200.0],
        [400.0, 90.0, -100.0],
    );
    put_lift(&mut map, [2.0, 130.0]);
    let (found, _) = played(&map, MOST, 0);
    assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
    assert_eq!(found.traps, []);
}

// spec BOT-12.8, BOT-12.11: a pit that kills the player is a trap, though a lift leads out of it
#[test]
fn a_deadly_pit_is_a_trap() {
    let mut map = pit_room();
    put_lift(&mut map, [2.0, 130.0]);
    put(
        &mut map,
        b"trigger_sting",
        [1.0, -127.0, -200.0],
        [511.0, 127.0, -100.0],
    );
    let (found, _) = played(&map, MOST, 0);
    assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
    assert_eq!(found.traps.len(), 1, "{found:?}");
}

// spec BOT-12.9: a player that is trapped in a pit begins again to look for a key, which stands where it
// began
#[test]
fn a_key_out_of_the_pit_is_not_missed() {
    let mut map = room_map(&[([0.0, 512.0], -200.0)], None);
    put_key(&mut map, b"-450 -100 25");
    let (found, _) = played(&map, MOST, 1);
    assert_eq!((found.ending, found.seen), (Ending::NoWayOut, Seen::All));
    assert_eq!(found.missed, []);
}

// spec BOT-12.9: the way out is down a drop, and a lift behind it leads to a key: with no way back up, a
// player begins again and rides the lift
#[test]
fn a_key_up_a_lift_before_a_drop_is_not_missed() {
    let mut map = room_map(&[([0.0, 512.0], -200.0)], None);
    put(
        &mut map,
        b"trigger_changelevel",
        [480.0, -120.0, -200.0],
        [510.0, 120.0, -100.0],
    );
    put(
        &mut map,
        b"func_wall",
        [-511.0, 40.0, 0.0],
        [-300.0, 127.0, 100.0],
    );
    put(
        &mut map,
        b"func_lift",
        [-299.0, 40.0, -16.0],
        [-200.0, 127.0, 1.0],
    );
    let lift = map.entities.last_mut().unwrap();
    lift.set(b"rises", b"0 0 99").unwrap();
    put_key(&mut map, b"-450 85 125");
    let (found, _) = played(&map, MOST, 1);
    assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
    assert_eq!(found.missed, []);
}

// spec BOT-12.4: a player that sets off what removes a key has come to that, though the level begins
// again with the key there and out of its way, and nothing removes it then
#[test]
fn a_key_that_the_game_removed_is_not_missed() {
    let game = format!(
        "{GAME}\nvoid(entity e) remove = #15;
void() takes_key = {{
    local entity key;
    key = find(world, classname, \"item_key\");
    if (time < 5)
        if (key) remove(key);
}};
void() trigger_takes = {{ becomes_trigger(takes_key); }};"
    );
    let mut map = shut_room();
    put(
        &mut map,
        b"trigger_takes",
        [-420.0, -100.0, 0.0],
        [-380.0, 100.0, 60.0],
    );
    put_key(&mut map, b"250 0 33");
    let (found, _) = played_in(&game, &map, MOST, 1);
    assert_eq!((found.ending, found.seen), (Ending::NoWayOut, Seen::All));
    assert_eq!(found.missed, []);
}

// spec BOT-12.8: a pit behind the exit is no trap, as a player leaves the level before it falls in
#[test]
fn a_pit_behind_the_exit_is_no_trap() {
    let mut map = room_map(&[([0.0, 512.0], -200.0)], None);
    put(
        &mut map,
        b"trigger_changelevel",
        [-40.0, -127.0, 0.0],
        [-8.0, 127.0, 250.0],
    );
    let (found, _) = played(&map, MOST, 0);
    assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
    assert_eq!(found.traps, []);
}

// spec BOT-12.10: a player shut in with a door that never opens finds no way out
#[test]
fn a_level_with_no_way_out_is_said_to_have_none() {
    let (found, _) = played(&shut_room(), MOST, 0);
    assert_eq!(found.ending, Ending::NoWayOut);
    assert!(!found.traps.is_empty());
}

// spec BOT-12.9: a level that cannot be left says which key a player cannot come to: the one behind the
// door that never opens
#[test]
fn a_key_behind_a_shut_door_is_missed() {
    let mut map = shut_room();
    put_key(&mut map, b"-250 -90 25");
    put_key(&mut map, b"250 0 33");
    let (found, keys) = played(&map, MOST, 2);
    assert_eq!((found.ending, found.seen), (Ending::NoWayOut, Seen::All));
    assert_eq!(Some(found.missed.as_slice()), keys.get(1..), "{keys:?}");
}

// spec BOT-12.9: when the player leaves on its own side of a shut door, a key behind the door is not said
// to be missed, as moves lead there but for the door
#[test]
fn a_key_behind_a_door_beside_the_way_is_not_missed() {
    let mut map = shut_room();
    begin_at(&mut map, b"-60 100 32");
    for (x, [south, north]) in WINDING {
        let wall = cuboid([x, south, 0.0], [x + 10.0, north, 256.0], "rock");
        put_in_world(&mut map, wall);
    }
    put(
        &mut map,
        b"trigger_changelevel",
        [-511.0, -120.0, 0.0],
        [-490.0, 120.0, 100.0],
    );
    put_key(&mut map, b"250 0 33");
    let (found, _) = played(&map, MOST, 1);
    assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
    assert_eq!(found.missed, []);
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

// spec NAV-6.23, BOT-4.30: the level kills a player on the one floor that a foe can be come to from. With
// nothing else left where it begins again, the player goes back there for the foe
#[test]
fn a_player_goes_back_to_a_foe_through_a_trap() {
    let mut map = room_map(&[([0.0, 512.0], 8.0)], None);
    put(
        &mut map,
        b"trigger_minute",
        [20.0, -127.0, 8.0],
        [500.0, 127.0, 200.0],
    );
    begin_at(&mut map, b"-300 0 32");
    put_at(&mut map, b"monster_shy", b"300 90 32");
    let game = format!(
        "{GAME}
void() stings_a_while = {{ if (time > 60) if (time < 61) stings(); }};
void() trigger_minute = {{ becomes_trigger(stings_a_while); }};"
    );
    let (found, _) = played_in(&game, &map, 100.0, 0);
    assert_eq!(found.ending, Ending::OutOfTime, "{found:?}");
    assert_eq!(found.traps.len(), 1, "it has no way on: {found:?}");
}

// spec BOT-12.6: a game that asks for its level again, as id's does in single player when the player
// dies, does not end the playthrough: the server's time goes on, and the player leaves by the exit
// behind the trigger that asks, once that asks no more
#[test]
fn a_level_that_begins_again_is_not_left() {
    let game = format!(
        "{GAME}\nvoid(string s) localcmd = #46;
void() asks_again = {{ if (time < 10) localcmd(\"restart\\n\"); }};
void() trigger_again = {{ becomes_trigger(asks_again); }};"
    );
    let mut map = room_map(&[([0.0, 512.0], 0.0)], None);
    put(
        &mut map,
        b"trigger_again",
        [-100.0, -127.0, 0.0],
        [-80.0, 127.0, 250.0],
    );
    put(
        &mut map,
        b"trigger_changelevel",
        [480.0, -120.0, 0.0],
        [510.0, 120.0, 100.0],
    );
    let (found, _) = played_in(&game, &map, MOST, 0);
    assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
    assert!(found.seconds > 8.0, "{}", found.seconds);
}

// spec BOT-12.7: the playthrough ends when its time is over
#[test]
fn a_playthrough_ends_when_its_time_is_over() {
    let (found, _) = played(&shut_room(), 1.0, 0);
    assert_eq!((found.ending, found.seen), (Ending::OutOfTime, Seen::Part));
    assert!((1.0..1.1).contains(&found.seconds), "{}", found.seconds);
}

// spec BOT-12.8: a pool of lava that a player climbs out of over one rim is a trap where its rim is too
// high, unless no player gets in there
#[test]
fn a_pool_with_one_low_rim_is_a_trap_at_the_other() {
    for [south, north] in [[-128.0, 0.0], [0.0, 128.0]] {
        // Past the end of a short wall the player swims through lava that another got out of.
        for (is_shut, wall, traps) in [(false, 200.0, 1), (false, 40.0, 1), (true, 200.0, 0)] {
            let mut map = pit_room();
            put_lava(&mut map, -16.0);
            let rim = cuboid([-80.0, south, 0.0], [0.0, north, 40.0], "rock");
            put_in_world(&mut map, rim);
            let between = cuboid([0.0, -8.0, -200.0], [wall, 8.0, 200.0], "rock");
            put_in_world(&mut map, between);
            if is_shut {
                let (from, to) = ([-24.0, south, 40.0], [-1.0, north, 250.0]);
                put(&mut map, b"func_wall", from, to);
            }
            let (found, _) = played_in(&game_that_harms(), &map, MOST, 0);
            assert_eq!((found.ending, found.seen), (Ending::Left, Seen::All));
            assert_eq!(found.traps.len(), traps, "{found:?}");
            let is_there = |at: &Vec3| (south..north).contains(&f64::from(at.y()));
            assert!(found.traps.iter().all(is_there), "{found:?}");
        }
    }
}
