// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap is a failed test"
)]

use qs_units::{DBounds, DVec3, Vec3};
use std::path::{Path, PathBuf};

use qs_map::{Brush, Entity, Item, MapFile, Surface, TexDef};
use qs_map_edit::testing::{Opening, room};
use qs_map_edit::{EntityIndex, MAP_ISSUES, MapIssues};
use serde_json::json;

use super::{
    ExitReach, MAP_PLAYABILITY, MAP_PLAYABILITY_FOUND, PlayFound, Playability, SeenLevel, Sought,
    Stop,
};
use crate::OPEN_PROJECT;
use crate::map::compile::tests::{Context, open};
use crate::vm_run::tests::system_defs;
use qs_commands::Session;

/// A game in which a player is put at its start, items lie where they are, and an exit is left by.
const GAME: &str = "void(entity e, vector o) setorigin = #2;\n\
    void(entity e, string m) setmodel = #3;\n\
    void(entity e, vector min, vector max) setsize = #4;\n\
    entity(entity start, .string fld, string match) find = #18;\n\
    string(string s) precache_model = #20;\n\
    void() worldspawn = { precache_model(\"progs/player.mdl\"); };\n\
    void() info_player_start = {};\n\
    void() leaves = { if (other.classname == \"player\") { other.solid = 0; other.movetype = 0; } };\n\
    void() trigger_changelevel = { self.solid = 1; self.touch = leaves; setmodel(self, self.model);\n\
        self.modelindex = 0; };\n\
    void() item_health = { self.solid = 1; setsize(self, '0 0 0', '32 32 56');\n\
        setorigin(self, self.origin); };\n\
    void() PutClientInServer = {\n\
        local entity spot;\n\
        spot = find(world, classname, \"info_player_start\");\n\
        self.classname = \"player\"; self.health = 100; self.takedamage = 2; self.deadflag = 0;\n\
        self.flags = 8; self.solid = 3; self.movetype = 3; self.view_ofs = '0 0 22';\n\
        setmodel(self, \"progs/player.mdl\"); setsize(self, '-16 -16 -24', '16 16 32');\n\
        setorigin(self, spot.origin);\n\
    };\n\
    void() ClientKill = { PutClientInServer(); };\n";

/// A session with the map at `path` open, in a project of [`GAME`].
fn played(path: &Path) -> Session<Context> {
    let dir = path.parent().unwrap();
    let mut defs = system_defs();
    for name in ["PutClientInServer", "ClientKill"] {
        defs = defs.replace(&format!("void() {name} = {{}};\n"), "");
    }
    std::fs::write(dir.join("defs.qc"), defs).unwrap();
    std::fs::write(dir.join("world.qc"), GAME).unwrap();
    std::fs::write(dir.join("progs.src"), "progs.dat\ndefs.qc\nworld.qc\n").unwrap();
    let mut session = open(path);
    session
        .execute(OPEN_PROJECT, json!({ "path": dir }))
        .unwrap();
    session
        .execute("map.open", json!({ "path": path }))
        .unwrap();
    session
}

