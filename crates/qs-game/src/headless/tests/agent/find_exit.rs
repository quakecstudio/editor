// SPDX-License-Identifier: GPL-3.0-or-later

//! `find_exit` through the headless host's own loop (AGPLAY-6), in Quake and Hexen II.

use qs_bridge::{Answer, ErrorCode, Host as _, Id};
use qs_map::MapFile;
use serde_json::{Value, json};

use super::goto::{COURSES, chasm, course, cuboid, entity, on_map};
use super::{GameKind, Host, HostSpec};

/// The most calls of 720 frames that a test's exit takes to find: three minutes of play.
const CALLS: usize = 18;

/// `map` with an exit across its far end, from x `from` to `to`, on a floor `floor` high.
fn with_exit(mut map: MapFile, [from, to]: [f64; 2], floor: f64) -> MapFile {
    let across = cuboid([from, -128.0, floor], [to, 128.0, floor + 64.0]);
    map.push_entity(entity("trigger_changelevel", &[], vec![across]));
    map
}

/// `find_exit` called until it ends other than `done`: its last answer.
fn found(host: &mut Host) -> Value {
    for _ in 0..CALLS {
        let (ended, _) = host.call("find_exit", &json!({}));
        if ended["end"] != "done" {
            return ended;
        }
        assert_eq!(ended["frames"], 720, "{ended}");
    }
    panic!("the player found no exit");
}

/// How many places and squares of the level the mind that looks for the exit knows.
fn known(host: &Host) -> Option<(usize, usize)> {
    let navigator = host.world.level.game.player_mind()?.navigator()?;
    Some(navigator.known())
}

// spec AGPLAY-6.1, AGPLAY-6.2, AGPLAY-6.3: the player finds the exit at the far end of a level that it
// has not seen, over a gap, through a pool and up a lift, and the level's end is the answer, with the
// digest, the game paused, in Quake and Hexen II
#[test]
fn the_player_finds_the_exit_of_a_level() {
    let leaves = |spec: &HostSpec| spec.game != GameKind::QuakeWorld;
    for spec in COURSES.into_iter().filter(leaves) {
        let game = spec.game;
        let mut host = on_map(
            spec,
            "course",
            &with_exit(course(), [1216.0, 1280.0], 128.0),
        );
        let mut ended = found(&mut host);
        // It looks into the pit too, which has no way out.
        if ended["end"] == "no_route" {
            host.call("console", &json!({ "command": "kill" }));
            ended = found(&mut host);
        }
        assert_eq!(ended["end"], "level_end", "{game:?}: {ended}");
        assert_eq!(ended["state"]["player"], "intermission", "{game:?}");
        let origin = host.origin();
        assert!(origin[0] > 1180.0, "{game:?}: {origin:?}");
        host.frame();
        assert_eq!(host.origin(), origin, "{game:?}: the game is paused");
    }
}

// spec AGPLAY-6.2: with no way out from where the player is the answer is `no_route`, once the mind has
// tried again all that it knows
#[test]
fn a_player_with_no_way_out_is_told_so() {
    let mut host = on_map(COURSES[0], "chasm", &chasm());
    let ended = found(&mut host);
    assert_eq!(ended["end"], "no_route", "{ended}");
    assert_eq!(ended["state"]["player"], "alive");
}

// spec AGPLAY-6.4: what the mind has learnt is kept for the next call and with a checkpoint, and
// forgotten when a level loads
#[test]
fn what_the_player_has_seen_is_kept() {
    let mut host = on_map(COURSES[0], "course", &course());
    let at_first = known(&host);
    host.call("find_exit", &json!({ "frames": 200 }));
    let first = known(&host).unwrap();
    host.call("checkpoint", &json!({ "name": "early" }));
    host.call("find_exit", &json!({}));
    let second = known(&host).unwrap();
    assert!(second > first, "{first:?} {second:?}");
    host.call("restore", &json!({ "name": "early" }));
    assert_eq!(known(&host), Some(first));
    host.call("console", &json!({ "command": "map course" }));
    super::advanced_state(&mut host, 72);
    assert_eq!(known(&host), at_first);
}

// spec AGPLAY-6.1: frames out of range, a search while another runs, and one in QuakeWorld are refused
#[test]
fn a_search_that_cannot_run_is_refused() {
    let mut host = on_map(COURSES[0], "course", &course());
    let mut refused = |params: Value| {
        let answer = host
            .world
            .level
            .game
            .call(&Id::Number(1), "find_exit", &params);
        let Answer::Now(Err(error)) = answer else {
            panic!("{params} was not refused");
        };
        error.code
    };
    for frames in [json!(0), json!(721), json!("ten")] {
        assert_eq!(
            refused(json!({ "frames": frames })),
            ErrorCode::InvalidParams
        );
    }
    let asked = host
        .world
        .level
        .game
        .call(&Id::Number(2), "find_exit", &json!({ "frames": 9 }));
    assert!(matches!(asked, Answer::Later));
    let again = host
        .world
        .level
        .game
        .call(&Id::Number(3), "find_exit", &json!({}));
    assert!(matches!(again, Answer::Now(Err(_))));
    let quakeworld = COURSES
        .into_iter()
        .find(|spec| spec.game == GameKind::QuakeWorld)
        .unwrap();
    let mut host = on_map(quakeworld, "course", &course());
    let answer = host
        .world
        .level
        .game
        .call(&Id::Number(4), "find_exit", &json!({}));
    let Answer::Now(Err(error)) = answer else {
        panic!("QuakeWorld was not refused");
    };
    assert_eq!(error.code, ErrorCode::Unsupported);
}
