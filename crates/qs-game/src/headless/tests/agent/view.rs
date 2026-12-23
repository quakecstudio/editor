// SPDX-License-Identifier: GPL-3.0-or-later

//! What the player sees (AGPLAY-5), in Quake, QuakeWorld and Hexen II, in two rooms joined by a
//! doorway a door closes until it takes itself away, with pools of water, lava and teleport
//! surface in the first room and slime in the second. Across the first room runs a curb lower
//! than the player's eye and higher than their feet, and from its north wall a pillar casts a
//! shadow no line along the room's middle would.

use qs_units::{DBounds, DVec3};
use std::collections::BTreeSet;

use qc_progs::Game as GameKind;
use qs_bridge::check_schema;
use qs_bsp::BspFormat;
use qs_map::{Brush, MapFile};
use qs_wad::write::WadBuilder;
use serde_json::{Value, json};

use super::goto::{SENDS, cuboid, entity, spawned, surface};
use super::{Host, HostSpec, advanced_state, settled_as};

/// The player put in the first room, with `$player` run as it is, a monster, a ledge, a mark that
/// takes damage and is no foe, and the door, which takes itself away 2 seconds after it spawns;
/// each frame the player holds attack, a line from its gun, 16 above its origin, along its
/// `v_angle` counts in `struck` whether it meets something that takes damage, as id's
/// `FireBullets` (`weapons.qc`) traces a shot.
macro_rules! rooms_setup {
    ($player:literal) => {
        concat!(
            "\
void(entity e, string m) setmodel = #3;
void(entity e) remove = #15;
void(vector ang) makevectors = #1;
void(vector v1, vector v2, float nomonsters, entity forent) traceline = #16;
.float struck;
void() PlayerPostThink = {
    if (!self.button0)
        return;
    makevectors(self.v_angle);
    traceline(self.origin + '0 0 16', self.origin + '0 0 16' + v_forward * 2048, 0, self);
    if (trace_ent.takedamage)
        self.struck = self.struck + 1;
};
void() ghost = {
    self.solid = 2;
    self.health = 30;
    self.takedamage = 1;
    self.flags = 32;
    setsize(self, '-16 -16 -24', '16 16 32');
    setorigin(self, self.origin);
};
void() mark = {
    self.solid = 2;
    self.takedamage = 1;
    setmodel(self, \"progs/player.mdl\");
    setsize(self, '-2 -2 -2', '2 2 2');
    setorigin(self, self.origin);
};
void() setup = { setorigin(self, '-448 0 24'); ",
            $player,
            " };
void() door_gone = { remove(self); };
void() monster_thing = {
    self.solid = 2;
    self.health = 30;
    self.takedamage = 1;
    self.flags = 32;
    setmodel(self, \"progs/player.mdl\");
    setorigin(self, self.origin);
};
void() downed = { monster_thing(); self.solid = 0; };
void() hidden_mark = { mark(); self.modelindex = 0; self.model = \"\"; };
void(entity e, float chan, string samp, float vol, float atten) sound = #8;
entity(entity e) nextent = #47;
void() wakes = { sound(self, 2, \"ogre/ogwake.wav\", 1, 1); };
void() whispers = { sound(self, 2, \"ogre/ogwake.wav\", 1, 3); };
void() shoots = { sound(nextent(world), 1, \"ogre/ogwake.wav\", 1, 1); };
void() waker = { monster_thing(); self.think = wakes; self.nextthink = time + 0.3; };
void() growls = { wakes(); self.nextthink = time + 0.3; };
void() growler = { monster_thing(); self.think = growls; self.nextthink = time + 0.3; };
void() whisperer = { monster_thing(); self.think = whispers; self.nextthink = time + 0.3; };
void() knocker = { mark(); self.think = wakes; self.nextthink = time + 0.3; };
void() shooter = { self.think = shoots; self.nextthink = time + 0.3; };
void() ledge = {
    self.solid = 2;
    setmodel(self, \"progs/player.mdl\");
    setsize(self, '-8 -128 -24', '8 128 17');
    setorigin(self, self.origin);
};
void() door_thing = {
    self.solid = 4;
    self.movetype = 7;
    setmodel(self, self.model);
    self.think = door_gone;
    self.nextthink = self.ltime + 2;
};
"
        )
    };
}

/// The rooms' QuakeC in Quake and QuakeWorld.
const SETUP: &str = rooms_setup!("");

/// The rooms in each game.
pub(super) const GAMES: [HostSpec; 3] = [
    HostSpec {
        game: GameKind::Quake,
        pack: None,
        listen: None,
        setup: SETUP,
    },
    HostSpec {
        game: GameKind::QuakeWorld,
        pack: None,
        listen: None,
        setup: SETUP,
    },
    HostSpec {
        game: GameKind::Hexen2,
        pack: None,
        listen: None,
        // Hexen II's `PutClientInServer` (`client.hc`) gives the player `self.hasted = 1;`, its
        // speed, which the pitch drift's `(cl.v.hasted*cl_forwardspeed.value)-10` reads (H2-25.3).
        setup: rooms_setup!("self.hasted = 1;"),
    },
];

/// The wall between the rooms is from x 0 to 16.
const WALL: f64 = 16.0;
/// The curb across the first room is from x -336 to -320, 12 high.
const CURB: f64 = -320.0;

/// A box of liquid named `texture`, 64 across and 16 high on the floor, centred at `x`, `y`.
fn pool(texture: &str, x: f64, y: f64) -> Brush {
    Brush::cuboid(
        DBounds::new(
            DVec3::new(x - 32.0, y - 32.0, 0.0),
            DVec3::new(x + 32.0, y + 32.0, 16.0),
        ),
        &surface(texture),
    )
    .unwrap()
}

/// The rooms: the first from x -512 to 0, the second from 16 to 528, each 512 wide and 256 high,
/// the doorway 128 wide and 128 high in the middle of the wall, the door in it.
fn rooms() -> MapFile {
    rooms_under(vec![cuboid([-528.0, -272.0, 256.0], [544.0, 272.0, 272.0])])
}

/// The rooms with `over` for their ceiling.
fn rooms_under(over: Vec<Brush>) -> MapFile {
    let (west, east, wide, high, thick) = (-512.0, 528.0, 256.0, 256.0, 16.0);
    let mut brushes = vec![
        cuboid(
            [west - thick, -wide - thick, -thick],
            [east + thick, wide + thick, 0.0],
        ),
        cuboid(
            [west - thick, -wide - thick, 0.0],
            [west, wide + thick, high],
        ),
        cuboid(
            [east, -wide - thick, 0.0],
            [east + thick, wide + thick, high],
        ),
        cuboid([west, -wide - thick, 0.0], [east, -wide, high]),
        cuboid([west, wide, 0.0], [east, wide + thick, high]),
        // The wall, either side of the doorway and above it.
        cuboid([0.0, -wide, 0.0], [WALL, -64.0, high]),
        cuboid([0.0, 64.0, 0.0], [WALL, wide, high]),
        cuboid([0.0, -64.0, 128.0], [WALL, 64.0, high]),
        cuboid([CURB - thick, -wide, 0.0], [CURB, wide, 12.0]),
        // The pillar, whose shadow from the player's start holds the cube from x -256 to -128
        // and y 128 to 256.
        cuboid([-320.0, 32.0, 0.0], [-288.0, wide, high]),
    ];
    brushes.extend(over);
    let mut file = MapFile::new();
    file.push_entity(entity("worldspawn", &[], brushes));
    file.push_entity(entity(
        "func_group",
        &[],
        vec![
            pool("*water1", -384.0, -192.0),
            pool("*lava1", -256.0, -192.0),
            pool("*teleport", -128.0, -192.0),
            pool("*slime0", 384.0, 32.0),
        ],
    ));
    file.push_entity(entity(
        "info_player_start",
        &[("origin", "-448 0 24")],
        Vec::new(),
    ));
    file.push_entity(entity(
        "door_thing",
        &[],
        vec![cuboid([0.0, -64.0, 0.0], [WALL, 64.0, 128.0])],
    ));
    file
}

/// The textures the rooms are painted with.
const TEXTURES: [&str; 5] = ["rock", "*water1", "*lava1", "*teleport", "*slime0"];

/// A WAD of [`TEXTURES`], each a miptex of 16 by 16 (WAD2-3), so the compiled map names them.
fn wad() -> Vec<u8> {
    let mut wad = WadBuilder::new();
    for name in TEXTURES {
        let mut texture = name.as_bytes().to_vec();
        texture.resize(16, 0);
        for value in [16_u32, 16, 40, 40 + 256, 40 + 256 + 64, 40 + 256 + 64 + 16] {
            texture.extend_from_slice(&value.to_le_bytes());
        }
        texture.resize(40 + 256 + 64 + 16 + 4, 1);
        wad.add(name.as_bytes(), qs_wad::WAD_TYP_MIPTEX, texture)
            .unwrap();
    }
    wad.to_bytes().unwrap()
}

/// A settled host of `spec` in the rooms, the door still closed.
pub(super) fn in_rooms(spec: HostSpec) -> Host {
    in_map(spec, &rooms())
}

/// As [`in_rooms`], in `map` in place of the rooms.
fn in_map(spec: HostSpec, map: &MapFile) -> Host {
    let mut host = settled_as(spec);
    let base = match spec.game {
        GameKind::Hexen2 => "data1",
        GameKind::Quake | GameKind::QuakeWorld => "id1",
    };
    std::fs::write(
        host._install.0.join(format!("{base}/maps/rooms.bsp")),
        qs_map_bsp::Compiler::default()
            .for_game(BspFormat::from(spec.game))
            .compile(&map.to_bytes(), Some(&wad()))
            .unwrap()
            .bsp,
    )
    .unwrap();
    host.call("console", &json!({ "command": "map rooms" }));
    advanced_state(&mut host, 72);
    host
}

/// The `state` answer, with its radius when given, checked against its schema, the graph
/// waited for.
pub(super) fn state(host: &mut Host, radius: Option<f64>) -> Value {
    let params = radius.map_or_else(|| json!({}), |radius| json!({ "radius": radius }));
    let id = qs_bridge::Id::Number(8000);
    let asked = qs_bridge::Host::call(&mut host.world.game, &id, "state", &params);
    assert!(matches!(asked, qs_bridge::Answer::Later));
    for _ in 0..4 {
        host.world.answer_play();
        host.world.game.wait_for_bot_graph();
        let responses = host.world.game.take_responses();
        if let Some((_, outcome)) = responses.into_iter().find(|(answered, _)| *answered == id) {
            let digest = outcome.unwrap();
            check_schema("state.result", &digest).unwrap();
            return digest;
        }
    }
    panic!("state was never answered");
}

fn places(digest: &Value) -> Vec<Value> {
    digest["view"]["places"]
        .as_array()
        .unwrap_or_else(|| panic!("no places: {digest}"))
        .clone()
}

fn x(place: &Value) -> f64 {
    place["point"][0].as_f64().unwrap()
}

fn kinds(digest: &Value) -> BTreeSet<String> {
    digest["view"]["surfaces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|surface| surface["kind"].as_str().unwrap().to_owned())
        .collect()
}

// spec AGPLAY-5.1: a digest before the graph is made has a null view, and one after it has a
// view; `state` has the graph made and is answered with a view of places and surfaces, in each
// game
#[test]
fn state_makes_the_graph_and_answers_its_view() {
    for spec in GAMES {
        let mut host = in_rooms(spec);
        // A game with room for bots has the graph made as the level loads (BOT-9.1); the
        // others have none until it is asked for.
        let before = match spec.game {
            GameKind::QuakeWorld => {
                host.world.game.wait_for_bot_graph();
                let before = advanced_state(&mut host, 1);
                assert!(before["view"].is_object(), "{before}");
                before
            }
            GameKind::Quake | GameKind::Hexen2 => advanced_state(&mut host, 1),
        };
        if spec.game != GameKind::QuakeWorld {
            assert_eq!(before["view"], Value::Null, "{:?}: {before}", spec.game);
        }
        let digest = state(&mut host, None);
        assert!(!places(&digest).is_empty(), "{:?}: {digest}", spec.game);
        assert!(digest["view"]["surfaces"].is_array(), "{:?}", spec.game);
        let after = advanced_state(&mut host, 1);
        assert!(after["view"].is_object(), "{:?}: {after}", spec.game);
    }
}

// spec AGPLAY-5.1: a map whose graph could not be made has `state` answered with a null view,
// the next `state` answered on the frame it is asked, the graph not made again, and a walk
// refused with -32603 without waiting on one, in each game
#[test]
fn a_graph_that_failed_is_not_made_again() {
    for spec in GAMES {
        let game = spec.game;
        let mut host = in_rooms(spec);
        host.world.game.wait_for_bot_graph();
        host.world.game.set_map_bsp(vec![0; 4]);
        let failed = state(&mut host, None);
        assert_eq!(failed["view"], Value::Null, "{game:?}: {failed}");
        let id = qs_bridge::Id::Number(8001);
        let asked = qs_bridge::Host::call(&mut host.world.game, &id, "state", &json!({}));
        assert!(matches!(asked, qs_bridge::Answer::Later));
        host.world.answer_play();
        let responses = host.world.game.take_responses();
        assert!(
            responses.iter().any(|(answered, _)| *answered == id),
            "{game:?}: the state waits on a graph made again"
        );
        let walk = qs_bridge::Id::Number(8002);
        let point = json!({ "point": [0.0, 0.0, 24.0] });
        let asked = qs_bridge::Host::call(&mut host.world.game, &walk, "goto", &point);
        assert!(matches!(asked, qs_bridge::Answer::Later));
        let mut ended = None;
        for _ in 0..4 {
            host.frame();
            let responses = host.world.game.take_responses();
            ended = responses
                .into_iter()
                .find(|(answered, _)| *answered == walk);
            if ended.is_some() {
                break;
            }
        }
        let (_, ended) = ended.unwrap_or_else(|| panic!("{game:?}: the walk waits"));
        let refused = ended.unwrap_err();
        assert_eq!(
            refused.code,
            qs_bridge::ErrorCode::InternalError,
            "{game:?}"
        );
    }
}

// spec AGPLAY-5.2: the places in sight are the first room's while the door is closed and the
// second room's once it is gone, nearest first, within the radius, one to a cube, seen from the
// eye over the curb and not in the pillar's shadow, in each game
#[test]
fn a_closed_door_hides_the_places_behind_it() {
    for spec in GAMES {
        let mut host = in_rooms(spec);
        let closed = places(&state(&mut host, None));
        assert!(
            closed.iter().all(|place| x(place) < 0.0),
            "{:?}: {closed:?}",
            spec.game
        );
        let distances: Vec<f64> = closed
            .iter()
            .map(|place| place["distance"].as_f64().unwrap())
            .collect();
        assert!(distances.is_sorted(), "{:?}: {distances:?}", spec.game);
        assert!(
            closed.iter().any(|place| x(place) > CURB),
            "{:?}: {closed:?}",
            spec.game
        );
        let shadowed = |place: &&Value| {
            (-256.0..-128.0).contains(&x(place)) && place["point"][1].as_f64().unwrap() >= 128.0
        };
        assert!(
            !closed.iter().any(|p| shadowed(&p)),
            "{:?}: {closed:?}",
            spec.game
        );
        let cubes: BTreeSet<[i64; 3]> = closed
            .iter()
            .map(|place| {
                [0, 1, 2]
                    .map(|axis| (place["point"][axis].as_f64().unwrap() / 128.0).floor() as i64)
            })
            .collect();
        assert_eq!(cubes.len(), closed.len(), "{:?}: one to a cube", spec.game);
        let near = places(&state(&mut host, Some(200.0)));
        assert!(
            !near.is_empty() && near.len() < closed.len(),
            "{:?}",
            spec.game
        );
        assert!(
            near.iter()
                .all(|place| place["distance"].as_f64().unwrap() <= 200.0),
            "{:?}: {near:?}",
            spec.game
        );
        advanced_state(&mut host, 216);
        let open = places(&state(&mut host, None));
        assert!(
            open.iter().any(|place| x(place) > WALL),
            "{:?}: {open:?}",
            spec.game
        );
    }
}

// spec AGPLAY-5.9: a close look lists one place to each cube of 32 units, and as not visited those
// the player was not in, though they are in a cube a wide look lists as visited; what is no look is
// refused, in each game
#[test]
fn a_close_look_lists_what_a_visited_cube_still_holds() {
    let cube = |place: &Value, side: f64| {
        [0, 1, 2].map(|axis| (place["point"][axis].as_f64().unwrap() / side).floor() as i64)
    };
    for spec in GAMES {
        let mut host = in_rooms(spec);
        let wide = places(&state(&mut host, None));
        let (answer, _) = host.call("state", &json!({ "look": "close" }));
        check_schema("state.result", &answer).unwrap();
        let close = places(&answer);
        let cubes: BTreeSet<[i64; 3]> = close.iter().map(|place| cube(place, 32.0)).collect();
        assert_eq!(cubes.len(), close.len(), "{:?}: one to a cube", spec.game);
        assert!(close.len() > wide.len() * 4, "{:?}: {close:?}", spec.game);
        let been = |place: &&Value| place["visited"] == true;
        let stood = cube(wide.iter().find(been).unwrap(), 128.0);
        let beside: Vec<&Value> = close
            .iter()
            .filter(|place| cube(place, 128.0) == stood)
            .collect();
        assert!(beside.iter().any(been), "{:?}: {beside:?}", spec.game);
        assert!(
            beside.iter().any(|place| !been(place)),
            "{:?}: {beside:?}",
            spec.game
        );
    }
}

/// The rooms with a wind up a shaft to a loft over the first room's ceiling, out of sight from the
/// room: x -480 to -352 and y -64 to 64, its foot in front of the player, and the loft to the east of
/// the shaft's top.
fn windy() -> MapFile {
    let (low, high) = (256.0, 640.0);
    let mut map = rooms_under(vec![
        cuboid([-528.0, -272.0, low], [-480.0, 272.0, low + 16.0]),
        cuboid([-352.0, -272.0, low], [544.0, 272.0, low + 16.0]),
        cuboid([-480.0, -272.0, low], [-352.0, -64.0, low + 16.0]),
        cuboid([-480.0, 64.0, low], [-352.0, 272.0, low + 16.0]),
        cuboid([-496.0, -80.0, low + 16.0], [-480.0, 80.0, high]),
        cuboid([-496.0, -80.0, low + 16.0], [0.0, -64.0, high]),
        cuboid([-496.0, 64.0, low + 16.0], [0.0, 80.0, high]),
        cuboid([-16.0, -80.0, low + 16.0], [0.0, 80.0, high]),
        cuboid([-496.0, -80.0, high], [0.0, 80.0, high + 16.0]),
        cuboid([-352.0, -64.0, low + 16.0], [-16.0, 64.0, 400.0]),
    ]);
    map.push_entity(entity(
        "trigger_push",
        &[("angle", "-1"), ("speed", "60")],
        vec![cuboid([-448.0, -32.0, 32.0], [-384.0, 32.0, 420.0])],
    ));
    map
}

// spec AGPLAY-5.10: where a wind leads is listed from its foot, though the top of its shaft is out of
// sight, and not from the next room, which its foot cannot be seen from
#[test]
fn where_a_wind_leads_is_listed_from_its_foot() {
    let mut host = in_map(GAMES[0], &windy());
    let up = |place: &Value| place["point"][2].as_f64().unwrap() > 400.0;
    let digest = state(&mut host, None);
    let loft: Vec<Value> = places(&digest).into_iter().filter(up).collect();
    assert!(!loft.is_empty(), "{digest}");
    assert!(
        loft.iter().all(|place| place["visited"] == false),
        "{loft:?}"
    );
    // From close by, its foot is past the radius.
    let near = state(&mut host, Some(8.0));
    assert!(!places(&near).iter().any(up), "{near}");
}

// spec AGPLAY-5.3: the cube the player stands in is visited and the rest not, those passed before
// the graph came on included; a walk visits the cubes it passes, a restore puts back what was
// visited, and a level loaded forgets it, in each game
#[test]
fn the_cubes_the_player_was_in_are_visited() {
    for spec in GAMES {
        let mut host = in_rooms(spec);
        // A second's run toward the doorway, before any graph in a game that makes it when
        // asked; QuakeWorld's is made as the level loads.
        if spec.game == GameKind::QuakeWorld {
            host.world.game.wait_for_bot_graph();
        }
        host.call("input", &json!({ "buttons": ["forward"] }));
        advanced_state(&mut host, 72);
        host.call("input", &json!({ "buttons": [] }));
        advanced_state(&mut host, 36);
        let first = places(&state(&mut host, None));
        let visited: Vec<&Value> = first.iter().filter(|p| p["visited"] == true).collect();
        match spec.game {
            GameKind::Quake | GameKind::Hexen2 => {
                assert_eq!(visited.len(), 1, "{:?}: {first:?}", spec.game);
                assert!(x(visited[0]) > -384.0, "{:?}: {visited:?}", spec.game);
            }
            GameKind::QuakeWorld => assert!(visited.len() >= 2, "{first:?}"),
        }
        host.call("checkpoint", &json!({ "name": "start" }));
        let (walked, _) = host.call("goto", &json!({ "point": [-448.0, -192.0, 24.0] }));
        assert_eq!(walked["end"], "arrived", "{:?}: {walked}", spec.game);
        let after = places(&state(&mut host, None));
        let count = |found: &[Value]| found.iter().filter(|p| p["visited"] == true).count();
        assert!(count(&after) > count(&first), "{:?}: {after:?}", spec.game);
        let (restored, _) = host.call("restore", &json!({ "name": "start" }));
        let back = places(&restored);
        assert_eq!(count(&back), count(&first), "{:?}: {back:?}", spec.game);
        let (walked, _) = host.call("goto", &json!({ "point": [-448.0, -192.0, 24.0] }));
        assert_eq!(walked["end"], "arrived", "{:?}: {walked}", spec.game);
        host.call("console", &json!({ "command": "map rooms" }));
        advanced_state(&mut host, 72);
        let reloaded = places(&state(&mut host, None));
        assert_eq!(count(&reloaded), 1, "{:?}: {reloaded:?}", spec.game);
    }
}

// spec AGPLAY-5.3: the cube of a point a walk arrives at is visited, though the player stops short of
// the point in the cube before, as Quake's does here, in each game
#[test]
fn the_cube_of_a_point_arrived_at_is_visited() {
    for spec in GAMES {
        let mut host = in_rooms(spec);
        // The graph is waited for before the walk.
        drop(state(&mut host, None));
        let (edge, aside) = (-256.0, -32.0);
        // The second point is on the floor, whose cube is the one below the place's.
        for (at, up) in [(-304.0, 24.0), (edge, -1.0)] {
            let (walked, _) = host.call("goto", &json!({ "point": [at, aside, up] }));
            assert_eq!(walked["end"], "arrived", "{:?}: {walked}", spec.game);
        }
        let there = state(&mut host, None);
        let cube = places(&there).into_iter().find(|place| {
            let side = place["point"][1].as_f64().unwrap();
            (-256.0..-128.0).contains(&x(place)) && (-128.0..0.0).contains(&side)
        });
        assert_eq!(cube.unwrap()["visited"], true, "{:?}", spec.game);
    }
}

// spec AGPLAY-5.4: the turbulent surfaces in sight are listed by kind, water, lava and teleport
// in the first room, and the second room's slime once the door is gone, in each game
#[test]
fn the_surfaces_in_sight_are_listed_by_kind() {
    for spec in GAMES {
        let mut host = in_rooms(spec);
        let closed = state(&mut host, None);
        let expected: BTreeSet<String> = ["lava", "teleport", "water"].map(str::to_owned).into();
        assert_eq!(kinds(&closed), expected, "{:?}: {closed}", spec.game);
        advanced_state(&mut host, 216);
        let open = state(&mut host, Some(2048.0));
        assert!(kinds(&open).contains("slime"), "{:?}: {open}", spec.game);
    }
}

// spec AGPLAY-5.5: the foes in sight are named by edict, with their places whatever the radius: a monster ahead in the first room while
// the door is closed, and the one behind it too once it is gone; in deathmatch, which
// QuakeWorld's server plays unless told otherwise, a monster is no foe, in each game
#[test]
fn the_foes_in_sight_are_named() {
    for spec in GAMES {
        let mut host = in_rooms(spec);
        let foes = |digest: &Value| -> Value {
            digest["view"]["foes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|foe| foe["edict"].clone())
                .collect()
        };
        if spec.game == GameKind::QuakeWorld {
            spawned(&mut host, "monster_thing", [-128.0, 64.0, 24.0]);
            assert_eq!(foes(&state(&mut host, None)), json!([]), "deathmatch");
            host.call("console", &json!({ "command": "deathmatch 0" }));
            host.call("console", &json!({ "command": "map rooms" }));
            advanced_state(&mut host, 72);
        }
        let near = spawned(&mut host, "monster_thing", [-128.0, 64.0, 24.0]);
        let far = spawned(&mut host, "monster_thing", [256.0, 0.0, 24.0]);
        // AGPLAY-5.5: in sight once the client has been sent them.
        advanced_state(&mut host, SENDS);
        let closed = state(&mut host, None);
        assert_eq!(foes(&closed), json!([near]), "{:?}: {closed}", spec.game);
        advanced_state(&mut host, 216);
        let open = state(&mut host, None);
        assert_eq!(foes(&open), json!([near, far]), "{:?}: {open}", spec.game);
        // The far one is listed with its place, whatever the radius asked for.
        let narrow = state(&mut host, Some(64.0));
        let seen = &narrow["view"]["foes"][1];
        assert_eq!(
            seen["classname"], "monster_thing",
            "{:?}: {seen}",
            spec.game
        );
        // Past the wall, in the second room; a monster may have stepped since it spawned.
        assert!(
            seen["middle"][0].as_f64().unwrap() > WALL,
            "{:?}: {seen}",
            spec.game
        );
        assert!(
            seen["distance"].as_f64().unwrap() > 64.0,
            "{:?}: {seen}",
            spec.game
        );
        assert!(
            seen["health"].as_f64().unwrap() > 0.0,
            "{:?}: {seen}",
            spec.game
        );
    }
}

// spec AGPLAY-5.5, AGPLAY-4.10: a monster with no model, which the client is never sent, is no
// foe in sight, though a bot's sight line reaches it, while one with a model beside it is, in
// each game
#[test]
fn a_foe_the_client_was_not_sent_is_not_in_sight() {
    for spec in GAMES {
        let game = spec.game;
        let mut host = in_rooms(spec);
        if game == GameKind::QuakeWorld {
            host.call("console", &json!({ "command": "deathmatch 0" }));
            host.call("console", &json!({ "command": "map rooms" }));
            advanced_state(&mut host, 72);
        }
        let ghost = spawned(&mut host, "ghost", [-128.0, -64.0, 24.0]);
        let seen = spawned(&mut host, "monster_thing", [-128.0, 64.0, 24.0]);
        advanced_state(&mut host, SENDS);
        let digest = state(&mut host, None);
        let foes: Vec<Value> = digest["view"]["foes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|foe| foe["edict"].clone())
            .collect();
        assert_eq!(foes, [json!(seen)], "{game:?}: {ghost} is not sent");
    }
}

// spec AGPLAY-5.8: a foe in sight blocks while its `solid` clips a move, and does not once it is
// `SOLID_NOT`, as a zombie that was knocked down, in each game
#[test]
fn a_foe_that_is_down_does_not_block() {
    for spec in GAMES {
        let game = spec.game;
        let mut host = in_rooms(spec);
        if game == GameKind::QuakeWorld {
            host.call("console", &json!({ "command": "deathmatch 0" }));
            host.call("console", &json!({ "command": "map rooms" }));
            advanced_state(&mut host, 72);
        }
        let up = spawned(&mut host, "monster_thing", [-128.0, 64.0, 24.0]);
        let down = spawned(&mut host, "downed", [-128.0, -64.0, 24.0]);
        advanced_state(&mut host, SENDS);
        let digest = state(&mut host, None);
        let blocks = |edict: u64| {
            digest["view"]["foes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|foe| foe["edict"] == json!(edict))
                .map(|foe| foe["blocks"].clone())
        };
        assert_eq!(blocks(up), Some(json!(true)), "{game:?}: {digest}");
        assert_eq!(blocks(down), Some(json!(false)), "{game:?}: {digest}");
    }
}

// spec AGPLAY-5.6: a foe in sight has a clear shot from the player's gun, 16 above its origin,
// until a ledge rises between the gun's line and the eye's, which the player still sees over,
// in each game
#[test]
fn a_foe_seen_over_a_ledge_is_out_of_the_guns_reach() {
    for spec in GAMES {
        let mut host = in_rooms(spec);
        if spec.game == GameKind::QuakeWorld {
            host.call("console", &json!({ "command": "deathmatch 0" }));
            host.call("console", &json!({ "command": "map rooms" }));
            advanced_state(&mut host, 72);
        }
        let foe = spawned(&mut host, "monster_thing", [-128.0, 0.0, 24.0]);
        advanced_state(&mut host, SENDS);
        let shot = |host: &mut Host| -> Value {
            let digest = state(host, None);
            let foes = digest["view"]["foes"].as_array().unwrap().clone();
            let seen = foes.iter().find(|seen| seen["edict"] == foe);
            seen.map_or(Value::Null, |seen| seen["shot"].clone())
        };
        assert_eq!(shot(&mut host), "clear", "{:?}", spec.game);
        // The player's eye is 46 up and its gun 40: at x -408 the eye's line to the foe is 43.25
        // up and the gun's 38, so a ledge 41 high hides the foe from the gun alone.
        spawned(&mut host, "ledge", [-400.0, 0.0, 24.0]);
        assert_eq!(shot(&mut host), "blocked", "{:?}", spec.game);
    }
}

// spec AGPLAY-2.15: an entity listed that takes damage and is no foe has `shot` and `aim`, and
// one that takes none has neither, in each game
#[test]
fn what_takes_damage_is_listed_with_the_guns_lay() {
    for spec in GAMES {
        let game = spec.game;
        let mut host = in_rooms(spec);
        let mark = spawned(&mut host, "mark", [-200.0, -40.0, 60.0]);
        let ledge = spawned(&mut host, "ledge", [-100.0, 100.0, 24.0]);
        advanced_state(&mut host, SENDS);
        let digest = state(&mut host, None);
        let listed = |edict: u64| {
            digest["entities"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entity| entity["edict"] == edict)
                .cloned()
                .unwrap_or_else(|| panic!("{game:?}: {edict} not listed: {digest}"))
        };
        let shot_at = listed(mark);
        assert_eq!(shot_at["shot"], "clear", "{game:?}: {shot_at}");
        assert_eq!(shot_at["aim"].as_array().unwrap().len(), 2, "{game:?}");
        let other = listed(ledge);
        assert!(
            other.get("shot").is_none() && other.get("aim").is_none(),
            "{other}"
        );
    }
}

// spec AGPLAY-2.19: what a shot sets off is listed though the client is not sent it, with the gun's
// lay, as id's trigger with `health`; a monster the client is not sent is not, in each game
#[test]
fn what_a_shot_sets_off_is_listed_though_not_sent() {
    for spec in GAMES {
        let game = spec.game;
        let mut host = in_rooms(spec);
        let mark = spawned(&mut host, "hidden_mark", [-200.0, -40.0, 60.0]);
        let ghost = spawned(&mut host, "ghost", [-200.0, 40.0, 24.0]);
        advanced_state(&mut host, SENDS);
        let digest = state(&mut host, None);
        let entities = digest["entities"].as_array().unwrap();
        let listed = entities.iter().find(|entity| entity["edict"] == mark);
        let listed = listed.unwrap_or_else(|| panic!("{game:?}: {mark} not listed: {digest}"));
        assert_eq!(listed["shot"], "clear", "{game:?}: {listed}");
        assert_eq!(listed["classname"], "hidden_mark", "{game:?}: {listed}");
        assert!(
            !entities.iter().any(|entity| entity["edict"] == ghost),
            "{game:?}: {digest}"
        );
    }
}

// spec AGPLAY-5.7, AGPLAY-1.12: a mark 4 units across, 80 ahead, above and to the side, is
// struck by the gun turned to its `aim`, the pitch held, and missed by the gun turned along the
// line from the eye to its middle, 6 units above the gun's, in each game
#[test]
fn the_gun_turned_to_the_aim_strikes_the_mark() {
    for spec in GAMES {
        let game = spec.game;
        let mut host = in_rooms(spec);
        let middle = [-368.0_f32, -10.0, 60.0];
        let mark = spawned(&mut host, "mark", middle);
        advanced_state(&mut host, SENDS);
        let digest = state(&mut host, None);
        let entities = digest["entities"].as_array().unwrap();
        let listed = entities
            .iter()
            .find(|entity| entity["edict"] == mark)
            .unwrap();
        let aim = listed["aim"].clone();
        let fire = |host: &mut Host, to: Value| {
            host.call(
                "input",
                &json!({ "buttons": ["attack"], "turn": { "to": to } }),
            );
            host.call("advance", &json!({ "frames": SENDS }));
            host.call("input", &json!({ "buttons": [] }));
            host.call("advance", &json!({ "frames": SENDS }));
            host.float("struck")
        };
        let [x, y, z] = host.origin();
        let eye = [x, y, z + 22.0];
        let [dx, dy, dz] = [middle[0] - eye[0], middle[1] - eye[1], middle[2] - eye[2]];
        let from_eye = json!([
            -dz.atan2(dx.hypot(dy)).to_degrees(),
            dy.atan2(dx).to_degrees()
        ]);
        assert_eq!(
            fire(&mut host, from_eye),
            0.0,
            "{game:?}: the eye's line struck it"
        );
        assert!(fire(&mut host, aim.clone()) > 0.0, "{game:?}: {aim} missed");
        // AGPLAY-1.12: the pitch the turn set holds, frames after it.
        let held = f64::from(host.world.client.viewangles()[0]);
        assert_eq!(Some(held), aim[0].as_f64(), "{game:?}: the pitch drifted");
    }
}

// spec AGPLAY-2.13: each entity listed has the frame its client was sent: 0 as it spawned, and 1
// once the server sets its frame to 1, as a pressed button's, in each game
#[test]
fn an_entity_is_listed_with_its_frame() {
    for spec in GAMES {
        let mut host = in_rooms(spec);
        let near = spawned(&mut host, "monster_thing", [-128.0, 64.0, 24.0]);
        let listed = |digest: &Value| {
            digest["entities"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entity| entity["edict"] == near)
                .map(|entity| entity["frame"].clone())
        };
        let before = advanced_state(&mut host, 5);
        assert_eq!(listed(&before), Some(json!(0)), "{:?}: {before}", spec.game);
        let value = json!({ "type": "float", "value": 1.0 });
        host.call(
            "field/set",
            &json!({ "edict": near, "field": "frame", "value": value }),
        );
        let after = advanced_state(&mut host, 5);
        assert_eq!(listed(&after), Some(json!(1)), "{:?}: {after}", spec.game);
    }
}

// spec AGPLAY-2.9: the entities listed are those the player's eye sees: the monster in the first
// room and the closed door, not the monster behind the door, which the server sends the client
// all the same, and that one too once the door is gone, in each game
// spec AGPLAY-2.10: the door is listed with the middle of its box and its distance to the box
#[test]
fn the_entities_listed_are_those_in_sight() {
    for spec in GAMES {
        let mut host = in_rooms(spec);
        host.call("console", &json!({ "command": "deathmatch 0" }));
        let near = spawned(&mut host, "monster_thing", [-128.0, 64.0, 24.0]);
        let far = spawned(&mut host, "monster_thing", [256.0, 0.0, 24.0]);
        advanced_state(&mut host, 5);
        let edicts = |digest: &Value| -> Vec<Value> {
            digest["entities"]
                .as_array()
                .unwrap()
                .iter()
                .map(|entity| entity["edict"].clone())
                .collect()
        };
        let closed = state(&mut host, None);
        let listed = edicts(&closed);
        assert!(listed.contains(&json!(near)), "{:?}: {closed}", spec.game);
        assert!(!listed.contains(&json!(far)), "{:?}: {closed}", spec.game);
        let door = closed["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entity| entity["classname"] == "door_thing")
            .unwrap_or_else(|| panic!("{:?}: {closed}", spec.game));
        // The door fills the doorway from x 0 to 16, y -64 to 64 and z 0 to 128; the player
        // stands at x -448.
        assert_eq!(door["middle"], json!([8.0, 0.0, 64.0]), "{:?}", spec.game);
        let away = door["distance"].as_f64().unwrap();
        assert!((away - 448.0).abs() < 1.0, "{:?}: {away}", spec.game);
        advanced_state(&mut host, 216);
        let open = state(&mut host, None);
        assert!(
            edicts(&open).contains(&json!(far)),
            "{:?}: {open}",
            spec.game
        );
    }
}

// spec AGPLAY-2.11: a door with no model drawn, solid as Hipnotic's func_togglewall is, is seen
// through: the monster behind it is listed while it stands, and the door is not, in each game
#[test]
fn a_wall_with_no_model_is_seen_through() {
    let unseen: &'static str = Box::leak(
        SETUP
            .replace(
                "setmodel(self, self.model);\n",
                "setmodel(self, self.model);\n    self.model = \"\";\n",
            )
            .into_boxed_str(),
    );
    assert_ne!(unseen, SETUP);
    for spec in GAMES {
        let mut host = in_rooms(HostSpec {
            setup: unseen,
            ..spec
        });
        host.call("console", &json!({ "command": "deathmatch 0" }));
        let far = spawned(&mut host, "monster_thing", [256.0, 0.0, 24.0]);
        advanced_state(&mut host, 5);
        let seen = state(&mut host, None);
        let entities = seen["entities"].as_array().unwrap();
        assert!(
            entities.iter().any(|entity| entity["edict"] == json!(far)),
            "{:?}: {seen}",
            spec.game
        );
        assert!(
            !entities
                .iter()
                .any(|entity| entity["classname"] == "door_thing"),
            "{:?}: {seen}",
            spec.game
        );
    }
}

// spec AGPLAY-1.11: an answer is pending from the moment a `state` is asked until a host frame has
// answered it, the graph its view needs made first, in each game
#[test]
fn an_answer_is_pending_until_a_frame_answers_the_state() {
    for spec in GAMES {
        let mut host = in_rooms(spec);
        assert!(!host.world.game.answer_pending(), "{:?}", spec.game);
        let id = qs_bridge::Id::Number(8100);
        let asked = qs_bridge::Host::call(&mut host.world.game, &id, "state", &json!({}));
        assert!(matches!(asked, qs_bridge::Answer::Later));
        assert!(host.world.game.answer_pending(), "{:?}", spec.game);
        for _ in 0..4 {
            host.world.answer_play();
            host.world.game.wait_for_bot_graph();
        }
        assert!(!host.world.game.answer_pending(), "{:?}", spec.game);
        let answered = host.world.game.take_responses();
        assert!(answered.iter().any(|(answered, _)| *answered == id));
    }
}