fn wall() -> Surface {
    Surface {
        texture: b"wall".to_vec(),
        texdef: TexDef::Standard {
            shift: [0.0; 2],
            rotate: 0.0,
            scale: [1.0; 2],
        },
    }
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

/// The sealed test room, with a `func_group` holding a ledge too high to jump onto, an exit
/// along its west wall, and a health box on the ledge: 0 the world, 1 the start, 2 the group,
/// 3 the exit and 4 the health. The group's brushes join the world, so the compiled map's lump
/// has no entity for it.
fn ledged(name: &str) -> PathBuf {
    let path = room(name, "wall", Opening::Sealed);
    let mut file = MapFile::parse(&std::fs::read(&path).unwrap()).unwrap();
    let ledge = Brush::cuboid(
        DBounds::new(
            DVec3::new(48.0, 48.0, -128.0),
            DVec3::new(128.0, 128.0, -40.0),
        ),
        &wall(),
    )
    .unwrap();
    file.push_entity(entity("func_group", &[], vec![ledge]));
    let exit = Brush::cuboid(
        DBounds::new(
            DVec3::new(-128.0, -128.0, -128.0),
            DVec3::new(-112.0, 128.0, 0.0),
        ),
        &wall(),
    )
    .unwrap();
    file.push_entity(entity(
        "trigger_changelevel",
        &[("map", "next")],
        vec![exit],
    ));
    file.push_entity(entity(
        "item_health",
        &[("origin", "88 88 -40")],
        Vec::new(),
    ));
    std::fs::write(&path, file.to_bytes()).unwrap();
    path
}

// No spec statement: L-77, map.playability compiles the open map and names what it finds by
// its place in the open map, whatever the compile left out of the lump; its findings join
// map.issues
#[test]
fn map_playability_names_the_open_maps_entities() {
    let mut session = played(&ledged("playable-names"));
    let found: Playability =
        serde_json::from_value(session.execute(MAP_PLAYABILITY, json!({})).unwrap()).unwrap();
    assert_eq!(found.exit, ExitReach::Reached);
    assert_eq!(found.exits, [EntityIndex::new(3)]);
    let unreached: Vec<EntityIndex> = found.unreached.iter().map(|u| u.entity).collect();
    assert_eq!(unreached, [EntityIndex::new(4)]);
    let issues: MapIssues =
        serde_json::from_value(session.execute(MAP_ISSUES, json!({})).unwrap()).unwrap();
    let health = issues
        .issues
        .iter()
        .find(|issue| issue.entity == Some(EntityIndex::new(4)))
        .unwrap();
    assert!(health.message.contains("item_health"), "{}", health.message);
}

// No spec statement: L-77, MAP-14: an instance (misc_external_map) made a func_detail joins the
// world in the compile, as one does, and the findings after it still name their own entities
#[test]
fn an_instance_joined_to_the_world_keeps_the_names_after_it() {
    let path = ledged("playable-instance");
    let dir = path.parent().unwrap();
    let mut prefab = MapFile::new();
    let block = Brush::cuboid(
        DBounds::new(DVec3::new(0.0, 0.0, 0.0), DVec3::new(16.0, 16.0, 16.0)),
        &wall(),
    )
    .unwrap();
    prefab.push_entity(entity("worldspawn", &[], vec![block]));
    std::fs::write(dir.join("block.map"), prefab.to_bytes()).unwrap();
    let mut file = MapFile::parse(&std::fs::read(&path).unwrap()).unwrap();
    let instance = entity(
        "misc_external_map",
        &[
            ("_external_map", "block.map"),
            ("_external_map_classname", "func_detail"),
            ("origin", "-112 -112 -128"),
        ],
        Vec::new(),
    );
    file.entities.insert(3, instance);
    std::fs::write(&path, file.to_bytes()).unwrap();
    let mut session = played(&path);
    let found: Playability =
        serde_json::from_value(session.execute(MAP_PLAYABILITY, json!({})).unwrap()).unwrap();
    assert_eq!(found.exits, [EntityIndex::new(4)]);
    let unreached: Vec<EntityIndex> = found.unreached.iter().map(|u| u.entity).collect();
    assert_eq!(unreached, [EntityIndex::new(5)]);
}

// No spec statement: L-77, map.playability with answer "later" answers nothing at once and
// searches on its own thread; map.playability_found then gives what "now" gives, and nothing
// once the map has changed
#[test]
fn a_later_answer_is_found_until_the_map_changes() {
    let mut session = played(&ledged("playable-later"));
    let now: Playability =
        serde_json::from_value(session.execute(MAP_PLAYABILITY, json!({})).unwrap()).unwrap();
    let started = session
        .execute(MAP_PLAYABILITY, json!({ "answer": "later" }))
        .unwrap();
    assert_eq!(started, serde_json::Value::Null);
    let found = loop {
        let found = session.execute(MAP_PLAYABILITY_FOUND, json!({})).unwrap();
        if !found.is_null() {
            break found;
        }
        std::thread::yield_now();
    };
    let later: Playability = serde_json::from_value(found).unwrap();
    assert_eq!(later, now);
    session
        .execute(
            "map.set_key",
            json!({ "entity": 4, "key": "targetname", "value": "moved" }),
        )
        .unwrap();
    let after = session.execute(MAP_PLAYABILITY_FOUND, json!({})).unwrap();
    assert_eq!(after, serde_json::Value::Null);
}

// No spec statement: L-77, ADR-0036: with no project there is no game to play the map in, so the map is
// not checked
#[test]
fn a_map_with_no_project_is_not_checked() {
    let mut session = open(&ledged("playable-no-project"));
    let error = session.execute(MAP_PLAYABILITY, json!({})).unwrap_err();
    assert!(
        error.to_string().contains("needs an open project"),
        "{error}"
    );
}

// No spec statement: L-77, a map with no exit says so, and names no place as a trap
#[test]
fn a_map_with_no_exit_has_no_trap() {
    let path = ledged("playable-no-exit");
    let mut file = MapFile::parse(&std::fs::read(&path).unwrap()).unwrap();
    file.entities.remove(3);
    std::fs::write(&path, file.to_bytes()).unwrap();
    let found: Playability =
        serde_json::from_value(played(&path).execute(MAP_PLAYABILITY, json!({})).unwrap()).unwrap();
    assert_eq!(found.exit, ExitReach::NoExit);
    assert_eq!((found.exits, found.traps), (Vec::new(), Vec::new()));
}

// No spec statement: L-77, what a player looks for in a level goes by its class
#[test]
fn what_is_sought_goes_by_its_class() {
    for (class, kind) in [
        ("item_key1", Some(Sought::Key)),
        ("item_key2", Some(Sought::Key)),
        ("puzzle_piece", Some(Sought::Key)),
        ("item_shells", Some(Sought::Item)),
        ("weapon_nailgun", Some(Sought::Weapon)),
        ("trigger_secret", Some(Sought::Secret)),
        ("trigger_once", None),
    ] {
        assert_eq!(Sought::of(class), kind, "{class}");
    }
}

// No spec statement: MAP-36, a place where the game stops is an issue of the map at its point, with what
// the game said
#[test]
fn a_place_where_the_game_stops_is_an_issue() {
    let at = Vec3::new(1.0, 2.0, 3.0);
    let found = Playability {
        exit: ExitReach::Reached,
        exits: Vec::new(),
        seen: SeenLevel::All,
        unreached: Vec::new(),
        traps: Vec::new(),
        stops: vec![Stop {
            at,
            message: "no target".to_owned(),
        }],
        seconds: 1.0,
    };
    let kept = PlayFound::of(&found, &MapFile::default(), Vec::new());
    let problems = kept.problems(&[]);
    assert_eq!(problems.len(), 1);
    let problem = problems.first().unwrap();
    assert!(problem.message.contains("no target"));
    assert_eq!(problem.point, Some(DVec3::from(at)));
}
