// SPDX-License-Identifier: GPL-3.0-or-later

//! The sounds the player hears (AGPLAY-2.16, AGPLAY-3.11, AGPLAY-4.20), in Quake, QuakeWorld and
//! Hexen II, in the rooms of the view's tests: a monster out of sight behind the player wakes 0.3
//! seconds after it spawns.

use qc_progs::Game as GameKind;
use serde_json::{Value, json};

use super::goto::spawned;
use super::view::{GAMES, in_rooms, state};
use super::{Host, HostSpec, advanced_state};

/// Behind the player, who starts at `-448 0 24` looking along x, and to its left.
const BEHIND_LEFT: [f32; 3] = [-480.0, 160.0, 24.0];
/// Behind the player and to its right.
const BEHIND_RIGHT: [f32; 3] = [-480.0, -160.0, 24.0];
/// In the far room, past where a sound of attenuation 3 is heard.
const FAR: [f32; 3] = [256.0, 0.0, 24.0];
/// More frames than a sound 0.3 seconds away takes to be read.
const WAIT: u32 = 72;

/// The rooms in single player, whose foes are the monsters; QuakeWorld's server plays
/// deathmatch unless told otherwise.
fn single_player(spec: HostSpec) -> Host {
    let mut host = in_rooms(spec);
    if spec.game == GameKind::QuakeWorld {
        host.call("console", &json!({ "command": "deathmatch 0" }));
        host.call("console", &json!({ "command": "map rooms" }));
        advanced_state(&mut host, WAIT);
    }
    state(&mut host, None);
    host
}

// spec AGPLAY-2.16: a monster's sound behind the player is listed once, in the first digest
// after it, with its name, edict, origin and distance, louder on the side it is on; one too far to
// hear is not listed; the player's own is as loud on both sides, in each game
#[test]
fn the_sounds_the_player_hears_are_listed_once() {
    for spec in GAMES {
        let game = spec.game;
        for (at, louder, softer) in [
            (BEHIND_LEFT, "left", "right"),
            (BEHIND_RIGHT, "right", "left"),
        ] {
            let mut host = single_player(spec);
            let waker = spawned(&mut host, "waker", at);
            let heard = advanced_state(&mut host, WAIT);
            let sounds = heard["sounds"].as_array().unwrap();
            assert_eq!(sounds.len(), 1, "{game:?}: {heard}");
            let sound = &sounds[0];
            assert_eq!(sound["name"], "ogre/ogwake.wav", "{game:?}");
            assert_eq!(sound["edict"], json!(waker), "{game:?}");
            // A sound starts at the middle of its entity's box, which Hexen II's model sets.
            for (axis, at) in at.iter().take(2).enumerate() {
                let off = sound["origin"][axis].as_f64().unwrap() - f64::from(*at);
                assert!(off.abs() <= 16.0, "{game:?}: {sound}");
            }
            let away = sound["distance"].as_f64().unwrap();
            assert!((160.0..170.0).contains(&away), "{game:?}: {sound}");
            assert!(
                sound[louder].as_i64().unwrap() > sound[softer].as_i64().unwrap(),
                "{game:?}: {sound}"
            );
            assert_eq!(state(&mut host, None)["sounds"], json!([]), "{game:?}");
        }
        let mut host = single_player(spec);
        spawned(&mut host, "whisperer", FAR);
        let far = advanced_state(&mut host, WAIT);
        assert_eq!(far["sounds"], json!([]), "{game:?}: too far to hear");
        spawned(&mut host, "shooter", FAR);
        let own = advanced_state(&mut host, WAIT);
        let sound = &own["sounds"][0];
        assert_eq!(sound["edict"], 1, "{game:?}: {own}");
        assert_eq!(sound["left"], 255, "{game:?}: {sound}");
        assert_eq!(sound["right"], 255, "{game:?}: {sound}");
    }
}

// spec AGPLAY-2.17: a restore's digest gives only what no digest had given when the checkpoint
// was made: not a sound given before it, and again one first heard after it, in each game
#[test]
fn a_restore_gives_no_sound_given_before_its_checkpoint() {
    for spec in GAMES {
        let game = spec.game;
        let mut host = single_player(spec);
        spawned(&mut host, "waker", BEHIND_LEFT);
        assert_eq!(
            advanced_state(&mut host, WAIT)["sounds"]
                .as_array()
                .map(Vec::len),
            Some(1)
        );
        spawned(&mut host, "waker", BEHIND_RIGHT);
        host.call("checkpoint", &json!({ "name": "quiet" }));
        let first = advanced_state(&mut host, WAIT);
        let (restored, _) = host.call("restore", &json!({ "name": "quiet" }));
        assert_eq!(restored["sounds"], json!([]), "{game:?}: {restored}");
        let again = advanced_state(&mut host, WAIT);
        assert_eq!(first["sounds"], again["sounds"], "{game:?}");
        assert_eq!(
            first["sounds"].as_array().map(Vec::len),
            Some(1),
            "{game:?}"
        );
    }
}

