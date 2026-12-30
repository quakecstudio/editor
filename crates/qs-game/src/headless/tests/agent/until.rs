// SPDX-License-Identifier: GPL-3.0-or-later

//! `advance`'s conditions and the checkpoints through the headless host's own loop
//! (AGPLAY-3), in Quake, QuakeWorld and Hexen II.

use qc_progs::Game as GameKind;
use serde_json::{Value, json};

use super::{Host, HostSpec, advanced_state, settled_as, state};

/// The QuakeC the conditions wait on: each entity's think comes 0.3 seconds after it spawns,
/// so the condition first holds some frames into an `advance`. `pain` hurts the player every
/// quarter second, `doom` kills it, `ender` writes the game's `svc_intermission`
/// (`$intermission`), `changer` loads the floor again, `vanish` removes itself, `flipper`
/// sets its `frame` to 3 and `speaker` centre-prints to the player.
macro_rules! until_setup {
    ($intermission:literal) => {
        concat!(
            "void(entity e, string m) setmodel = #3;
void(entity e) remove = #15;
void(string s) localcmd = #46;
void(float to, float f) WriteByte = #52;
void(float to, float f) WriteCoord = #56;
void(float to, float f) WriteAngle = #57;
entity the_player;
void() setup = { the_player = self; };
void() pain_think = {
    the_player.dmg_take = 10;
    the_player.dmg_inflictor = self;
    the_player.health = the_player.health - 10;
    self.nextthink = time + 0.25;
};
void() pain = { self.think = pain_think; self.nextthink = time + 0.3; };
void() missile_think = { pain_think(); remove(self); };
void() missile = { self.think = missile_think; self.nextthink = time + 0.3; };
void() slime_think = {
    pain_think();
    the_player.dmg_inflictor = world;
    self.nextthink = time + 10;
};
void() slime = { self.think = slime_think; self.nextthink = time + 0.3; };
void() doom_think = { the_player.health = 0; };
void() doom = { self.think = doom_think; self.nextthink = time + 0.3; };
void() ender_think = { ",
            $intermission,
            " };
void() ender = { self.think = ender_think; self.nextthink = time + 0.3; };
void() changer_think = { localcmd(\"map floor\\n\"); };
void() changer = { self.think = changer_think; self.nextthink = time + 0.3; };
void() vanish_think = { remove(self); };
void() vanish = { self.think = vanish_think; self.nextthink = time + 0.3; };
void() flipper_think = { self.frame = 3; };
void() flipper = { self.think = flipper_think; self.nextthink = time + 0.3; };
void(entity client, string s) centerprint = #73;
void() speaker_think = { centerprint(the_player, \"A rocket should fit\"); };
void() speaker = { self.think = speaker_think; self.nextthink = time + 0.3; };
void() monster_thing = {
    self.solid = 2;
    self.health = 30;
    setmodel(self, \"progs/player.mdl\");
    setorigin(self, self.origin);
};
"
        )
    };
}

/// Each game the conditions and checkpoints are tested in, with its name.
const GAMES: [(&str, HostSpec); 3] = [
    (
        "quake",
        HostSpec {
            game: GameKind::Quake,
            pack: None,
            listen: None,
            setup: until_setup!("WriteByte(2, 30);"),
            ..HostSpec::QUAKE
        },
    ),
    (
        "quakeworld",
        HostSpec {
            game: GameKind::QuakeWorld,
            pack: None,
            listen: None,
            setup: until_setup!(
                "WriteByte(2, 30); WriteCoord(2, 0); WriteCoord(2, 0); WriteCoord(2, 0);
    WriteAngle(2, 0); WriteAngle(2, 0); WriteAngle(2, 0);"
            ),
            ..HostSpec::QUAKE
        },
    ),
    (
        "hexen2",
        HostSpec {
            game: GameKind::Hexen2,
            pack: None,
            listen: None,
            setup: until_setup!("WriteByte(2, 30); WriteByte(2, 1);"),
            ..HostSpec::QUAKE
        },
    ),
];

/// The most frames an `advance` runs.
const MOST_FRAMES: u32 = 720;

/// An entity of `classname` spawned at `origin`, and its edict.
fn spawned(host: &mut Host, classname: &str, origin: [f32; 3]) -> usize {
    let [x, y, z] = origin;
    let keyvalues = json!([{ "key": "origin", "value": format!("{x} {y} {z}") }]);
    let params = json!({ "classname": classname, "keyvalues": keyvalues });
    let (result, _) = host.call("entity/spawn", &params);
    usize::try_from(result["edict"].as_u64().unwrap()).unwrap()
}

/// How a condition is tested: what is set up before the `advance`, giving the condition, and
/// whether it holds in a host.
struct Case {
    prepare: fn(&mut Host) -> Value,
    holds: fn(&mut Host, &Value) -> bool,
}

/// An `advance` of `case`'s condition, as `prepare` sets it up in a settled host of `spec`, ends
/// on the frame it first holds: answered with its `on` and its place, and in a second host the
/// same frames but the last leave it not holding, and the last makes it hold. Returns the
/// frames it ran.
fn first_holds(name: &str, spec: HostSpec, case: &Case) -> u64 {
    let mut host = settled_as(spec);
    let condition = (case.prepare)(&mut host);
    let until = json!([condition]);
    let (ended, _) = host.call("advance", &json!({ "frames": MOST_FRAMES, "until": until }));
    assert_eq!(ended["end"], condition["on"], "{name}: {ended}");
    assert_eq!(ended["met"], 0, "{name}");
    let frames = ended["frames"].as_u64().unwrap();
    assert!(frames > 1, "{name}: {condition} held in the first frame");

    let mut again = settled_as(spec);
    (case.prepare)(&mut again);
    let before = advanced_state(&mut again, u32::try_from(frames - 1).unwrap());
    assert!(
        !(case.holds)(&mut again, &condition),
        "{name}: {condition} held a frame early: {before}"
    );
    // The frame a death holds on ends an advance with no `until` too (AGPLAY-3.10).
    let (on, _) = again.call("advance", &json!({ "frames": 1 }));
    assert!(
        (case.holds)(&mut again, &condition),
        "{name}: {condition} did not hold: {on}"
    );
    frames
}

/// The player's distance to `point`.
fn away(host: &Host, point: [f32; 3]) -> f32 {
    let origin = host.origin();
    origin
        .iter()
        .zip(point)
        .map(|(a, b)| (a - b) * (a - b))
        .sum::<f32>()
        .sqrt()
}

/// A point three numbers name.
fn point(value: &Value) -> [f32; 3] {
    let axes: Vec<f32> = value
        .as_array()
        .unwrap()
        .iter()
        .map(|axis| axis.as_f64().unwrap() as f32)
        .collect();
    [axes[0], axes[1], axes[2]]
}

/// Whether edict `edict` of `host` is in use.
fn in_use(host: &Host, edict: &Value) -> bool {
    let edict = usize::try_from(edict.as_u64().unwrap()).unwrap();
    host.world.level.game.world().in_use(edict)
}

/// The float field `name` of edict `edict`.
fn float_field(host: &Host, edict: &Value, name: &str) -> f32 {
    let edict = usize::try_from(edict.as_u64().unwrap()).unwrap();
    let game = &host.world.level.game;
    let progs = qc_progs::Progs::read_with(game.progs(), game.read_options()).unwrap();
    match game.world().edict_field(&progs, edict, name) {
        Some(qs_sim::QcValue::Float(f)) => f,
        other => panic!("{name} is {other:?}"),
    }
}

// spec AGPLAY-3.2, AGPLAY-3.3: an advance until `death` ends on the frame the digest first says
// dead, in Quake, QuakeWorld and Hexen II
#[test]
fn until_death_stops_on_the_frame_the_player_dies() {
    let case = Case {
        prepare: |host| {
            spawned(host, "doom", [0.0; 3]);
            json!({ "on": "death" })
        },
        holds: |host, _| state(host)["player"] == "dead",
    };
    for (name, spec) in GAMES {
        first_holds(name, spec, &case);
    }
}

// spec AGPLAY-3.10: an advance with no `until` ends `death` on the frame the player dies, and the
// button held is let go, so it does not go on into a respawn, in Quake, QuakeWorld and Hexen II
#[test]
fn an_advance_ends_when_the_player_dies() {
    for (name, spec) in GAMES {
        let mut host = settled_as(spec);
        spawned(&mut host, "doom", [0.0; 3]);
        host.call("input", &json!({ "buttons": ["jump"] }));
        let (ended, _) = host.call("advance", &json!({ "frames": MOST_FRAMES }));
        assert_eq!(ended["end"], "death", "{name}: {ended}");
        assert_eq!(ended.get("met"), None, "{name}: {ended}");
        assert!(
            ended["frames"].as_u64().unwrap() < u64::from(MOST_FRAMES),
            "{name}"
        );
        assert_eq!(ended["state"]["player"], "dead", "{name}: {ended}");
        // QuakeWorld's server reads the client's moves some frames late.
        advanced_state(&mut host, 20);
        assert_eq!(
            float_field(&host, &json!(1), "button2"),
            0.0,
            "{name}: jump still held"
        );
        // Dead from the start, a second advance runs its frames.
        let (rest, _) = host.call("advance", &json!({ "frames": 10 }));
        assert_eq!(rest["end"], "done", "{name}: {rest}");
    }
}

// spec AGPLAY-2.12: a centre print is in the digest's heard once, in the first digest after the
// client read it, and not in the next, in Quake, QuakeWorld and Hexen II
#[test]
fn a_centre_print_is_heard_once() {
    for (name, spec) in GAMES {
        let mut host = settled_as(spec);
        let quiet = state(&mut host);
        assert_eq!(quiet["heard"], json!([]), "{name}: {quiet}");
        spawned(&mut host, "speaker", [0.0; 3]);
        let heard = advanced_state(&mut host, 72);
        let line = json!({ "shown": "centre", "text": "A rocket should fit" });
        assert_eq!(heard["heard"], json!([line]), "{name}: {heard}");
        let again = state(&mut host);
        assert_eq!(again["heard"], json!([]), "{name}: {again}");
    }
}

// spec AGPLAY-2.14: the damage read is in the digest's hurt once, with the damage its health
// took and the point it came from, the entity that dealt it, in Quake, QuakeWorld and Hexen II
#[test]
fn damage_is_heard_with_where_it_came_from() {
    for (name, spec) in GAMES {
        let mut host = settled_as(spec);
        assert_eq!(state(&mut host)["hurt"], json!([]), "{name}");
        spawned(&mut host, "pain", [64.0, 32.0, 24.0]);
        let until = json!([{ "on": "damage" }]);
        let (ended, _) = host.call("advance", &json!({ "frames": MOST_FRAMES, "until": until }));
        let hurt = &ended["state"]["hurt"];
        assert_eq!(hurt.as_array().map(Vec::len), Some(1), "{name}: {ended}");
        assert_eq!(hurt[0]["from"], json!([64.0, 32.0, 24.0]), "{name}: {hurt}");
        assert_eq!(hurt[0]["blood"], 10, "{name}: {hurt}");
        assert!(
            hurt[0]["distance"].as_f64().unwrap() > 0.0,
            "{name}: {hurt}"
        );
        assert_eq!(state(&mut host)["hurt"], json!([]), "{name}");
    }
}

// spec AGPLAY-2.14: a hit by a missile the game removes as it hits, and one by the world, has null
// `from` and `distance`, not the world's origin svc_damage gives, in Quake, QuakeWorld and Hexen II
#[test]
fn damage_from_a_place_not_known_says_so() {
    for (name, spec) in GAMES {
        for inflictor in ["missile", "slime"] {
            let mut host = settled_as(spec);
            spawned(&mut host, inflictor, [64.0, 32.0, 24.0]);
            let until = json!([{ "on": "damage" }]);
            let (ended, _) =
                host.call("advance", &json!({ "frames": MOST_FRAMES, "until": until }));
            let hurt = json!([{ "armor": 0, "blood": 10, "from": null, "distance": null }]);
            assert_eq!(ended["state"]["hurt"], hurt, "{name} {inflictor}");
        }
    }
}

// spec AGPLAY-3.3: an advance until `damage` ends on the frame the player's client reads a
// svc_damage, in each game
#[test]
fn until_damage_stops_on_the_frame_the_client_reads_damage() {
    let case = Case {
        prepare: |host| {
            spawned(host, "pain", [0.0; 3]);
            json!({ "on": "damage" })
        },
        holds: |host, _| host.world.level.client.damage_read() != 0,
    };
    for (name, spec) in GAMES {
        first_holds(name, spec, &case);
    }
}

// spec AGPLAY-3.3: an advance until `level_end` ends on the frame the client shows the level's
// end, in each game
#[test]
fn until_level_end_stops_on_the_frame_the_intermission_shows() {
    let case = Case {
        prepare: |host| {
            spawned(host, "ender", [0.0; 3]);
            json!({ "on": "level_end" })
        },
        holds: |host, _| state(host)["player"] == "intermission",
    };
    for (name, spec) in GAMES {
        first_holds(name, spec, &case);
    }
}

// spec AGPLAY-3.3: an advance until `level_change` ends on the frame a level loads, answered
// with the new level's digest, the client loading, in each game
#[test]
fn until_level_change_stops_on_the_frame_the_level_loads() {
    let case = Case {
        prepare: |host| {
            spawned(host, "changer", [0.0; 3]);
            json!({ "on": "level_change" })
        },
        holds: |host, _| state(host)["player"] == "loading",
    };
    for (name, spec) in GAMES {
        let mut host = settled_as(spec);
        (case.prepare)(&mut host);
        let until = json!([{ "on": "level_change" }]);
        let (ended, _) = host.call("advance", &json!({ "frames": MOST_FRAMES, "until": until }));
        assert_eq!(ended["end"], "level_change", "{name}: {ended}");
        assert_eq!(ended["state"]["player"], "loading", "{name}: {ended}");
        first_holds(name, spec, &case);
    }
}

// spec AGPLAY-3.4: an advance until `near` a point or an edict's box ends on the frame the
// walking player first comes within the distance, in each game
#[test]
fn until_near_stops_on_the_frame_the_player_comes_within_the_distance() {
    let to_point = Case {
        prepare: |host| {
            let [x, y, z] = host.origin();
            host.call(
                "input",
                &json!({ "buttons": ["forward"], "turn": { "to": [0, 0] } }),
            );
            json!({ "on": "near", "point": [x + 100.0, y, z], "distance": 8 })
        },
        holds: |host, condition| {
            away(host, point(&condition["point"])) <= condition["distance"].as_f64().unwrap() as f32
        },
    };
    let to_edict = Case {
        prepare: |host| {
            let [x, y, z] = host.origin();
            let edict = spawned(host, "monster_thing", [x + 150.0, y, z]);
            host.call(
                "input",
                &json!({ "buttons": ["forward"], "turn": { "to": [0, 0] } }),
            );
            json!({ "on": "near", "edict": edict, "distance": 40 })
        },
        holds: |host, condition| {
            let edict = usize::try_from(condition["edict"].as_u64().unwrap()).unwrap();
            let game = &host.world.level.game;
            let progs = qc_progs::Progs::read_with(game.progs(), game.read_options()).unwrap();
            let corner = |name| match game.world().edict_field(&progs, edict, name) {
                Some(qs_sim::QcValue::Vector(v)) => v,
                other => panic!("{name} is {other:?}"),
            };
            let (low, high) = (corner("absmin"), corner("absmax"));
            let nearest = [0, 1, 2].map(|axis| host.origin()[axis].clamp(low[axis], high[axis]));
            away(host, nearest) <= 40.0
        },
    };
    for (name, spec) in GAMES {
        first_holds(name, spec, &to_point);
        first_holds(name, spec, &to_edict);
    }
}

// spec AGPLAY-3.4: an advance until an edict is `removed` ends on the frame it is freed, and
// until a `field` holds a value on the frame it first does, in each game
#[test]
fn until_removed_and_field_stop_on_the_frame_they_first_hold() {
    let removed = Case {
        prepare: |host| {
            let edict = spawned(host, "vanish", [0.0, 0.0, 64.0]);
            json!({ "on": "removed", "edict": edict })
        },
        holds: |host, condition| !in_use(host, &condition["edict"]),
    };
    let field = Case {
        prepare: |host| {
            let edict = spawned(host, "flipper", [0.0, 0.0, 64.0]);
            json!({ "on": "field", "edict": edict, "field": "frame", "value": 3 })
        },
        holds: |host, condition| float_field(host, &condition["edict"], "frame") == 3.0,
    };
    for (name, spec) in GAMES {
        first_holds(name, spec, &removed);
        first_holds(name, spec, &field);
    }
}

// spec AGPLAY-3.2: with none of its conditions holding an advance runs every frame asked for
// and ends `done`; of two that hold on the same frame the first listed ends it; a condition
// that holds on the last frame asked for ends it rather than `done`
#[test]
fn the_first_condition_listed_ends_the_advance_and_none_runs_every_frame() {
    for (name, spec) in GAMES {
        let mut host = settled_as(spec);
        let until = json!([{ "on": "death" }, { "on": "removed", "edict": 1 }]);
        let (ended, _) = host.call("advance", &json!({ "frames": 10, "until": until }));
        assert_eq!(ended["end"], "done", "{name}: {ended}");
        assert_eq!(ended["frames"], 10);
        assert!(ended.get("met").is_none());

        let mut host = settled_as(spec);
        let doom = spawned(&mut host, "doom", [0.0; 3]);
        let until = json!([
            { "on": "field", "edict": doom, "field": "frame", "value": 7 },
            { "on": "death" },
            { "on": "death" },
        ]);
        let (ended, _) = host.call("advance", &json!({ "frames": MOST_FRAMES, "until": until }));
        assert_eq!(ended["end"], "death", "{name}: {ended}");
        assert_eq!(ended["met"], 1, "{name}");
        let frames = ended["frames"].as_u64().unwrap();

        let mut host = settled_as(spec);
        spawned(&mut host, "doom", [0.0; 3]);
        let until = json!([{ "on": "death" }]);
        let (ended, _) = host.call("advance", &json!({ "frames": frames, "until": until }));
        assert_eq!(
            ended["end"], "death",
            "{name}: the last frame asked for: {ended}"
        );
        assert_eq!(ended["frames"], frames);
    }
}

/// The origins and digests of a script of `input` and `advance` calls: walk, turn, fire.
fn played(host: &mut Host) -> (Vec<[f32; 3]>, Vec<Value>) {
    let mut origins = Vec::new();
    let mut digests = Vec::new();
    let script = [
        (json!({ "buttons": ["forward"] }), 20),
        (
            json!({ "buttons": ["forward", "moveleft"], "turn": { "by": [0, 30] } }),
            15,
        ),
        (json!({ "buttons": ["jump"] }), 10),
        (json!({ "buttons": [] }), 12),
    ];
    for (input, frames) in script {
        host.call("input", &input);
        let (ended, moved) = host.call("advance", &json!({ "frames": frames }));
        origins.extend(moved);
        digests.push(ended);
    }
    (origins, digests)
}

// spec AGPLAY-3.5, AGPLAY-3.6, AGPLAY-3.7: a checkpoint put back runs the next frames as the game
// ran from it, the same calls giving the same origins and digests frame for frame, and
// `restore` answers with the digest the game had at the checkpoint, in each game
#[test]
fn a_restored_checkpoint_runs_the_next_frames_as_the_game_did() {
    for (name, spec) in GAMES {
        let mut host = settled_as(spec);
        spawned(&mut host, "pain", [0.0; 3]);
        host.call("input", &json!({ "buttons": ["forward"] }));
        let (kept, _) = host.call("checkpoint", &json!({ "name": "start" }));
        assert_eq!(kept["name"], "start", "{name}");
        assert_eq!(kept["map"], "floor", "{name}");
        let at_checkpoint = state(&mut host);
        let first = played(&mut host);
        let (restored, _) = host.call("restore", &json!({ "name": "start" }));
        assert_eq!(restored, at_checkpoint, "{name}");
        assert!(host.world.level.game.paused(), "{name}");
        let second = played(&mut host);
        assert_eq!(first.0, second.0, "{name}: the origins");
        assert_eq!(first.1, second.1, "{name}: the digests");
        let (again, _) = host.call("restore", &json!({ "name": "start" }));
        assert_eq!(
            again, at_checkpoint,
            "{name}: a copy is kept after it is put back"
        );
    }
}

// spec AGPLAY-3.6, AGPLAY-3.8: a copy of another level has its level loaded and is put back
// there, and copies are kept across levels, in each game
#[test]
fn a_checkpoint_of_another_level_loads_it_first() {
    for (name, spec) in GAMES {
        let mut host = settled_as(spec);
        host.call("checkpoint", &json!({ "name": "floor" }));
        let at_checkpoint = state(&mut host);
        host.call("console", &json!({ "command": "map floor2" }));
        let loaded = advanced_state(&mut host, 72);
        assert_eq!(loaded["level"]["map"], "floor2", "{name}: {loaded}");
        let (mut restored, _) = host.call("restore", &json!({ "name": "floor" }));
        // What was heard depends on when each digest was asked for, not on the game.
        let mut at_checkpoint = at_checkpoint;
        for digest in [&mut restored, &mut at_checkpoint] {
            digest.as_object_mut().unwrap().remove("heard");
        }
        assert_eq!(restored, at_checkpoint, "{name}");
        assert_eq!(host.world.level.game.world().map(), "floor", "{name}");
        let after = advanced_state(&mut host, 10);
        assert_eq!(after["player"], "alive", "{name}: {after}");
    }
}

// spec AGPLAY-3.8: a `reload` drops the copies, since a copy's world runs the progs it was made
// with
#[test]
fn a_reload_drops_the_checkpoints() {
    drops_the_checkpoints("reload", &json!({}));
}

// spec AGPLAY-3.12: a `map/swap` drops the copies, whose minds know the build they were made in
#[test]
fn a_swap_drops_the_checkpoints() {
    let swap = json!({ "bsp": "maps/floor.bsp", "models": [] });
    drops_the_checkpoints("map/swap", &swap);
}

/// Asserts that a checkpoint is gone once `method` was called with `params`.
fn drops_the_checkpoints(method: &str, params: &Value) {
    let (name, spec) = GAMES[0];
    let mut host = settled_as(spec);
    host.call("checkpoint", &json!({ "name": "a" }));
    host.call(method, params);
    let id = qs_bridge::Id::Number(999);
    let answer = qs_bridge::Host::call(
        &mut host.world.level.game,
        &id,
        "restore",
        &json!({ "name": "a" }),
    );
    let qs_bridge::Answer::Now(Err(error)) = answer else {
        panic!("{name}: restore of a dropped copy was not refused");
    };
    assert_eq!(error.code, qs_bridge::ErrorCode::InvalidParams);
}

// spec AGPLAY-3.6: a copy whose level does not load is answered with -32603 in the host frame
// after its level was asked for, and what was asked after it is answered
#[test]
fn a_restore_whose_level_does_not_load_is_refused() {
    let (_, spec) = GAMES[0];
    let mut host = settled_as(spec);
    host.call("checkpoint", &json!({ "name": "floor" }));
    host.call("console", &json!({ "command": "map floor2" }));
    let loaded = advanced_state(&mut host, 72);
    assert_eq!(loaded["level"]["map"], "floor2", "{loaded}");
    std::fs::remove_file(host._install.0.join("id1/maps/floor.bsp")).unwrap();
    let id = qs_bridge::Id::Number(9001);
    let asked = qs_bridge::Host::call(
        &mut host.world.level.game,
        &id,
        "restore",
        &json!({ "name": "floor" }),
    );
    assert!(matches!(asked, qs_bridge::Answer::Later));
    let mut refused = None;
    for _ in 0..3 {
        host.frame();
        let responses = host.world.level.game.take_responses();
        if let Some((_, outcome)) = responses.into_iter().find(|(answered, _)| *answered == id) {
            refused = Some(outcome);
            break;
        }
    }
    let error = refused.unwrap().unwrap_err();
    assert_eq!(error.code, qs_bridge::ErrorCode::InternalError);
    assert_eq!(state(&mut host)["level"]["map"], "floor2");
}