/// How an `advance` until `sound` ends with an entity of `classname` behind the player.
fn waited(spec: HostSpec, classname: &str) -> Value {
    let mut host = single_player(spec);
    spawned(&mut host, classname, BEHIND_LEFT);
    let until = json!([{ "on": "sound" }]);
    host.call("advance", &json!({ "frames": WAIT, "until": until }))
        .0
}

// spec AGPLAY-3.11: an advance until `sound` ends on the frame a monster behind the player makes
// its sound, not on a sound of the player's own or of what is no foe, in each game
#[test]
fn until_sound_stops_on_the_frame_a_foe_is_heard() {
    for spec in GAMES {
        let game = spec.game;
        let ended = waited(spec, "waker");
        assert_eq!(ended["end"], "sound", "{game:?}: {ended}");
        assert_eq!(ended["met"], 0, "{game:?}");
        assert_eq!(
            ended["state"]["sounds"].as_array().map(Vec::len),
            Some(1),
            "{game:?}: {ended}"
        );
        let frames = ended["frames"].as_u64().unwrap();
        assert!((20..40).contains(&frames), "{game:?}: {frames}");
        // A frame fewer hears nothing.
        let mut host = single_player(spec);
        spawned(&mut host, "waker", BEHIND_LEFT);
        let before = advanced_state(&mut host, u32::try_from(frames - 1).unwrap());
        assert_eq!(before["sounds"], json!([]), "{game:?}");
        for other in ["knocker", "shooter"] {
            let ended = waited(spec, other);
            assert_eq!(ended["end"], "done", "{game:?}: {other}: {ended}");
            let heard = ended["state"]["sounds"].as_array().map(Vec::len);
            assert_eq!(heard, Some(1), "{game:?}: {other}: {ended}");
        }
    }
}

// spec AGPLAY-4.20: a walk ends `sound` as a monster behind the player makes its sound, and goes
// on to its place past a sound of the player's own, of what is no foe, or of a monster it sees,
// in each game
#[test]
fn a_walk_ends_on_the_sound_of_a_foe_out_of_sight() {
    for spec in GAMES {
        let game = spec.game;
        let walked = |classname: &str, at: [f32; 3]| {
            let mut host = single_player(spec);
            spawned(&mut host, classname, at);
            // The client is sent it, and the digest lists what the player sees.
            advanced_state(&mut host, 12);
            state(&mut host, None);
            host.call("goto", &json!({ "point": [-64.0, 128.0, 24.0] }))
                .0
        };
        let heard = walked("waker", BEHIND_LEFT);
        assert_eq!(heard["end"], "sound", "{game:?}: {heard}");
        assert!(
            heard["route"]["left"].as_f64().unwrap() > 64.0,
            "{game:?}: {heard}"
        );
        for (classname, at) in [
            ("knocker", BEHIND_LEFT),
            ("shooter", FAR),
            ("waker", [-64.0, -100.0, 24.0]),
        ] {
            let passed = walked(classname, at);
            assert_ne!(passed["end"], "sound", "{game:?}: {classname}: {passed}");
            let heard = passed["state"]["sounds"].as_array().map(Vec::len);
            assert_eq!(heard, Some(1), "{game:?}: {classname}: {passed}");
        }
    }
}

// spec AGPLAY-4.20: a monster out of sight that growls on and on ends a walk once where it is
// first heard and once as it is first heard within 256 units, and no other; a restore forgets what
// was told since its checkpoint, in each game
#[test]
fn a_foe_told_ends_no_walk_again_until_it_is_near() {
    for spec in GAMES {
        let game = spec.game;
        let mut host = single_player(spec);
        // In the far room behind the wall, over 256 from the first place and under it from the
        // second.
        spawned(&mut host, "growler", [40.0, 220.0, 24.0]);
        let walks = |host: &mut Host, point: [f32; 3]| {
            (0..8)
                .map(|_| host.call("goto", &json!({ "point": point })).0["end"].clone())
                .take_while(|end| end != "arrived")
                .collect::<Vec<_>>()
        };
        host.call("checkpoint", &json!({ "name": "unheard" }));
        let (far, near) = ([-240.0, 128.0, 24.0], [-64.0, 200.0, 24.0]);
        assert_eq!(walks(&mut host, far), ["sound"], "{game:?}");
        assert_eq!(walks(&mut host, near), ["sound"], "{game:?}");
        assert!(walks(&mut host, far).is_empty(), "{game:?}");
        assert!(walks(&mut host, near).is_empty(), "{game:?}");
        host.call("restore", &json!({ "name": "unheard" }));
        assert_eq!(walks(&mut host, far), ["sound"], "{game:?}: restored");
    }
}
