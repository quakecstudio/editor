// SPDX-License-Identifier: GPL-3.0-or-later

#![expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    reason = "test code: a failed unwrap, index or panic is a failed test"
)]

use crate::args::{Args, engine_style};
use crate::demos::{Connection, Demos};
use crate::load::{Outcome, load_failure};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::rc::Rc;

use qc_codegen::compile_module;
use qc_edict::system::{SYSTEM_FIELDS, SYSTEM_GLOBALS, SystemDefs};
use qc_progs::{Engine, GameProfile, Progs};
use qc_sema::{Db, FileId, ModuleInput};
use qc_types::Etype;
use qs_bridge::{Answer, ErrorCode, Host as _, Id, Message, RpcError, Session, check_schema};
use qs_bsp::{
    BSP_HEADER_LUMPS, BSP_HEADNODE_SLOTS, BSP_NUM_AMBIENTS, Bsp, BspVersion, ClipNode, Leaf, Lump,
    Model, Node, Plane,
};
use qs_sim::debug::{BreakpointEdit, Debugger, resolve};
use qs_sim::{LoadOptions, World};
use qs_units::Vec3;
use serde_json::{Value, json};

mod files;

use super::{
    Eye, FrameEnd, Game, HeldSpawn, HostAction, NextLevel, Placement, Reporting, Screen, Server,
    State,
};
use crate::rand::Rand;
use crate::screenshot::Frame;
use crate::seats::{Loopback, Seat};
use qs_sim::ClientCommand;
use qs_sim::input::Button;

/// The QuakeC the tests run: a crate the map places, a counter `StartFrame` raises, a
/// thinker that fails and the entry points; every progs precaches the player's model, which
/// the baselines need (NET-2.1).
const SOURCE: &str = "\
void(entity e, vector o) setorigin = #2;
void(entity e, vector min, vector max) setsize = #4;
entity() spawn = #14;
void(entity e) remove = #15;
void(string s) changelevel = #70;
void(string s) localcmd = #46;
string(string s) precache_model = #20;
float frames;
.float count;
void() main = {};
void() StartFrame = { frames = frames + 1; };
void() PlayerPreThink = {};
void() PlayerPostThink = {};
void() ClientKill = {};
void() ClientConnect = {};
void() PutClientInServer = { self.classname = \"player\"; self.health = 100; };
void() ClientDisconnect = {};
void() SetNewParms = {};
void() SetChangeParms = { parm1 = self.health; };
void() worldspawn = { precache_model(\"progs/player.mdl\"); };
void() item_crate = { self.count = 3; self.solid = 2; setsize(self, '-8 -8 -8', '8 8 8'); setorigin(self, self.origin); };
.void() nothing;
void() broken = { self.nothing(); };
void(float since) ClientReEnter = {};
void() leave = { changelevel(\"e1m2\"); };
void() again = { localcmd(\"restart\\n\"); };
void() info_restart = { self.think = again; self.nextthink = 0.05; };
void() info_exit = { self.think = leave; self.nextthink = 0.05; };
void() info_fail = { self.think = broken; self.nextthink = 0.05; };
void() growl = {
    self.count = 9;
};
void() dog_think = {
    self.frags = self.frags + 1;
    self.health = 50;
    growl();
    self.nextthink = time + 0.1;
};
void() monster_dog = { self.think = dog_think; self.nextthink = 0.05; };
";

fn type_name(etype: Etype) -> &'static str {
    match etype {
        Etype::String => "string",
        Etype::Float => "float",
        Etype::Vector => "vector",
        Etype::Entity => "entity",
        Etype::Function => "void()",
        other => panic!("no system variable has type {other:?}"),
    }
}

/// The progs `qc-codegen` writes for [`SOURCE`] after the system definitions.
fn progs() -> Vec<u8> {
    progs_with_lines().0
}

/// [`progs`] and its `.lno`'s line of each statement.
fn progs_with_lines() -> (Vec<u8>, Vec<i32>) {
    let (bytes, lno) = progs_of(SOURCE);
    (bytes, lno.lines)
}

/// The progs and `.lno` `qc-codegen` writes for `source` after the system definitions.
fn progs_of(source: &str) -> (Vec<u8>, qc_lno::LnoFile) {
    let mut defs = String::new();
    for var in SYSTEM_GLOBALS {
        writeln!(defs, "{} {};", type_name(var.etype), var.name).unwrap();
    }
    defs.push_str("void end_sys_globals;\n");
    for var in SYSTEM_FIELDS {
        writeln!(defs, ".{} {};", type_name(var.etype), var.name).unwrap();
    }
    defs.push_str("void end_sys_fields;\n");
    let files = [("defs.qc", defs), ("t.qc", source.to_owned())];
    let mut db = Db::new();
    let mut input = ModuleInput::default();
    for (i, (name, text)) in files.iter().enumerate() {
        db.set_file(
            FileId::new(i),
            PathBuf::from(name),
            text.as_bytes().to_vec(),
        );
        input.compiled.push(FileId::new(i));
    }
    let names: Vec<String> = files.iter().map(|(n, _)| (*n).to_owned()).collect();
    let compiled = compile_module(&mut db, &input, |id| names[id.index()].clone())
        .unwrap_or_else(|e| panic!("the test progs did not compile: {e:?}"));
    (qc_progs::write(&compiled.progs).unwrap(), compiled.lno)
}

fn plane(dist: f32) -> Plane {
    Plane {
        normal: [0.0, 0.0, 1.0],
        dist,
        plane_type: 2,
        signbits: 0,
    }
}

fn leaf(contents: i32) -> Leaf {
    Leaf {
        contents,
        visofs: -1,
        mins: [0.0; 3],
        maxs: [0.0; 3],
        firstmarksurface: 0,
        nummarksurfaces: 0,
        ambient_level: [0; BSP_NUM_AMBIENTS],
    }
}

/// A floor at z = 0, solid below; for the player's hull, at z = 24.
pub(crate) fn floor(entities: &'static [u8]) -> Bsp<'static> {
    Bsp {
        version: BspVersion::Bsp29,
        format: qs_bsp::BspFormat::Quake,
        lumps: [Lump::default(); BSP_HEADER_LUMPS],
        bytes: &[],
        entity_lump: entities,
        planes: vec![plane(0.0), plane(24.0)],
        textures: Vec::new(),
        vertexes: Vec::new(),
        visibility: b"",
        nodes: vec![Node {
            planenum: 0,
            children: [-2, -1],
            mins: [0.0; 3],
            maxs: [0.0; 3],
            firstface: 0,
            numfaces: 0,
        }],
        texinfo: Vec::new(),
        faces: Vec::new(),
        lighting: b"",
        clipnodes: vec![ClipNode {
            planenum: 1,
            children: [-1, -2],
        }],
        leafs: vec![leaf(-2), leaf(-1)],
        marksurfaces: Vec::new(),
        edges: Vec::new(),
        surfedges: Vec::new(),
        models: vec![Model {
            mins: [-1000.0; 3],
            maxs: [1000.0; 3],
            origin: [0.0; 3],
            headnode: [0; BSP_HEADNODE_SLOTS],
            visleafs: 0,
            firstface: 0,
            numfaces: 0,
            radius: 0.0,
        }],
    }
}

/// The map's entities after the worldspawn: a crate at edict 2.
pub(crate) const CRATE: &str = "{\n\"classname\" \"item_crate\"\n\"origin\" \"0 0 40\"\n}\n";

/// The game of the test progs on the floor with `entities`, its player in the game, and an
/// initialized session.
pub(crate) fn game_with(entities: &str) -> (Game, Session) {
    game_on(GameProfile::default(), entities)
}

/// [`game_with`]'s game as `profile` runs it.
fn game_on(profile: GameProfile, entities: &str) -> (Game, Session) {
    let (bytes, lines) = progs_with_lines();
    let progs = Progs::read(&bytes).unwrap();
    let lump = format!("{{\n\"classname\" \"worldspawn\"\n}}\n{entities}");
    let map = floor(Box::leak(lump.into_bytes().into_boxed_slice()));
    let mut world = World::load(
        &progs,
        "test",
        &map,
        Rc::new(|_| None),
        LoadOptions {
            profile,
            ..LoadOptions::default()
        },
    )
    .expect("the world loads");
    world.connect(&progs).unwrap();
    let mut game = Game::new(world, bytes.clone(), Reporting::Bridge);
    game.set_lines(lines);
    let mut session = Session::new();
    let init = request(
        0,
        "initialize",
        &json!({ "protocolVersion": "3.0", "client": { "name": "test" } }),
    );
    session.handle(&mut game, init);
    game.take_events();
    (game, session)
}

fn game() -> (Game, Session) {
    game_with(CRATE)
}

fn request(id: i64, method: &str, params: &Value) -> Message {
    let content = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
    Message::parse(content.to_string().as_bytes()).unwrap()
}

/// Sends `method` through the session; a result is checked against its schema.
fn call(
    game: &mut Game,
    session: &mut Session,
    method: &str,
    params: &Value,
) -> Result<Value, RpcError> {
    let reply = session.handle(game, request(1, method, params));
    let Some(Message::Response { outcome, .. }) = reply.response else {
        panic!("{method} was not answered");
    };
    if let Ok(result) = &outcome {
        check_schema(&format!("{}.result", method.replace('/', ".")), result)
            .unwrap_or_else(|e| panic!("{method}'s result {result} breaks its schema: {e:?}"));
    }
    outcome
}

/// The events raised since the last call, each checked against its schema.
fn events(game: &mut Game) -> Vec<(&'static str, Value)> {
    let events = game.take_events();
    for (method, params) in &events {
        check_schema(&format!("event.{}", method.replace('/', ".")), params)
            .unwrap_or_else(|e| panic!("{method} {params} breaks its schema: {e:?}"));
    }
    events
}

fn methods(events: &[(&'static str, Value)]) -> Vec<&'static str> {
    events.iter().map(|(m, _)| *m).collect()
}

fn code(outcome: Result<Value, RpcError>) -> ErrorCode {
    outcome.expect_err("an error").code
}

pub(crate) fn float_field(
    game: &mut Game,
    session: &mut Session,
    edict: usize,
    name: &str,
) -> Value {
    let result = call(
        game,
        session,
        "inspect",
        &json!({ "what": "edict", "edict": edict }),
    )
    .unwrap();
    result["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == name)
        .map_or(Value::Null, |f| f["value"]["value"].clone())
}

// spec BRIDGE-2.24: the game offers every command it implements, and no other
#[test]
fn the_game_offers_its_commands() {
    let (mut game, mut session) = game();
    let reply = session.handle(
        &mut game,
        request(
            5,
            "initialize",
            &json!({ "protocolVersion": "3.0", "client": { "name": "again" } }),
        ),
    );
    drop(reply);
    let (mut fresh, mut session) = (game_with("").0, Session::new());
    let reply = session.handle(
        &mut fresh,
        request(
            1,
            "initialize",
            &json!({ "protocolVersion": "3.0", "client": { "name": "test" } }),
        ),
    );
    let Some(Message::Response {
        outcome: Ok(result),
        ..
    }) = reply.response
    else {
        panic!("initialize was not answered");
    };
    let capabilities = &result["capabilities"];
    for command in super::commands::COMMANDS {
        assert_eq!(capabilities[command], true, "{command}");
    }
    assert_eq!(capabilities["reload"], true, "P3-03");
}

// spec BRIDGE-3.1: progs/loaded names the progs and its counts; map/loaded the map and its
// entities in use
#[test]
fn loading_announces_the_progs_and_the_map() {
    let (mut game, _session) = game();
    game.announce("progs.dat", "test");
    let raised = events(&mut game);
    assert_eq!(methods(&raised), ["progs/loaded", "map/loaded"]);
    let progs = Progs::read(game.progs()).unwrap();
    assert_eq!(raised[0].1["path"], "progs.dat");
    assert_eq!(raised[0].1["crc"], progs.header().crc);
    assert_eq!(raised[0].1["functions"], progs.header().numfunctions);
    // The world, the player and the crate.
    assert_eq!(raised[1].1["entities"], 3);
}

// spec BRIDGE-4.9: pause stops the server clock and resume starts it, each answered with the
// time
// spec BRIDGE-3.3: pause and resume each send state/changed
#[test]
fn pause_and_resume_stop_and_start_the_clock() {
    let (mut game, mut session) = game();
    assert!(game.frame(0.1));
    let before = game.world().time();
    let paused = call(&mut game, &mut session, "pause", &json!({})).unwrap();
    assert_eq!(paused["time"], before);
    assert!(!game.frame(0.1), "no frame runs while paused");
    assert_eq!(game.world().time(), before);
    let raised = events(&mut game);
    let state: Vec<&Value> = raised
        .iter()
        .filter(|(m, _)| *m == "state/changed")
        .map(|(_, p)| p)
        .collect();
    assert_eq!(state.len(), 1);
    assert_eq!(state[0]["state"], "paused");
    assert_eq!(state[0]["reason"], "pause");

    call(&mut game, &mut session, "resume", &json!({})).unwrap();
    assert_eq!(events(&mut game).last().unwrap().1["state"], "running");
    assert!(game.frame(0.1));
    assert!(game.world().time() > before);
}

// spec BRIDGE-4.3: step needs the host paused; a frame step runs one frame and stays paused
// spec BRIDGE-3.3: a step ends with state/changed to paused, reason step
#[test]
fn step_runs_one_frame_while_paused() {
    let (mut game, mut session) = game();
    let running = call(&mut game, &mut session, "step", &json!({ "kind": "frame" }));
    assert_eq!(code(running), ErrorCode::NotPaused);
    call(&mut game, &mut session, "pause", &json!({})).unwrap();
    events(&mut game);
    let before = game.world().time();
    let stepped = call(&mut game, &mut session, "step", &json!({ "kind": "frame" })).unwrap();
    assert!(stepped["time"].as_f64().unwrap() > before);
    let raised = events(&mut game);
    let (method, last) = raised.last().unwrap();
    assert_eq!(*method, "state/changed");
    assert_eq!(last["state"], "paused");
    assert_eq!(last["reason"], "step");
    assert!(!game.frame(0.1), "still paused");
    // spec WORLD-9.3: a statement step from between two frames stops at the next frame's
    // first statement, here StartFrame's
    call(
        &mut game,
        &mut session,
        "step",
        &json!({ "kind": "statement" }),
    )
    .unwrap();
    let raised = events(&mut game);
    let (_, last) = raised.last().unwrap();
    assert_eq!(last["reason"], "step");
    assert_eq!(last["location"]["function"], "StartFrame");
    let bad = call(
        &mut game,
        &mut session,
        "step",
        &json!({ "kind": "sideways" }),
    );
    assert_eq!(code(bad), ErrorCode::InvalidParams);
}

// spec BRIDGE-4.4: while running a field is set now; while paused on resume, in order; a
// value of another type is refused at once and not applied
// spec BRIDGE-3.2: a field set while paused is reported when it is applied
#[test]
fn field_set_applies_now_or_on_resume() {
    let (mut game, mut session) = game();
    let set = |game: &mut Game, session: &mut Session, value: f64| {
        call(
            game,
            session,
            "field/set",
            &json!({ "edict": 2, "field": "count", "value": { "type": "float", "value": value } }),
        )
    };
    assert_eq!(set(&mut game, &mut session, 5.0).unwrap()["applied"], "now");
    assert_eq!(float_field(&mut game, &mut session, 2, "count"), 5.0);
    let changed = events(&mut game);
    assert_eq!(methods(&changed), ["edict/changed"]);
    // The field, and the bounds relinking the edict writes (WORLD-3).
    let names: Vec<&Value> = changed[0].1["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["name"])
        .collect();
    assert!(names.contains(&&json!("count")), "{names:?}");

    call(&mut game, &mut session, "pause", &json!({})).unwrap();
    events(&mut game);
    assert_eq!(
        set(&mut game, &mut session, 6.0).unwrap()["applied"],
        "on_resume"
    );
    assert_eq!(
        set(&mut game, &mut session, 7.0).unwrap()["applied"],
        "on_resume"
    );
    assert_eq!(
        float_field(&mut game, &mut session, 2, "count"),
        5.0,
        "held"
    );
    assert!(events(&mut game).is_empty());
    let wrong = call(
        &mut game,
        &mut session,
        "field/set",
        &json!({ "edict": 2, "field": "count", "value": { "type": "vector", "value": [1, 2, 3] } }),
    );
    assert_eq!(code(wrong), ErrorCode::BadValue);
    call(&mut game, &mut session, "resume", &json!({})).unwrap();
    assert_eq!(
        float_field(&mut game, &mut session, 2, "count"),
        7.0,
        "in order"
    );
    let resumed = events(&mut game);
    assert_eq!(methods(&resumed), ["edict/changed", "state/changed"]);
}

// spec BRIDGE-4.5: an edict not in use is answered with no such edict, whatever the command
#[test]
fn an_edict_not_in_use_is_refused() {
    let (mut game, mut session) = game();
    let float = json!({ "type": "float", "value": 1 });
    for (method, params) in [
        ("inspect", json!({ "what": "edict", "edict": 40 })),
        (
            "field/set",
            json!({ "edict": 40, "field": "count", "value": float }),
        ),
        ("entity/edit", json!({ "edict": 40, "keyvalues": [] })),
        ("entity/remove", json!({ "edict": 40 })),
    ] {
        assert_eq!(
            code(call(&mut game, &mut session, method, &params)),
            ErrorCode::NoSuchEdict,
            "{method}"
        );
    }
}

// spec BRIDGE-4.9: inspect reads an edict's classname and fields, the named globals, and the
// edicts in use with classname, model and origin
// spec BRIDGE-4.3: the stack needs the host paused; the rest run at any time
#[test]
fn inspect_reads_edicts_globals_and_the_entity_list() {
    let (mut game, mut session) = game();
    let edict = call(
        &mut game,
        &mut session,
        "inspect",
        &json!({ "what": "edict", "edict": 2 }),
    )
    .unwrap();
    assert_eq!(edict["classname"], "item_crate");
    assert_eq!(float_field(&mut game, &mut session, 2, "count"), 3.0);
    let globals = call(
        &mut game,
        &mut session,
        "inspect",
        &json!({ "what": "globals" }),
    )
    .unwrap();
    assert!(
        globals["globals"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["name"] == "frames")
    );
    let list = call(
        &mut game,
        &mut session,
        "inspect",
        &json!({ "what": "entities" }),
    )
    .unwrap();
    let entities = list["entities"].as_array().unwrap();
    assert_eq!(entities.len(), 3);
    assert_eq!(entities[2]["classname"], "item_crate");
    assert_eq!(entities[2]["origin"], json!([0.0, 0.0, 40.0]));
    let stack = call(
        &mut game,
        &mut session,
        "inspect",
        &json!({ "what": "stack" }),
    );
    assert_eq!(code(stack), ErrorCode::NotPaused);
    call(&mut game, &mut session, "pause", &json!({})).unwrap();
    let stack = call(
        &mut game,
        &mut session,
        "inspect",
        &json!({ "what": "stack" }),
    )
    .unwrap();
    assert_eq!(stack["stack"], json!([]));
}

// spec BRIDGE-4.9: an entity is spawned from a classname and key-values as the map spawns
// one, edited the same way, and removed; the world and the player are never removed
// spec BRIDGE-3.1: spawning and removing send edict/spawned and edict/removed
#[test]
fn entities_are_spawned_edited_and_removed() {
    let (mut game, mut session) = game();
    let spawned = call(
        &mut game,
        &mut session,
        "entity/spawn",
        &json!({ "classname": "item_crate", "keyvalues": [{ "key": "origin", "value": "8 0 40" }] }),
    )
    .unwrap();
    let n = usize::try_from(spawned["edict"].as_u64().unwrap()).unwrap();
    let raised = events(&mut game);
    assert_eq!(raised[0].0, "edict/spawned");
    assert_eq!(raised[0].1["edict"], n);
    assert_eq!(raised[0].1["classname"], "item_crate");
    assert_eq!(float_field(&mut game, &mut session, n, "count"), 3.0);

    let edited = call(
        &mut game,
        &mut session,
        "entity/edit",
        &json!({ "edict": n, "keyvalues": [{ "key": "count", "value": "9" }] }),
    )
    .unwrap();
    assert_eq!(edited["applied"], "now");
    assert_eq!(float_field(&mut game, &mut session, n, "count"), 9.0);
    call(&mut game, &mut session, "pause", &json!({})).unwrap();
    let held = call(
        &mut game,
        &mut session,
        "entity/edit",
        &json!({ "edict": n, "keyvalues": [{ "key": "count", "value": "4" }] }),
    )
    .unwrap();
    assert_eq!(held["applied"], "on_resume");
    call(&mut game, &mut session, "resume", &json!({})).unwrap();
    assert_eq!(float_field(&mut game, &mut session, n, "count"), 4.0);
    events(&mut game);

    call(
        &mut game,
        &mut session,
        "entity/remove",
        &json!({ "edict": n }),
    )
    .unwrap();
    assert_eq!(methods(&events(&mut game)), ["edict/removed"]);
    for kept in [0, 1] {
        let refused = call(
            &mut game,
            &mut session,
            "entity/remove",
            &json!({ "edict": kept }),
        );
        assert_eq!(code(refused), ErrorCode::InvalidParams);
    }
    let unknown = call(
        &mut game,
        &mut session,
        "entity/spawn",
        &json!({ "classname": "nonesuch" }),
    );
    assert_eq!(code(unknown), ErrorCode::InvalidParams);
}

// spec BRIDGE-4.13: the map editor names an entity by its place in the map's list: one spawned
// at a place moves the later ones on, one removed moves them back, and one in no edict is
// refused for an edit and removed from the list alone
#[test]
fn map_entities_are_named_by_their_place() {
    let (mut game, mut session) = game();
    let edit = |game: &mut Game, session: &mut Session, place: usize, count: &str| {
        call(
            game,
            session,
            "entity/edit",
            &json!({ "map_entity": place, "keyvalues": [{ "key": "count", "value": count }] }),
        )
    };
    edit(&mut game, &mut session, 1, "7").unwrap();
    assert_eq!(float_field(&mut game, &mut session, 2, "count"), 7.0);

    let spawned = call(
        &mut game,
        &mut session,
        "entity/spawn",
        &json!({ "classname": "item_crate", "map_entity": 1 }),
    )
    .unwrap();
    let n = usize::try_from(spawned["edict"].as_u64().unwrap()).unwrap();
    edit(&mut game, &mut session, 1, "5").unwrap();
    assert_eq!(float_field(&mut game, &mut session, n, "count"), 5.0);
    edit(&mut game, &mut session, 2, "8").unwrap();
    assert_eq!(float_field(&mut game, &mut session, 2, "count"), 8.0);

    let remove = |game: &mut Game, session: &mut Session, place: usize| {
        call(
            game,
            session,
            "entity/remove",
            &json!({ "map_entity": place }),
        )
    };
    remove(&mut game, &mut session, 1).unwrap();
    edit(&mut game, &mut session, 1, "6").unwrap();
    assert_eq!(float_field(&mut game, &mut session, 2, "count"), 6.0);
    remove(&mut game, &mut session, 1).unwrap();
    assert_eq!(
        code(edit(&mut game, &mut session, 1, "1")),
        ErrorCode::NoSuchEdict
    );
    assert_eq!(remove(&mut game, &mut session, 9).unwrap(), json!({}));

    // A failed spawn still takes its place, in no edict.
    let failed = call(
        &mut game,
        &mut session,
        "entity/spawn",
        &json!({ "classname": "nonesuch", "map_entity": 1 }),
    );
    assert_eq!(code(failed), ErrorCode::InvalidParams);
    assert_eq!(
        code(edit(&mut game, &mut session, 1, "1")),
        ErrorCode::NoSuchEdict
    );
    let neither = call(&mut game, &mut session, "entity/remove", &json!({}));
    assert_eq!(code(neither), ErrorCode::InvalidParams);
    // A place written as a float is not a place, and nothing is spawned or listed.
    let float = call(
        &mut game,
        &mut session,
        "entity/spawn",
        &json!({ "classname": "item_crate", "map_entity": 2.0 }),
    );
    assert_eq!(code(float), ErrorCode::InvalidParams);
}

// spec BRIDGE-3.6: a game started paused runs no frame, says it is paused with reason pause,
// and goes on when it is resumed
#[test]
fn a_game_started_paused_waits_for_resume() {
    let (mut game, mut session) = game();
    let before = game.world().time();
    game.start_paused();
    assert!(game.paused());
    assert!(!game.frame(0.1), "no frame runs");
    assert_eq!(game.world().time().to_bits(), before.to_bits());
    let events = game.take_events();
    let (name, params) = events.last().unwrap();
    assert_eq!(*name, "state/changed");
    assert_eq!(
        (params["state"].as_str(), params["reason"].as_str()),
        (Some("paused"), Some("pause"))
    );
    call(&mut game, &mut session, "resume", &json!({})).unwrap();
    assert!(game.frame(0.1), "resumed, a frame runs");
}

// spec BRIDGE-4.9: spawn player at moves the player to the origin and angles
#[test]
fn the_player_is_moved() {
    let (mut game, mut session) = game();
    let moved = call(
        &mut game,
        &mut session,
        "player/spawn_at",
        &json!({ "origin": [64, 32, 24], "angles": [0, 90, 0] }),
    )
    .unwrap();
    assert_eq!(moved["edict"], 1);
    // spec BRIDGE-4.19: the result says where the player was put: the point when no room
    // is asked for or `exact` is, and with `find` the point when it is free (the refusal is
    // the simulation's test and the bridge client's)
    assert_eq!(moved["origin"], json!([64.0, 32.0, 24.0]));
    let found = call(
        &mut game,
        &mut session,
        "player/spawn_at",
        &json!({ "origin": [64, 32, 24], "room": "find" }),
    )
    .unwrap();
    assert_eq!(found["origin"], json!([64.0, 32.0, 24.0]));
    let exact = json!({ "origin": [30000, 30000, 30000], "room": "exact" });
    let put = call(&mut game, &mut session, "player/spawn_at", &exact).unwrap();
    assert_eq!(put["origin"], json!([30000.0, 30000.0, 30000.0]));
    call(
        &mut game,
        &mut session,
        "player/spawn_at",
        &json!({ "origin": [64, 32, 24], "angles": [0, 90, 0] }),
    )
    .unwrap();
    let result = call(
        &mut game,
        &mut session,
        "inspect",
        &json!({ "what": "edict", "edict": 1 }),
    )
    .unwrap();
    let origin = result["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "origin")
        .unwrap();
    assert_eq!(origin["value"]["value"], json!([64.0, 32.0, 24.0]));
}

// spec BRIDGE-4.9: a console command's output comes back as console/line events
#[test]
fn console_output_comes_back_as_lines() {
    let (mut game, mut session) = game();
    let result = call(
        &mut game,
        &mut session,
        "console",
        &json!({ "command": "nosuch; \"me\" now; color" }),
    )
    .unwrap();
    assert_eq!(result, json!({}));
    let lines = events(&mut game);
    assert_eq!(methods(&lines), ["console/line"; 4]);
    assert_eq!(lines[0].1["text"], "Unknown command \"nosuch\"");
    assert_eq!(lines[1].1["text"], "Unknown command \"me\"");
    assert_eq!(lines[2].1["text"], "\"color\" is \"0 0\"", "one line each");
    assert_eq!(lines[3].1["text"], "color <0-13> [0-13]");
}

// spec BRIDGE-3.1: each frame reports the fields written during it
// spec BRIDGE-3.3: a frame that fails sends qc/error, then state/changed to paused with
// reason error, at the failing function
#[test]
fn a_frame_reports_changes_and_a_failure_pauses() {
    let (mut game, _session) = game();
    assert!(game.frame(0.1));
    let changed = events(&mut game);
    assert!(changed.iter().all(|(m, _)| *m == "edict/changed"));

    let (mut failing, _session) = game_with("{\n\"classname\" \"info_fail\"\n}\n");
    events(&mut failing);
    for _ in 0..5 {
        failing.frame(0.1);
    }
    let raised = events(&mut failing);
    let at = raised
        .iter()
        .position(|(m, _)| *m == "qc/error")
        .expect("a qc/error");
    assert_eq!(raised[at].1["location"]["function"], "broken");
    let (method, paused) = &raised[at + 1];
    assert_eq!(*method, "state/changed");
    assert_eq!(paused["reason"], "error");
    assert!(!failing.frame(0.1), "paused");
}

// spec BRIDGE-2.5: shutdown stops the game
#[test]
fn shutdown_stops_the_game() {
    let (mut game, mut session) = game();
    assert!(!game.stopped());
    session.handle(&mut game, request(9, "shutdown", &json!({})));
    assert!(game.stopped());
}

/// The eye at `origin` looking along `angles`, a square view with GLQuake's `fov 90`.
fn eye(origin: [f32; 3], angles: [f32; 3]) -> Eye {
    Eye {
        origin: Vec3::from(origin),
        angles,
        fov_x: 90.0,
        aspect: 1.0,
    }
}

// spec BRIDGE-4.9: pick names the edict under a point of the window and where the ray stops;
// the world, or nothing, names no edict
#[test]
fn pick_finds_the_edict_under_a_point() {
    let (mut game, mut session) = game();
    let early = call(
        &mut game,
        &mut session,
        "pick",
        &json!({ "x": 0.5, "y": 0.5 }),
    );
    assert_eq!(code(early), ErrorCode::InternalError, "nothing drawn yet");
    game.set_eye(eye([-100.0, 0.0, 40.0], [0.0, 0.0, 0.0]));
    let hit = call(
        &mut game,
        &mut session,
        "pick",
        &json!({ "x": 0.5, "y": 0.5 }),
    )
    .unwrap();
    assert_eq!(hit["edict"], 2, "the crate");
    let x = hit["point"][0].as_f64().unwrap();
    assert!((x + 8.0).abs() < 0.1, "{hit}");
    // The bottom of the view looks 45 degrees down, at the floor.
    let floor = call(
        &mut game,
        &mut session,
        "pick",
        &json!({ "x": 0.5, "y": 1.0 }),
    )
    .unwrap();
    assert_eq!(floor.get("edict"), None);
    assert!(floor["point"][2].as_f64().unwrap().abs() < 0.1, "{floor}");
    let up = call(
        &mut game,
        &mut session,
        "pick",
        &json!({ "x": 0.5, "y": 0.0 }),
    )
    .unwrap();
    assert_eq!(up, json!({}), "nothing above");
}

// spec BRIDGE-3.5: a click in the paused game sends edict/picked with the edict under it, a
// click at nothing sends nothing, and a running game's click picks nothing
#[test]
fn a_click_in_the_paused_game_picks_the_edict_under_it() {
    let (mut game, mut session) = game();
    game.set_eye(eye([-100.0, 0.0, 40.0], [0.0, 0.0, 0.0]));
    game.clicked(0.5, 0.5);
    assert!(
        events_named(&mut game, "edict/picked").is_empty(),
        "running"
    );
    call(&mut game, &mut session, "pause", &json!({})).unwrap();
    let _ = events(&mut game);
    game.clicked(0.5, 0.5);
    let picked = events(&mut game);
    assert_eq!(methods(&picked), ["edict/picked"]);
    assert_eq!(picked[0].1["edict"], 2, "the crate");
    game.clicked(0.5, 0.0);
    assert!(events(&mut game).is_empty(), "nothing above");
    assert!(game.paused(), "a click runs no frame and keeps the pause");
}

fn frame(width: u32, height: u32) -> Frame {
    Frame {
        width,
        height,
        rgba: vec![128; usize::try_from(width * height * 4).unwrap()],
    }
}

// spec BRIDGE-4.9: a screenshot waits for the next frame drawn, then is answered with it as a
// PNG at the size asked; each waiting request gets its own response
#[test]
fn a_screenshot_is_answered_with_the_next_frame() {
    let (mut game, mut session) = game();
    assert!(!game.wants_screenshot());
    let reply = session.handle(&mut game, request(7, "screenshot", &json!({})));
    assert_eq!(reply.response, None, "answered later");
    let sized = request(8, "screenshot", &json!({ "width": 2, "height": 3 }));
    assert_eq!(session.handle(&mut game, sized).response, None);
    assert!(game.wants_screenshot());
    assert!(game.take_responses().is_empty());
    game.screenshot_taken(&frame(4, 4));
    assert!(!game.wants_screenshot());
    let responses = game.take_responses();
    assert_eq!(responses.len(), 2);
    let sizes: Vec<(Id, Value, Value)> = responses
        .into_iter()
        .map(|(id, outcome)| {
            let result = outcome.unwrap();
            check_schema("screenshot.result", &result).unwrap();
            (id, result["width"].clone(), result["height"].clone())
        })
        .collect();
    assert_eq!(
        sizes,
        [
            (Id::Number(7), json!(4), json!(4)),
            (Id::Number(8), json!(2), json!(3))
        ]
    );
}

// spec BRIDGE-3.1: a level change keeps what the old level owed the client: its events
// first, then the new level's, and the screenshots still waiting for a frame
#[test]
fn the_next_level_carries_what_the_last_one_owed() {
    let (mut old, mut session) = game();
    old.announce("progs.dat", "old");
    let reply = session.handle(&mut old, request(7, "screenshot", &json!({})));
    assert_eq!(reply.response, None);
    let (mut next, _) = game();
    next.announce("progs.dat", "next");
    next.carry_from(old);
    let maps: Vec<Value> = next
        .take_events()
        .into_iter()
        .filter(|(method, _)| *method == "map/loaded")
        .map(|(_, params)| params["map"].clone())
        .collect();
    assert_eq!(maps, [json!("old"), json!("next")]);
    assert!(next.wants_screenshot());
    // spec BRIDGE-3.6: a level loaded while the game is paused is paused, and one loaded
    // while it runs runs
    assert!(!next.paused());
    let (mut paused, _) = game();
    paused.start_paused();
    let (mut level, _) = game();
    level.carry_from(paused);
    assert!(level.paused());
    assert!(!level.frame(0.1), "no frame runs on the new level");
    next.screenshot_taken(&frame(1, 1));
    let responses = next.take_responses();
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].0, Id::Number(7));
}

// spec BRIDGE-2.24: a headless host with a GPU device draws offscreen, so it offers screenshot
// as the window does; a frame it could not draw answers each waiting screenshot with an error
#[test]
fn an_offscreen_host_offers_screenshot_and_reports_a_failed_frame() {
    let (mut game, mut session) = game();
    game.set_screen(Screen::Offscreen);
    let capabilities = game.capabilities();
    for command in super::commands::COMMANDS {
        assert_eq!(
            capabilities.accepts(command),
            command != "window/place",
            "{command}"
        );
    }
    for id in [7, 8] {
        let reply = session.handle(&mut game, request(id, "screenshot", &json!({})));
        assert!(reply.response.is_none(), "answered after the next frame");
    }
    assert!(game.wants_screenshot());
    game.screenshot_failed("the GPU did not finish the frame");
    assert!(!game.wants_screenshot());
    let responses = game.take_responses();
    let ids: Vec<_> = responses.iter().map(|(id, _)| id.clone()).collect();
    assert_eq!(ids, [Id::Number(7), Id::Number(8)]);
    for (_, outcome) in responses {
        let error = outcome.unwrap_err();
        assert_eq!(error.code, ErrorCode::InternalError);
        assert!(
            error.message.contains("did not finish"),
            "{}",
            error.message
        );
    }
}

// spec BRIDGE-2.24: a headless host with no GPU device draws nothing, so it leaves screenshot
// out of its capabilities and the session refuses one as unsupported; the rest are as the
// window's
#[test]
fn a_headless_host_with_no_device_offers_no_screenshot() {
    let (mut game, mut session) = game();
    game.set_screen(Screen::Headless);
    let capabilities = game.capabilities();
    for command in super::commands::COMMANDS {
        assert_eq!(
            capabilities.accepts(command),
            !matches!(command, "screenshot" | "window/place"),
            "{command}"
        );
    }
    let reply = session.handle(&mut game, request(7, "screenshot", &json!({})));
    let Some(Message::Response {
        outcome: Err(error),
        ..
    }) = reply.response
    else {
        panic!("a headless screenshot was not refused");
    };
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert!(!game.wants_screenshot());
}

// spec BRIDGE-3.3: a step whose frame fails pauses once, with reason error, not step
#[test]
fn a_failed_step_pauses_once_for_the_error() {
    let (mut game, mut session) = game_with("{\n\"classname\" \"info_fail\"\n}\n");
    call(&mut game, &mut session, "pause", &json!({})).unwrap();
    events(&mut game);
    let mut raised = Vec::new();
    for _ in 0..10 {
        call(&mut game, &mut session, "step", &json!({ "kind": "frame" })).unwrap();
        raised.extend(events(&mut game));
        if raised.iter().any(|(m, _)| *m == "qc/error") {
            break;
        }
    }
    let at = raised
        .iter()
        .position(|(m, _)| *m == "qc/error")
        .expect("a qc/error");
    let after: Vec<&Value> = raised[at..]
        .iter()
        .filter(|(m, _)| *m == "state/changed")
        .map(|(_, p)| p)
        .collect();
    assert_eq!(after.len(), 1, "{raised:?}");
    assert_eq!(after[0]["reason"], "error");
}

// spec BRIDGE-3.1: a game no client hears records no edict changes
#[test]
fn a_game_played_alone_records_no_changes() {
    let bytes = progs();
    let progs_read = Progs::read(&bytes).unwrap();
    let lump = format!("{{\n\"classname\" \"worldspawn\"\n}}\n{CRATE}");
    let map = floor(Box::leak(lump.into_bytes().into_boxed_slice()));
    let mut world = World::load(
        &progs_read,
        "test",
        &map,
        Rc::new(|_| None),
        LoadOptions::default(),
    )
    .unwrap();
    world.connect(&progs_read).unwrap();
    let mut game = Game::new(world, bytes.clone(), Reporting::Off);
    for _ in 0..3 {
        assert!(game.frame(0.1));
    }
    assert!(game.take_events().is_empty());
}

// spec BRIDGE-4.4: a field set moves the edict in the world too: a pick finds it at its new
// origin, not its old one
#[test]
fn a_moved_edict_is_found_where_it_now_is() {
    let (mut game, mut session) = game();
    call(
        &mut game,
        &mut session,
        "field/set",
        &json!({ "edict": 2, "field": "origin", "value": { "type": "vector", "value": [0, 200, 40] } }),
    )
    .unwrap();
    game.set_eye(eye([-100.0, 0.0, 40.0], [0.0, 0.0, 0.0]));
    let old = call(
        &mut game,
        &mut session,
        "pick",
        &json!({ "x": 0.5, "y": 0.5 }),
    )
    .unwrap();
    assert_eq!(old.get("edict"), None, "{old}");
    game.set_eye(eye([-100.0, 200.0, 40.0], [0.0, 0.0, 0.0]));
    let new = call(
        &mut game,
        &mut session,
        "pick",
        &json!({ "x": 0.5, "y": 0.5 }),
    )
    .unwrap();
    assert_eq!(new["edict"], 2, "{new}");
}

// spec PHYS-10.4: changelevel names the next level, and the player carries the parms
// SetChangeParms leaves; no level is asked for before it
#[test]
fn a_level_change_carries_the_players_parms() {
    let (mut idle, _session) = game();
    for _ in 0..3 {
        idle.frame(0.1);
    }
    assert!(idle.host_action().is_none());
    let (mut game, _session) = game_with("{\n\"classname\" \"info_exit\"\n}\n");
    let mut change = None;
    for _ in 0..10 {
        game.frame(0.1);
        change = level(game.host_action());
        if change.is_some() {
            break;
        }
    }
    let next = change.expect("a level change");
    assert_eq!(next.map, "e1m2");
    assert_eq!(
        next.host,
        game.world().host_state(),
        "the host's state goes on"
    );
    assert_eq!(
        next.carried.map(|kept| kept.parms()[0]),
        Some(100.0),
        "parm1 is the player's health"
    );
    assert!(game.host_action().is_none(), "taken once");
}

// spec PHYS-10.6: restart asks for this level again, with the parms it was entered with: none
// in a new game
#[test]
fn a_restart_loads_this_level_again() {
    let (mut game, _session) = game_with("{\n\"classname\" \"info_restart\"\n}\n");
    let mut change = None;
    for _ in 0..10 {
        game.frame(0.1);
        change = level(game.host_action());
        if change.is_some() {
            break;
        }
    }
    let next = change.expect("a restart");
    assert_eq!(next.map, "test");
    assert!(next.carried.is_none(), "a new game carries nothing");
}

// spec FTEBI-33.9: `changelevel` with `.` starts this level again, at another start spot when it
// names one
// spec FTEBI-50.5: after `changelevel . .` the players come back as they are now
#[test]
fn a_level_changes_to_itself() {
    let fteqw = GameProfile::new(qc_progs::Game::Quake, Engine::Fteqw).unwrap();
    let asked = |command: &str| {
        let (mut game, _session) = game_on(fteqw, "");
        game.frame(0.1);
        game.world_mut().console(command);
        game.frame(0.1);
        let next = level(game.host_action()).expect("a level");
        assert_eq!(next.map, "test");
        assert!(next.carried.is_some(), "the clients stay");
        next
    };
    let restart = asked("restart\n");
    assert_eq!(restart.spot, None);
    let same = asked("changelevel .\n");
    assert_eq!((same.spot, &same.carried), (None, &restart.carried));
    let north = asked("changelevel . north\n");
    assert_eq!(north.spot.as_deref(), Some("north"));
    assert_eq!(north.carried, restart.carried);
    let kept = asked("changelevel . .\n");
    assert_eq!(kept.spot, None);
    assert_ne!(kept.carried, restart.carried);
}

/// The level `action` asks for, if it asks for one.
fn level(action: Option<HostAction>) -> Option<NextLevel> {
    match action {
        Some(HostAction::Level(next)) => Some(next),
        _ => None,
    }
}

/// The line `text` starts on in [`SOURCE`], counted from 1: the test progs' `t.qc`.
pub(crate) fn source_line(text: &str) -> i64 {
    let at = SOURCE.find(text).unwrap();
    i64::try_from(SOURCE.get(..at).unwrap().matches('\n').count() + 1).unwrap()
}

/// The events since the last call with method `method`.
pub(crate) fn events_named(game: &mut Game, method: &str) -> Vec<Value> {
    game.take_events()
        .into_iter()
        .filter(|(m, _)| *m == method)
        .map(|(_, params)| params)
        .collect()
}

// spec WORLD-9.6, WORLD-9.4: a breakpoint at a line of a monster's think stops the frame there,
// raising breakpoint/hit with its location and self, then state/changed to paused
// spec WORLD-9.3, WORLD-9.2: stepping over and out replays the frame; resume runs it on
// spec WORLD-9.5: self's fields are inspected and watched where it stopped
#[test]
fn a_scripted_debug_session() {
    let dog = "{\n\"classname\" \"monster_dog\"\n\"origin\" \"0 0 40\"\n}\n";
    let (mut game, mut session) = game_with(dog);
    let line = source_line("    self.health = 50;");
    let set = call(
        &mut game,
        &mut session,
        "breakpoint/set",
        &json!({ "file": "t.qc", "line": line }),
    )
    .unwrap();
    assert_eq!(set["location"]["function"], "dog_think");
    assert_eq!(set["location"]["line"], line);
    let id = set["id"].clone();
    let missing = call(
        &mut game,
        &mut session,
        "breakpoint/set",
        &json!({ "file": "t.qc", "line": 10_000 }),
    );
    assert_eq!(missing.unwrap_err().code, ErrorCode::NoSuchBreakpoint);

    // The dog thinks within a frame or two and stops on the breakpoint's line.
    for _ in 0..5 {
        let ran = game.frame(0.1);
        if game.state == super::State::Paused {
            assert!(
                !ran,
                "the stopped frame has not run, so the client's clock stands"
            );
            assert!(
                game.world_mut()
                    .take_messages(qs_sim::ClientId::FIRST)
                    .packets
                    .is_empty(),
                "nor are its first messages sent"
            );
            break;
        }
    }
    let hits = events_named(&mut game, "breakpoint/hit");
    assert_eq!(hits.len(), 1, "one hit");
    assert_eq!(hits[0]["breakpoint"], id);
    assert_eq!(hits[0]["self"], json!(2), "the dog is edict 2");
    assert_eq!(hits[0]["location"]["line"], line);
    assert!(!game.frame(0.1), "paused, no frame runs");
    // spec BRIDGE-4.6: what changes the world at once waits until the frame has ended
    for (method, params) in [
        ("console", json!({ "command": "sv_gravity 1" })),
        ("entity/spawn", json!({ "classname": "info_null" })),
        ("entity/remove", json!({ "edict": 2 })),
        (
            "player/spawn_at",
            json!({ "origin": [0, 0, 0], "angles": [0, 0, 0] }),
        ),
    ] {
        let refused = call(&mut game, &mut session, method, &params).unwrap_err();
        assert_eq!(refused.code, ErrorCode::StoppedInFrame, "{method}");
    }

    // inspect self and watch it, where it stopped: frags has gone up, health not yet set.
    let watched = |game: &mut Game, session: &mut Session, text: &str| {
        call(game, session, "evaluate", &json!({ "expression": text })).unwrap()["value"].clone()
    };
    assert_eq!(
        watched(&mut game, &mut session, "self.frags"),
        json!({ "type": "float", "value": 1.0 })
    );
    assert_eq!(
        watched(&mut game, &mut session, "self.health"),
        json!({ "type": "float", "value": 0.0 })
    );
    let fields = call(
        &mut game,
        &mut session,
        "inspect",
        &json!({ "what": "edict", "edict": 2 }),
    )
    .unwrap();
    let frags = fields["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "frags")
        .unwrap()["value"]
        .clone();
    assert_eq!(frags, json!({ "type": "float", "value": 1.0 }));
    let stack = call(
        &mut game,
        &mut session,
        "inspect",
        &json!({ "what": "stack" }),
    )
    .unwrap();
    assert_eq!(stack["stack"][0]["function"], "dog_think");
    assert_eq!(stack["stack"][0]["index"], 0);

    // over: the line runs, and it stops on the next.
    call(&mut game, &mut session, "step", &json!({ "kind": "over" })).unwrap();
    assert_eq!(
        watched(&mut game, &mut session, "self.health"),
        json!({ "type": "float", "value": 50.0 })
    );
    let changed = events_named(&mut game, "state/changed");
    assert_eq!(changed.last().unwrap()["reason"], "step");
    assert_eq!(
        changed.last().unwrap()["location"]["line"],
        source_line("    growl();")
    );

    // in, then out of growl.
    call(&mut game, &mut session, "step", &json!({ "kind": "in" })).unwrap();
    let stack = call(
        &mut game,
        &mut session,
        "inspect",
        &json!({ "what": "stack" }),
    )
    .unwrap();
    assert_eq!(stack["stack"][0]["function"], "growl");
    assert_eq!(stack["stack"][1]["function"], "dog_think");
    call(&mut game, &mut session, "step", &json!({ "kind": "out" })).unwrap();
    assert_eq!(
        watched(&mut game, &mut session, "self.count"),
        json!({ "type": "float", "value": 9.0 })
    );

    // resume: the frame runs on and the game runs; the next think stops again.
    call(
        &mut game,
        &mut session,
        "breakpoint/clear",
        &json!({ "id": id }),
    )
    .unwrap();
    assert_eq!(
        call(
            &mut game,
            &mut session,
            "breakpoint/clear",
            &json!({ "id": id })
        )
        .unwrap_err()
        .code,
        ErrorCode::NoSuchBreakpoint
    );
    call(&mut game, &mut session, "resume", &json!({})).unwrap();
    assert_eq!(game.state, super::State::Running);
    for _ in 0..4 {
        assert!(game.frame(0.1));
    }
    assert!(
        events_named(&mut game, "breakpoint/hit").is_empty(),
        "cleared"
    );
}

// spec WORLD-9.6: with no debugger a frame runs for the frametime it is given, as without one
#[test]
fn a_frame_runs_for_its_frametime() {
    let (mut game, _session) = game();
    let start = game.world().time();
    assert!(game.frame(0.05));
    assert!(game.frame(0.025));
    let ran = game.world().time() - start;
    assert!((ran - 0.075).abs() < 1e-6, "ran {ran}");
}

/// Gives `game` the search path a reload reads: `progs.dat` and `progs.lno` of `source`.
fn serve(game: &mut Game, source: &str) {
    let (bytes, lno) = progs_of(source);
    let lno = lno.write().unwrap();
    game.set_files(Rc::new(move |name: &str| match name {
        "progs.dat" => Some(bytes.clone()),
        "progs.lno" => Some(lno.clone()),
        _ => None,
    }));
}

/// The dog's `frags` after the frames run so far.
fn dog_frags(game: &Game) -> f32 {
    let progs = Progs::read(game.progs()).unwrap();
    game.world()
        .edict_fields(&progs, 2)
        .unwrap()
        .into_iter()
        .find(|f| f.name == "frags")
        .map(|f| match f.value {
            qs_sim::QcValue::Float(value) => value,
            _ => panic!("frags is a float"),
        })
        .unwrap()
}

/// A dog at edict 2.
const DOG: &str = "{\n\"classname\" \"monster_dog\"\n\"origin\" \"0 0 40\"\n}\n";

// spec BRIDGE-4.9: reload loads the progs over the running map, migrating its values, and its
// result counts them and lists what was lost and added; it sends progs/loaded
// spec WORLD-10.4: the dog's think is rebound by name, so its new code runs
#[test]
fn a_reload_changes_a_monsters_think_while_it_runs() {
    let (mut game, mut session) = game_with(DOG);
    for _ in 0..3 {
        game.frame(0.1);
    }
    let before = dog_frags(&game);
    assert!(before > 0.0);
    serve(
        &mut game,
        &SOURCE
            .replace(
                "self.frags = self.frags + 1;",
                "self.frags = self.frags + 10;",
            )
            .replace(".float count;", ".float count; .float bark;"),
    );
    game.take_events();
    let result = call(&mut game, &mut session, "reload", &json!({})).unwrap();
    assert!(result["migrated"].as_u64().unwrap() > 0);
    assert_eq!(result["lost"], json!([]));
    assert_eq!(
        result["added"],
        json!([{ "name": "bark", "kind": "field", "reason": "added" }])
    );
    assert_eq!(methods(&events(&mut game)), ["progs/loaded"]);
    game.frame(0.1);
    game.frame(0.1);
    assert!(
        dog_frags(&game) >= before + 10.0,
        "the new think ran: {}",
        dog_frags(&game)
    );
}

// spec BRIDGE-4.11: a dry run answers with the report the reload then gives, a lost think
// and a renamed field included, and changes nothing: no event, the old code still runs
#[test]
fn a_dry_run_predicts_the_reload_and_changes_nothing() {
    let (mut game, mut session) = game_with(DOG);
    for _ in 0..3 {
        game.frame(0.1);
    }
    serve(
        &mut game,
        &SOURCE
            .replace("dog_think", "dog_wait")
            .replace("count", "tally"),
    );
    game.take_events();
    let before = dog_frags(&game);
    let predicted = call(
        &mut game,
        &mut session,
        "reload",
        &json!({ "dry_run": true }),
    )
    .unwrap();
    assert!(events(&mut game).is_empty(), "a dry run sends nothing");
    let lost = predicted["lost"].as_array().unwrap();
    assert!(
        lost.iter()
            .any(|c| c["name"] == "dog_think" && c["kind"] == "function"),
        "{predicted}"
    );
    assert!(
        lost.iter()
            .any(|c| c["name"] == "count" && c["kind"] == "field"),
        "{predicted}"
    );
    game.frame(0.1);
    game.frame(0.1);
    assert!(dog_frags(&game) > before, "the old think still runs");
    let time = game.world().time();
    let mut reloaded = call(&mut game, &mut session, "reload", &json!({})).unwrap();
    let mut predicted = predicted;
    // The prediction was read two frames earlier; nothing else differs.
    predicted["time"] = json!(time);
    reloaded["time"] = json!(time);
    assert_eq!(predicted["lost"], reloaded["lost"]);
    assert_eq!(predicted["added"], reloaded["added"]);
    assert_eq!(
        predicted["breakpoints_cleared"],
        reloaded["breakpoints_cleared"]
    );
}

// spec LNO-4.1: the lines beside a program are of its file, not of the program with the engine's
// fields that FTE's server runs (FTEBI-16.9)
#[test]
fn a_reload_under_fteqw_keeps_the_lines() {
    let fteqw = GameProfile::new(qc_progs::Game::Quake, Engine::Fteqw).unwrap();
    let (mut game, mut session) = game_on(fteqw, DOG);
    serve(&mut game, SOURCE);
    game.take_events();
    call(&mut game, &mut session, "reload", &json!({})).unwrap();
    let loaded = events_named(&mut game, "progs/loaded");
    assert_eq!(loaded[0]["lno"], true, "{loaded:?}");
    let progs = Progs::read(game.progs()).unwrap();
    assert!(progs.ed_find_field(b"gravity").is_some());
}

// spec BRIDGE-4.9: a reload while paused keeps the game paused and says so with reason reload
// spec BRIDGE-4.8: one naming a file that is not there is refused with nothing changed
#[test]
fn a_reload_while_paused_stays_paused() {
    let (mut game, mut session) = game_with(DOG);
    serve(&mut game, SOURCE);
    let missing = call(
        &mut game,
        &mut session,
        "reload",
        &json!({ "progs": "nothere.dat" }),
    )
    .unwrap_err();
    assert_eq!(missing.code, ErrorCode::InvalidParams);
    call(&mut game, &mut session, "pause", &json!({})).unwrap();
    game.take_events();
    call(&mut game, &mut session, "reload", &json!({})).unwrap();
    let events = events(&mut game);
    assert_eq!(methods(&events), ["progs/loaded", "state/changed"]);
    assert_eq!(events[1].1["reason"], "reload");
    assert_eq!(game.state, super::State::Paused);
}

// spec BRIDGE-4.8: a breakpoint is resolved again at its file and line in the reloaded progs
// spec BRIDGE-4.7: a reload while a frame is stopped at a statement is refused
#[test]
fn a_reload_keeps_breakpoints_at_their_lines() {
    let (mut game, mut session) = game_with(DOG);
    let line = source_line("    self.health = 50;");
    call(
        &mut game,
        &mut session,
        "breakpoint/set",
        &json!({ "file": "t.qc", "line": line }),
    )
    .unwrap();
    for _ in 0..5 {
        game.frame(0.1);
        if game.state == super::State::Paused {
            break;
        }
    }
    serve(
        &mut game,
        &SOURCE.replace("self.health = 50;", "self.health = 60;"),
    );
    let refused = call(&mut game, &mut session, "reload", &json!({})).unwrap_err();
    assert_eq!(refused.code, ErrorCode::StoppedInFrame);
    call(&mut game, &mut session, "resume", &json!({})).unwrap();
    game.take_events();
    call(&mut game, &mut session, "reload", &json!({})).unwrap();
    assert_eq!(game.breakpoints.len(), 1, "kept");
    for _ in 0..5 {
        game.frame(0.1);
        if game.state == super::State::Paused {
            break;
        }
    }
    let hits = events_named(&mut game, "breakpoint/hit");
    assert_eq!(hits.len(), 1, "it stops at the same line of the new progs");
    assert_eq!(hits[0]["location"]["line"], line);
}

// spec BRIDGE-4.8: a breakpoint whose line has no statement in the reloaded progs is cleared,
// and the result lists its id; the reload's own writes send no edict/changed
#[test]
fn a_reload_lists_the_breakpoints_it_cleared() {
    let (mut game, mut session) = game_with(DOG);
    let line = source_line("    self.health = 50;");
    let set = call(
        &mut game,
        &mut session,
        "breakpoint/set",
        &json!({ "file": "t.qc", "line": line }),
    )
    .unwrap();
    serve(&mut game, &SOURCE.replace("    self.health = 50;", ""));
    game.take_events();
    let result = call(&mut game, &mut session, "reload", &json!({})).unwrap();
    assert_eq!(result["breakpoints_cleared"], json!([set["id"]]));
    assert!(game.breakpoints.is_empty());
    assert_eq!(methods(&events(&mut game)), ["progs/loaded"]);
    game.frame(0.1);
    let changed = events_named(&mut game, "edict/changed");
    assert!(
        changed.len() <= 2,
        "only what the frame changed: {changed:?}"
    );
}

// spec BRIDGE-4.10: a window the host can place offers window/place, and a placement asked for
// is taken once by the next frame; a window on Wayland, or no window, does not offer it
#[test]
fn window_place_is_kept_for_the_next_frame() {
    let (mut game, mut session) = game();
    assert!(game.capabilities().accepts("window/place"));
    let params = json!({ "x": 1290, "y": 25.5, "width": 800, "height": 528, "above": true });
    let reply = session.handle(&mut game, request(7, "window/place", &params));
    let Some(Message::Response {
        outcome: Ok(result),
        ..
    }) = reply.response
    else {
        panic!("window/place was not answered");
    };
    assert_eq!(result, Value::Null);
    assert_eq!(
        game.take_placement(),
        Some(Placement {
            x: 1290.0,
            y: 25.5,
            width: 800.0,
            height: 528.0,
            above: true,
        })
    );
    assert_eq!(game.take_placement(), None, "taken once");
    for screen in [Screen::FixedWindow, Screen::Offscreen, Screen::Headless] {
        game.set_screen(screen);
        assert!(!game.capabilities().accepts("window/place"), "{screen:?}");
    }
    game.set_screen(Screen::FixedWindow);
    assert!(
        game.capabilities().accepts("screenshot"),
        "a fixed window still draws"
    );
}

// spec BRIDGE-4.2, BRIDGE-4.10: a width or height below 1, or a missing member, is invalid
// params and places nothing
#[test]
fn window_place_refuses_a_bad_frame() {
    let (mut game, mut session) = game();
    for params in [
        json!({ "x": 0, "y": 0, "width": 0, "height": 528, "above": true }),
        json!({ "x": 0, "y": 0, "width": 800, "height": 0.5, "above": false }),
        json!({ "x": 0, "y": 0, "width": 800, "height": 528 }),
    ] {
        let reply = session.handle(&mut game, request(7, "window/place", &params));
        let Some(Message::Response {
            outcome: Err(error),
            ..
        }) = reply.response
        else {
            panic!("{params} was not refused");
        };
        assert_eq!(error.code, ErrorCode::InvalidParams, "{params}");
    }
    assert_eq!(game.take_placement(), None);
}

/// A BSP file of a floor at z = `height`, solid below; for the player's hull, 24 higher.
pub(crate) fn floor_file(height: f32, game: qs_bsp::BspFormat) -> Vec<u8> {
    use qs_bsp::write::{
        BspFile, BspFormat, DiskClipNode, DiskLeaf, DiskModel, DiskNode, DiskPlane,
    };
    let plane = |dist| DiskPlane {
        normal: [0.0, 0.0, 1.0],
        dist,
        plane_type: 2,
    };
    let leaf = |contents| DiskLeaf {
        contents,
        visofs: -1,
        mins: [0.0; 3],
        maxs: [0.0; 3],
        firstmarksurface: 0,
        nummarksurfaces: 0,
        ambient_level: [0; BSP_NUM_AMBIENTS],
    };
    BspFile {
        entities: b"{\n\"classname\" \"worldspawn\"\n}\n\0".to_vec(),
        planes: vec![plane(height), plane(height + 24.0)],
        textures: Vec::new(),
        vertexes: Vec::new(),
        visibility: Vec::new(),
        nodes: vec![DiskNode {
            planenum: 0,
            children: [-2, -1],
            mins: [0.0; 3],
            maxs: [0.0; 3],
            firstface: 0,
            numfaces: 0,
        }],
        texinfo: Vec::new(),
        faces: Vec::new(),
        lighting: Vec::new(),
        clipnodes: vec![DiskClipNode {
            planenum: 1,
            children: [-1, -2],
        }],
        leafs: vec![leaf(-2), leaf(-1)],
        marksurfaces: Vec::new(),
        edges: Vec::new(),
        surfedges: Vec::new(),
        models: vec![DiskModel {
            mins: [-1000.0; 3],
            maxs: [1000.0; 3],
            origin: [0.0; 3],
            headnode: [0; 8],
            visleafs: 0,
            firstface: 0,
            numfaces: 0,
        }],
        game,
    }
    .to_bytes(BspFormat::Bsp29)
    .unwrap()
}

/// The game, with `maps/new.bsp` on its search path: the floor 30 lower.
fn game_to_swap() -> (Game, Session) {
    let (mut game, session) = game();
    let bytes = floor_file(-30.0, qs_bsp::BspFormat::Quake);
    game.set_files(Rc::new(move |name: &str| {
        (name == "maps/new.bsp").then(|| bytes.clone())
    }));
    (game, session)
}

// spec BRIDGE-4.14: map/swap reads its bsp from the game's search path and runs between frames
// spec BRIDGE-4.15: the swap keeps the player and every edict as they are
#[test]
fn a_host_that_draws_nothing_swaps_at_once() {
    let (mut game, mut session) = game_to_swap();
    game.set_screen(Screen::Headless);
    let health = float_field(&mut game, &mut session, 1, "health");
    let count = float_field(&mut game, &mut session, 2, "count");
    let result = call(
        &mut game,
        &mut session,
        "map/swap",
        &json!({ "bsp": "maps/new.bsp", "models": [] }),
    )
    .unwrap();
    assert_eq!(result, json!({ "swapped": 0 }));
    assert_eq!(float_field(&mut game, &mut session, 1, "health"), health);
    assert_eq!(float_field(&mut game, &mut session, 2, "count"), count);
    assert!(game.take_swap().is_none(), "nothing waits to be drawn");
}

// spec BRIDGE-4.17: a host that draws answers map/swap once it has drawn the new build, which
// it keeps; the swap waits for it once
#[test]
fn a_drawing_host_answers_once_the_new_map_is_drawn() {
    let (mut game, mut session) = game_to_swap();
    let swap = json!({ "bsp": "maps/new.bsp", "models": [] });
    let reply = session.handle(&mut game, request(7, "map/swap", &swap));
    assert!(reply.response.is_none(), "answered once drawn");
    let pending = game.take_swap().unwrap();
    assert!(game.take_swap().is_none(), "the host takes it once");
    let drawn = game.finish_swap(pending, Ok(())).unwrap();
    assert_eq!(drawn.bsp().models.len(), 1, "the new build, for the view");
    let responses = game.take_responses();
    assert_eq!(responses.len(), 1);
    assert_eq!(responses[0].0, Id::Number(7));
    assert_eq!(responses[0].1, Ok(json!({ "swapped": 0 })));
}

// spec BRIDGE-4.17: a build the host cannot draw is refused, and the world is not swapped
#[test]
fn a_build_that_does_not_draw_is_refused() {
    let (mut game, mut session) = game_to_swap();
    let bytes = game.progs.clone();
    let progs = Progs::read(&bytes).unwrap();
    // Where a line down meets the floor, which the new build puts 30 lower.
    let floor = |game: &mut Game| {
        game.world_mut()
            .trace_line(
                &progs,
                Vec3::new(0.0, 0.0, 100.0),
                Vec3::new(0.0, 0.0, -100.0),
            )
            .unwrap()
            .point
    };
    let before = floor(&mut game);
    let swap = json!({ "bsp": "maps/new.bsp", "models": [] });
    let _later = session.handle(&mut game, request(7, "map/swap", &swap));
    let pending = game.take_swap().unwrap();
    assert!(
        game.finish_swap(
            pending,
            Err(crate::Error::Draw("no room in the atlas".to_owned()))
        )
        .is_none()
    );
    let responses = game.take_responses();
    let error = responses[0].1.clone().unwrap_err();
    assert_eq!(error.code, ErrorCode::InternalError);
    assert_eq!(error.message, "no room in the atlas");
    assert_eq!(floor(&mut game), before, "the old map still collides");
}

// spec BRIDGE-4.14: a model the new BSP does not have, or a bsp that is not there, is -32602
// at once and nothing changes
#[test]
fn a_swap_that_cannot_be_made_is_refused() {
    let (mut game, mut session) = game_to_swap();
    let star = json!({ "bsp": "maps/new.bsp", "models": [{ "map_entity": 1, "model": "*1" }] });
    assert_eq!(
        code(call(&mut game, &mut session, "map/swap", &star)),
        ErrorCode::InvalidParams
    );
    let gone = json!({ "bsp": "maps/gone.bsp", "models": [] });
    assert_eq!(
        code(call(&mut game, &mut session, "map/swap", &gone)),
        ErrorCode::InvalidParams
    );
    assert!(game.take_swap().is_none());
}

// spec WORLD-9.7: a level started from a game with a breakpoint in a spawn function spawns with
// it and pauses there, raising breakpoint/hit; resuming spawns on, settles the level and lets
// the player in; a game with no breakpoint starts its next level unwatched
// spec AGPLAY-1.5: an advance running into the level change ends there as a stop at a
// breakpoint, since only a step or resume lets the load go on
#[test]
fn a_breakpoint_in_a_spawn_function_stops_the_next_level() {
    let dog = "{\n\"classname\" \"monster_dog\"\n\"origin\" \"0 0 40\"\n}\n";
    let (mut game, mut session) = game_with(dog);
    assert!(
        game.level_debugger().is_none(),
        "no breakpoint, no debugger"
    );
    let line = source_line("void() monster_dog = {");
    let set = call(
        &mut game,
        &mut session,
        "breakpoint/set",
        &json!({ "file": "t.qc", "line": line }),
    )
    .unwrap();
    assert_eq!(set["location"]["function"], "monster_dog");
    let debugger = game
        .level_debugger()
        .expect("the breakpoint goes to the next level");

    // The next level, as `load_map` spawns it for `restart` or `changelevel`.
    let (bytes, lines) = progs_with_lines();
    let progs = Progs::read(&bytes).unwrap();
    let lump = format!("{{\n\"classname\" \"worldspawn\"\n}}\n{dog}");
    let map = floor(Box::leak(lump.into_bytes().into_boxed_slice()));
    let mut world = World::prepare(
        &progs,
        "test",
        &map,
        Rc::new(|_| None),
        LoadOptions::default(),
    )
    .unwrap();
    let held = HeldSpawn::spawn(&mut world, &progs, debugger)
        .unwrap()
        .expect("the spawning stops in monster_dog");
    let level = NextLevel {
        map: "test".to_owned(),
        carried: None,
        host: world.host_state(),
        connection: Connection::New,
        spot: None,
        arrival: None,
    };
    let mut next = Game::new(world, bytes.clone(), Reporting::Bridge);
    next.set_lines(lines);
    next.hold_load(held, level, "progs.dat");
    assert!(matches!(
        game.call(&Id::Number(9), "advance", &json!({ "frames": 720 })),
        Answer::Later
    ));
    next.carry_from(game);
    assert_eq!(
        next.state,
        super::State::Paused,
        "the load stopped in the spawn function"
    );
    assert!(!next.advancing(), "the advance ended at the held load");
    next.answer_play(&mut qs_client::Client::new(
        qs_client::MissionPacks::Standard,
    ));
    let ended = next
        .take_responses()
        .into_iter()
        .find(|(id, _)| *id == Id::Number(9))
        .map(|(_, outcome)| outcome.unwrap())
        .unwrap();
    assert_eq!(ended["frames"], 0);
    assert_eq!(ended["end"], "breakpoint");
    assert_eq!(ended["time"], next.world().time());
    assert!(ended["state"]["player"].is_string(), "with the digest");
    let hits = events_named(&mut next, "breakpoint/hit");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["location"]["function"], "monster_dog");
    assert_eq!(hits[0]["self"], json!(2), "the dog is edict 2");
    assert_eq!(
        next.world()
            .evaluate(&progs, None, "self.nextthink")
            .unwrap(),
        qs_sim::QcValue::Float(0.0),
        "its spawn function has not run"
    );
    assert!(next.host_action().is_none(), "the load is held");

    let mut next_session = Session::new();
    let init = request(
        0,
        "initialize",
        &json!({ "protocolVersion": "3.0", "client": { "name": "test" } }),
    );
    next_session.handle(&mut next, init);
    call(&mut next, &mut next_session, "resume", &json!({})).unwrap();
    assert_eq!(next.state, super::State::Running);
    assert!(
        !next.frame(0.1),
        "a load whose spawning ended runs no frame before the level loads again"
    );
    assert!(
        next.world()
            .evaluate(&progs, None, "self.nextthink")
            .is_ok_and(|value| value != qs_sim::QcValue::Float(0.0)),
        "the spawning ran to its end"
    );
    match next.host_action() {
        Some(HostAction::Spawned(level)) => assert_eq!(level.map, "test"),
        other => panic!("the level loads again: {other:?}"),
    }
    assert!(next.host_action().is_none(), "asked for once");
}

// spec WORLD-9.7: a level whose spawning does not stop loads as a level with no debugger,
// settled and connected without one
#[test]
fn a_breakpoint_outside_the_spawn_functions_loads_the_level_at_once() {
    let dog = "{\n\"classname\" \"monster_dog\"\n\"origin\" \"0 0 40\"\n}\n";
    let (bytes, lines) = progs_with_lines();
    let progs = Progs::read(&bytes).unwrap();
    let lump = format!("{{\n\"classname\" \"worldspawn\"\n}}\n{dog}");
    let map = floor(Box::leak(lump.into_bytes().into_boxed_slice()));
    let prepare = || {
        World::prepare(
            &progs,
            "test",
            &map,
            Rc::new(|_| None),
            LoadOptions::default(),
        )
        .unwrap()
    };
    // A line of the dog's think, which runs in the settle frames.
    let line = i32::try_from(source_line("    self.frags = self.frags + 1;")).unwrap();
    let think = resolve(&progs, &lines, "t.qc", line).unwrap();
    let mut debugger = Debugger::new(lines);
    debugger.set_breakpoint(think, BreakpointEdit::Set);
    let mut world = prepare();
    let held = HeldSpawn::spawn(&mut world, &progs, debugger).unwrap();
    assert!(held.is_none(), "nothing stopped the spawning");
    assert!(
        world.debugger().is_none(),
        "the level settles with no debugger"
    );
    let mut plain = prepare();
    plain.spawn_map(&progs).unwrap();
    for world in [&mut world, &mut plain] {
        world.settle(&progs).unwrap();
        world.connect(&progs).unwrap();
    }
    for expression in ["self.nextthink", "self.health"] {
        assert_eq!(
            world.evaluate(&progs, None, expression).unwrap(),
            plain.evaluate(&progs, None, expression).unwrap(),
            "{expression}"
        );
    }
}

// spec INPUT-3.7: only a new windowed host runs exec quake.rc; a headless one and a kept host
// run nothing
// spec H2-26.1: a new windowed Hexen II host runs exec hexen.rc
#[test]
fn only_a_new_windowed_host_runs_its_startup_script() {
    use crate::load::{LevelHost, Startup};
    let (game, _) = game();
    let host = game.world().host_state();
    assert_eq!(
        LevelHost::New(Startup::Script).host_and_startup(qc_progs::Game::Quake),
        (None, b"exec quake.rc".to_vec())
    );
    assert_eq!(
        LevelHost::New(Startup::Script).host_and_startup(qc_progs::Game::Hexen2),
        (None, b"exec hexen.rc".to_vec())
    );
    assert_eq!(
        LevelHost::New(Startup::Bare).host_and_startup(qc_progs::Game::Quake),
        (None, Vec::new())
    );
    assert_eq!(
        LevelHost::Kept(Box::new(host.clone())).host_and_startup(qc_progs::Game::Quake),
        (Some(host), Vec::new())
    );
}

// spec BRIDGE-3.4: a level whose spawn function fails says so with the function, file and line
// it stopped at, as a failed frame's qc/error names them
#[test]
fn a_failed_load_names_where_it_stopped() {
    let (bytes, lines) = progs_with_lines();
    let progs = Progs::read(&bytes).unwrap();
    let lump = "{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"broken\"\n}\n";
    let map = floor(Box::leak(lump.as_bytes().to_vec().into_boxed_slice()));
    let Err(error) = World::load(
        &progs,
        "test",
        &map,
        Rc::new(|_| None),
        LoadOptions::default(),
    ) else {
        panic!("the spawn function fails");
    };
    let line = SOURCE
        .lines()
        .position(|text| text.starts_with("void() broken"))
        .unwrap()
        + 1;
    let said = load_failure(&progs, &lines, &error);
    assert!(said.starts_with("a spawn function failed: "), "{said}");
    assert!(
        said.ends_with(&format!(", in broken at t.qc:{line}")),
        "{said}"
    );
    assert_eq!(
        load_failure(&progs, &[], &error),
        format!("{error}, in broken"),
        "no .lno, no line"
    );
    assert_eq!(
        load_failure(&progs, &vec![0; lines.len()], &error),
        format!("{error}, in broken"),
        "a line map with no line for it, no line"
    );
}

// spec PHYS-13.14: a level whose spawn function fails keeps the host: the console says
// "Host_Error: " and why, the IDE hears qc/error, nothing more runs, and `map` loads another
// spec H2-26.8: Hexen II's Host_Error is id's, so its failed level keeps the host the same way
#[test]
fn a_failed_spawn_stops_the_server_not_the_host() {
    let (bytes, lines) = progs_with_lines();
    let progs = Progs::read(&bytes).unwrap();
    let lump = "{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"broken\"\n}\n";
    let map = floor(Box::leak(lump.as_bytes().to_vec().into_boxed_slice()));
    let mut world = World::prepare(
        &progs,
        "test",
        &map,
        Rc::new(|_| None),
        LoadOptions::default(),
    )
    .unwrap();
    let error = world.spawn_map(&progs).unwrap_err();
    let message = load_failure(&progs, &lines, &error);
    let mut game = Game::new(world, bytes.clone(), Reporting::Bridge);
    game.stop_server(&progs, &error, &message);
    assert_eq!(
        game.take_printed(),
        [format!("Host_Error: {message}\n").into_bytes()]
    );
    let raised = events(&mut game);
    let at = raised
        .iter()
        .position(|(m, _)| *m == "qc/error")
        .expect("a qc/error");
    assert_eq!(raised[at + 1].1["reason"], "error");
    assert!(game.paused());
    assert!(!game.frame(0.1), "no frame runs");
    game.type_console(b"map other");
    let Some(HostAction::Level(next)) = game.host_action() else {
        panic!("map loads another level");
    };
    assert_eq!(next.map, "other");
}

// spec PHYS-13.14: with no server the host runs only the console's buffer: a `wait` holds the
// rest to the next frame, which runs it with no server frame; `save` is refused; and the next
// level, which has a server, is not paused by the failure before it
// spec H2-27.15: `disconnect` and a start at the menu leave the host the same way
#[test]
fn with_no_server_only_the_console_runs() {
    let (mut host, _) = game();
    assert_eq!(host.server(), Server::Active);
    let time = host.world().time();
    host.shut_down_server();
    assert_eq!(host.server(), Server::Inactive);
    host.type_console(b"wait; map other");
    assert!(host.host_action().is_none(), "wait holds the line");
    assert!(!host.frame(0.1), "no server frame");
    assert_eq!(host.world().time(), time, "the server's clock stands");
    let Some(HostAction::Level(next)) = host.host_action() else {
        panic!("the frame ran the rest of the buffer");
    };
    assert_eq!(next.map, "other");
    host.take_printed();
    host.type_console(b"save s0");
    assert!(host.host_action().is_none());
    assert_eq!(
        host.take_printed(),
        [b"Not playing a local game.\n".to_vec()]
    );
    let (mut failed, _) = game();
    failed.start_paused();
    failed.shut_down_server();
    failed.take_events();
    let (mut level, _) = game();
    level.carry_from(failed);
    assert!(
        !level.paused(),
        "a host with no server had no game to pause"
    );
    assert_eq!(level.server(), Server::Active);
    let states: Vec<Value> = level
        .take_events()
        .into_iter()
        .filter(|(method, _)| *method == "state/changed")
        .map(|(_, params)| params["state"].clone())
        .collect();
    assert_eq!(states, [json!("running")], "the client hears it runs");
    let (mut running, _) = game();
    running.shut_down_server();
    running.take_events();
    let (mut level, _) = game();
    level.carry_from(running);
    assert!(
        level
            .take_events()
            .iter()
            .all(|(m, _)| *m != "state/changed")
    );
    // A running level replaced by one whose spawn stopped leaves it paused, as its client was
    // told.
    let (running, _) = game();
    let (mut stopped, _) = game();
    stopped.start_paused();
    stopped.shut_down_server();
    stopped.carry_from(running);
    assert!(stopped.paused(), "the stopped level stays paused");
}

// spec PHYS-13.15: with no server `changelevel` prints "Only the server may changelevel" and
// loads nothing, `restart` does nothing, and the world's `sv.active` is clear
#[test]
fn with_no_server_the_level_commands_are_refused() {
    let (mut host, _) = game();
    host.take_printed();
    host.type_console(b"sv_protocol 15");
    assert_eq!(
        host.take_printed(),
        [b"changes will not take effect until the next level load.\n".to_vec()],
        "a server runs"
    );
    host.shut_down_server();
    host.type_console(b"sv_protocol 15");
    assert!(
        host.take_printed().is_empty(),
        "Host_ShutdownServer cleared sv.active"
    );
    host.type_console(b"changelevel other");
    assert!(host.host_action().is_none());
    assert_eq!(
        host.take_printed(),
        [b"Only the server may changelevel\n".to_vec()]
    );
    host.type_console(b"restart");
    assert!(host.host_action().is_none());
    assert!(host.take_printed().is_empty());
}

// spec PHYS-13.15: `map` takes the keys from the console and the menu, a level change does
// not, and Hexen II's `load` does where Quake's does not
// spec H2-27.15: Hexen II's `Host_Loadgame_f` removes the console or the menu
#[test]
fn map_takes_the_keys_from_the_console() {
    let (mut host, _) = game();
    let mut action = |line: &str| {
        host.type_console(line.as_bytes());
        host.host_action().unwrap()
    };
    let map = action("map other");
    let changelevel = action("changelevel other");
    let load = action("load s0");
    for definition in [qc_progs::Game::Quake, qc_progs::Game::Hexen2] {
        assert!(map.removes_console(definition));
        assert!(!changelevel.removes_console(definition));
    }
    assert!(!load.removes_console(qc_progs::Game::Quake));
    assert!(load.removes_console(qc_progs::Game::Hexen2));
    assert!(!HostAction::Quit.removes_console(qc_progs::Game::Hexen2));
}

// spec EDICT-8.10: an empty classname is not freed as classless: the engine calls function 0 for
// it, a NULL function, and the map does not load
#[test]
fn an_empty_classname_stops_the_load() {
    let (bytes, _) = progs_with_lines();
    let progs = Progs::read(&bytes).unwrap();
    let lump = "{\n\"classname\" \"worldspawn\"\n}\n{\n\"classname\" \"\"\n}\n";
    let map = floor(Box::leak(lump.as_bytes().to_vec().into_boxed_slice()));
    let Err(error) = World::load(
        &progs,
        "test",
        &map,
        Rc::new(|_| None),
        LoadOptions::default(),
    ) else {
        panic!("the load stops");
    };
    assert!(
        error
            .to_string()
            .contains("PR_ExecuteProgram: NULL function"),
        "{error}"
    );
}

// spec BRIDGE-4.20: paused at a run error, inspect answers the failed run's stack and evaluate
// reads in its frames; the next frame that runs forgets it
#[test]
fn a_run_error_pause_answers_its_stack() {
    let (mut game, mut session) = game_with("{\n\"classname\" \"info_fail\"\n}\n");
    events(&mut game);
    for _ in 0..5 {
        game.frame(0.1);
    }
    let raised = events(&mut game);
    assert!(raised.iter().any(|(m, _)| *m == "qc/error"), "{raised:?}");
    let stack = call(
        &mut game,
        &mut session,
        "inspect",
        &json!({ "what": "stack" }),
    )
    .unwrap();
    assert_eq!(stack["stack"][0]["function"], "broken", "{stack}");
    let me = call(
        &mut game,
        &mut session,
        "evaluate",
        &json!({ "expression": "self", "frame": 0 }),
    )
    .unwrap();
    assert_eq!(me["value"]["type"], "entity", "{me}");
    // A frame that runs to its end leaves no failed run to answer for.
    call(&mut game, &mut session, "step", &json!({ "kind": "frame" })).unwrap();
    let after = events(&mut game);
    if !after.iter().any(|(m, _)| *m == "qc/error") {
        let stack = call(
            &mut game,
            &mut session,
            "inspect",
            &json!({ "what": "stack" }),
        )
        .unwrap();
        assert_eq!(stack["stack"], json!([]));
    }
}

/// The game of the test progs on the floor with three client slots, its player in the game.
fn game_with_room_for_bots() -> Game {
    game_with_slots(3)
}

/// The game of the test progs on the floor with `slots` client slots, its first player in.
fn game_with_slots(slots: i32) -> Game {
    let (bytes, _) = progs_with_lines();
    let progs = Progs::read(&bytes).unwrap();
    let lump = "{\n\"classname\" \"worldspawn\"\n}\n".to_owned();
    let map = floor(Box::leak(lump.into_bytes().into_boxed_slice()));
    let options = LoadOptions {
        maxplayers: qs_sim::MaxPlayers::new(slots),
        ..LoadOptions::default()
    };
    let mut world = World::load(&progs, "test", &map, Rc::new(|_| None), options).unwrap();
    world.connect(&progs).unwrap();
    Game::new(world, bytes, Reporting::Off)
}

// spec BOT-9.1, BOT-1.7: before each frame the game gives each bot addbot brought in a mind
// and takes the mind of each removebot dropped; a bot plays on into the next level in its own
// slot at its own skill, one brought in the frame before the change among them
#[test]
fn the_game_drives_its_bots_and_carries_them_to_the_next_level() {
    let mut game = game_with_room_for_bots();
    game.world_mut().console("addbot 2 Moss\naddbot 0 Ash\n");
    for _ in 0..3 {
        game.frame(1.0 / 72.0);
    }
    assert_eq!(game.bots.len(), 2);
    let [first, second] = [1, 2].map(|n| qs_sim::ClientId::new(n).unwrap());
    assert_eq!(game.bots.skill(first), Some(qs_sim::Skill::Hard));
    game.world_mut().console("removebot Moss\n");
    for _ in 0..2 {
        game.frame(1.0 / 72.0);
    }
    assert_eq!(game.bots.len(), 1, "the dropped bot's mind is gone");
    // Brought in in the last frame, before its mind is made.
    game.world_mut().console("addbot 3 Birch\n");
    game.frame(1.0 / 72.0);
    let mut next = game_with_room_for_bots();
    next.carry_from(game);
    assert_eq!(next.world().host_bots(), vec![first, second]);
    assert_eq!(
        next.world().client_name(second),
        Some(b"Ash".to_vec()),
        "its own slot"
    );
    assert_eq!(next.world().client_name(first), Some(b"Birch".to_vec()));
    next.frame(1.0 / 72.0);
    assert_eq!(
        next.bots.skill(second),
        Some(qs_sim::Skill::Easy),
        "at its skill"
    );
    assert_eq!(next.bots.skill(first), Some(qs_sim::Skill::Nightmare));
}

// spec BOT-9.4: a level whose load a breakpoint stopped brings the last level's bots in only once
// it is loaded again to its end
#[test]
fn bots_wait_for_a_held_load() {
    let dog = "{\n\"classname\" \"monster_dog\"\n\"origin\" \"0 0 40\"\n}\n";
    let (mut stopping, mut session) = game_with(dog);
    let line = source_line("void() monster_dog = {");
    call(
        &mut stopping,
        &mut session,
        "breakpoint/set",
        &json!({ "file": "t.qc", "line": line }),
    )
    .unwrap();
    let debugger = stopping.level_debugger().unwrap();
    let mut game = game_with_room_for_bots();
    game.world_mut().console("addbot 1 Moss\n");
    game.frame(1.0 / 72.0);
    let (bytes, _) = progs_with_lines();
    let progs = Progs::read(&bytes).unwrap();
    let lump = format!("{{\n\"classname\" \"worldspawn\"\n}}\n{dog}");
    let map = floor(Box::leak(lump.into_bytes().into_boxed_slice()));
    let options = LoadOptions {
        maxplayers: qs_sim::MaxPlayers::new(3),
        ..LoadOptions::default()
    };
    let mut world = World::prepare(&progs, "test", &map, Rc::new(|_| None), options).unwrap();
    let held = HeldSpawn::spawn(&mut world, &progs, debugger)
        .unwrap()
        .unwrap();
    let level = NextLevel {
        map: "test".to_owned(),
        carried: None,
        host: world.host_state(),
        connection: Connection::New,
        spot: None,
        arrival: None,
    };
    let mut next = Game::new(world, bytes.clone(), Reporting::Off);
    next.hold_load(held, level, "progs.dat");
    next.carry_from(game);
    assert!(
        next.world().host_bots().is_empty(),
        "not in the half-spawned world"
    );
    let mut loaded = game_with_room_for_bots();
    loaded.carry_from(next);
    let first = qs_sim::ClientId::new(1).unwrap();
    assert_eq!(loaded.world().client_name(first), Some(b"Moss".to_vec()));
}

// spec BOT-9.7: after a map swap the bots of a game with room for them go about in the new map
#[test]
fn a_swap_puts_the_bots_in_the_new_map() {
    let mut game = game_with_room_for_bots();
    let bytes = floor_file(-30.0, qs_bsp::BspFormat::Quake);
    game.set_files(Rc::new(move |name: &str| {
        (name == "maps/new.bsp").then(|| bytes.clone())
    }));
    game.set_screen(Screen::Headless);
    assert!(game.bots.areas().is_none());
    let mut session = Session::new();
    let init = request(
        0,
        "initialize",
        &json!({ "protocolVersion": "3.0", "client": { "name": "test" } }),
    );
    session.handle(&mut game, init);
    call(
        &mut game,
        &mut session,
        "map/swap",
        &json!({ "bsp": "maps/new.bsp", "models": [] }),
    )
    .unwrap();
    assert!(game.bots.areas().is_some());
}

/// Models that are all there, each a brush model, for clients with no install to read.
struct AnyModel;

impl qs_client::Models for AnyModel {
    fn describe(&mut self, _name: &str) -> Option<qs_client::ModelInfo> {
        Some(qs_client::ModelInfo::brush())
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        Some(Vec::new())
    }
}

/// A client's frame of what `loopback`'s slot was sent: the text it printed.
fn printed_to(
    game: &mut Game,
    loopback: Loopback,
    client: &mut qs_client::Client,
    (models, rand): (&mut AnyModel, &mut Rand),
) -> Vec<u8> {
    let packets = loopback.receive(game.world_mut());
    let events = client.frame(0.0, &packets, models, rand).unwrap();
    events
        .into_iter()
        .filter_map(|event| match event {
            qs_client::Event::Print(text) => Some(text),
            _ => None,
        })
        .flatten()
        .collect()
}

fn holds(bytes: &[u8], text: &[u8]) -> bool {
    bytes.windows(text.len()).any(|w| w == text)
}

// spec NET-7.3, NET-7.12: two local players, each joined to its own slot through its loopback
// connection: each one's client reads only what its slot was sent, and a line the second
// player's keys run is sent from its own slot
#[test]
fn two_local_players_each_read_their_own_messages() {
    let mut game = game_with_room_for_bots();
    let mut files = AnyModel;
    let mut rand = Rand::new();
    let mut first = qs_client::Client::new(qs_client::MissionPacks::Standard);
    printed_to(
        &mut game,
        Loopback::FIRST,
        &mut first,
        (&mut files, &mut rand),
    );
    let player = game.join_local_player(2).unwrap().expect("a free slot");
    assert_eq!(player.number, 2);
    assert_eq!(player.loopback.id().slot(), 1, "the slot after the first");
    assert_eq!(game.local_players(), [player]);
    let mut seat = Seat::new(
        player,
        &qs_client::Client::new(qs_client::MissionPacks::Standard),
    );
    seat.read(game.world_mut(), (0.0, 0.0), (&mut files, &mut rand))
        .unwrap();
    assert_eq!(first.viewentity(), 1);
    assert_eq!(seat.client().viewentity(), 2, "its own slot's edict");
    game.frame(1.0 / 72.0);
    printed_to(
        &mut game,
        Loopback::FIRST,
        &mut first,
        (&mut files, &mut rand),
    );
    seat.read(game.world_mut(), (0.0, 0.0), (&mut files, &mut rand))
        .unwrap();
    assert_eq!(
        game.world().client_name(player.loopback.id()),
        Some(b"player2".to_vec()),
        "it sent its own name"
    );
    game.type_console_as(player.loopback, b"tell player psst");
    game.frame(1.0 / 72.0);
    let to_first = printed_to(
        &mut game,
        Loopback::FIRST,
        &mut first,
        (&mut files, &mut rand),
    );
    // `Host_Tell_f`'s text is `Cmd_Args`, the name too (NET-7.6).
    assert!(holds(&to_first, b"player2: player psst"), "{to_first:?}");
    let packets = player.loopback.receive(game.world_mut());
    assert!(
        !holds(&packets.concat(), b"psst"),
        "the second player's slot was not sent it"
    );
}

// spec INPUT-2.1, NET-7.12: a binding a local player's key runs holds that player's button
#[test]
fn a_local_players_binding_holds_its_own_button() {
    let mut game = game_with_room_for_bots();
    let player = game.join_local_player(2).unwrap().unwrap();
    game.type_console_as(player.loopback, b"+forward 119");
    assert_eq!(
        game.take_client_commands_of(player.loopback),
        vec![ClientCommand::Press(Button::Forward, Some(119))]
    );
    assert!(
        game.world_mut().take_client_commands().is_empty(),
        "not the first player's"
    );
}

// spec NET-7.9, NET-7.13: a local player leaving frees its slot for the next to join, and the
// game no longer has it
#[test]
fn a_local_player_leaving_frees_its_slot() {
    let mut game = game_with_room_for_bots();
    let second = game.join_local_player(2).unwrap().unwrap();
    let third = game.join_local_player(3).unwrap().unwrap();
    assert_eq!(third.loopback.id().slot(), 2);
    assert!(
        game.join_local_player(4).unwrap().is_none(),
        "every slot active"
    );
    assert_eq!(
        game.local_players(),
        [second, third],
        "a full game keeps none"
    );
    game.leave(second.loopback);
    assert!(!game.world().is_spawned(second.loopback.id()));
    assert_eq!(game.local_players(), [third]);
    let again = game.join_local_player(4).unwrap().unwrap();
    assert_eq!(again.loopback, second.loopback);
}

// spec NET-7.13: on the next level each local player comes back to the slot it had, before the
// bots come back to theirs, so a bot brought in where a player left keeps its own slot
#[test]
fn local_players_keep_their_slots_on_the_next_level() {
    let mut game = game_with_slots(4);
    let second = game.join_local_player(2).unwrap().unwrap();
    let third = game.join_local_player(3).unwrap().unwrap();
    game.leave(second.loopback);
    game.world_mut().console("addbot 1 Moss\n");
    game.frame(1.0 / 72.0);
    let slot = |n| qs_sim::ClientId::new(n).unwrap();
    assert_eq!(
        game.world().host_bots(),
        vec![slot(1)],
        "the bot took the freed slot"
    );
    let mut next = game_with_slots(4);
    next.carry_from(game);
    assert_eq!(next.local_players(), [third], "the player who left is gone");
    assert!(
        next.world().is_spawned(third.loopback.id()),
        "in its own slot"
    );
    assert_eq!(
        next.world().host_bots(),
        vec![slot(1)],
        "the bot kept its slot"
    );
    assert_eq!(next.world().client_name(slot(1)), Some(b"Moss".to_vec()));
    next.frame(1.0 / 72.0);
    assert_eq!(
        next.world().client_name(third.loopback.id()),
        Some(b"player3".to_vec()),
        "it sent its name again"
    );
}

// spec NET-7.13, WORLD-9.7: a level whose load a breakpoint stopped brings the last level's local
// players in only once it is loaded again to its end
#[test]
fn local_players_wait_for_a_held_load() {
    let dog = "{\n\"classname\" \"monster_dog\"\n\"origin\" \"0 0 40\"\n}\n";
    let (mut stopping, mut session) = game_with(dog);
    let line = source_line("void() monster_dog = {");
    call(
        &mut stopping,
        &mut session,
        "breakpoint/set",
        &json!({ "file": "t.qc", "line": line }),
    )
    .unwrap();
    let debugger = stopping.level_debugger().unwrap();
    let mut game = game_with_room_for_bots();
    let player = game.join_local_player(2).unwrap().unwrap();
    let (bytes, _) = progs_with_lines();
    let progs = Progs::read(&bytes).unwrap();
    let lump = format!("{{\n\"classname\" \"worldspawn\"\n}}\n{dog}");
    let map = floor(Box::leak(lump.into_bytes().into_boxed_slice()));
    let options = LoadOptions {
        maxplayers: qs_sim::MaxPlayers::new(3),
        ..LoadOptions::default()
    };
    let mut world = World::prepare(&progs, "test", &map, Rc::new(|_| None), options).unwrap();
    let held = HeldSpawn::spawn(&mut world, &progs, debugger)
        .unwrap()
        .unwrap();
    let level = NextLevel {
        map: "test".to_owned(),
        carried: None,
        host: world.host_state(),
        connection: Connection::New,
        spot: None,
        arrival: None,
    };
    let mut next = Game::new(world, bytes.clone(), Reporting::Off);
    next.hold_load(held, level, "progs.dat");
    next.carry_from(game);
    assert!(
        next.local_players().is_empty(),
        "not in the half-spawned world"
    );
    assert!(!next.world().is_spawned(player.loopback.id()));
    let mut loaded = game_with_room_for_bots();
    loaded.carry_from(next);
    assert_eq!(loaded.local_players(), [player]);
    assert!(loaded.world().is_spawned(player.loopback.id()));
}

// spec BOT-9.3, NET-7.1: a deathmatch started with three bots, as map.play_from_here starts one
// (`-listen 8 --bots 3`), has its player and the three bots in the game after its first frame
#[test]
fn a_deathmatch_with_three_bots_spawns_the_player_and_the_bots() {
    let args = crate::Args::parse_words(
        ["-listen", "8", "--bots", "3", "--bot-skill", "2", "dm"].map(str::to_owned),
    )
    .unwrap();
    let maxplayers = args.maxplayers();
    let settings = args.new_game_settings(maxplayers);
    let (bytes, _) = progs_with_lines();
    let progs = Progs::read(&bytes).unwrap();
    let lump = "{\n\"classname\" \"worldspawn\"\n}\n".to_owned();
    let map = floor(Box::leak(lump.into_bytes().into_boxed_slice()));
    let options = LoadOptions {
        maxplayers,
        settings,
        ..LoadOptions::default()
    };
    let mut world = World::load(&progs, "dm", &map, Rc::new(|_| None), options).unwrap();
    world.connect(&progs).unwrap();
    let mut game = Game::new(world, bytes, Reporting::Off);
    assert_eq!(game.world().setting("deathmatch"), Some(1.0));
    for line in args.bot_lines() {
        game.world_mut().console(&line);
    }
    game.frame(1.0 / 72.0);
    let slot = |n| qs_sim::ClientId::new(n).unwrap();
    assert!(
        game.world().is_spawned(qs_sim::ClientId::FIRST),
        "the player"
    );
    assert_eq!(game.world().host_bots(), vec![slot(1), slot(2), slot(3)]);
    for n in 1..=3 {
        assert!(game.world().is_spawned(slot(n)), "bot {n}");
    }
    game.frame(1.0 / 72.0);
    assert_eq!(game.bots.skill(slot(1)), Some(qs_sim::Skill::Hard));
}

// spec CLIENT-1.8: in Quake, as in QuakeWorld, the text the server stuffed into a local client
// runs in that player's console at the next frame: the host's for the first player, its own for
// another, so a command each forwards is sent from its own slot
#[test]
fn stuffed_text_runs_in_each_local_players_console() {
    let mut game = game_with_room_for_bots();
    let player = game.join_local_player(2).unwrap().unwrap();
    game.frame(1.0 / 72.0);
    Loopback::FIRST.answer(
        game.world_mut(),
        &[
            qs_client::Event::StuffText(b"name ".to_vec()),
            qs_client::Event::StuffText(b"stuffed\n".to_vec()),
        ],
    );
    player.loopback.answer(
        game.world_mut(),
        &[qs_client::Event::StuffText(b"name second\n".to_vec())],
    );
    game.frame(1.0 / 72.0);
    game.frame(1.0 / 72.0);
    assert_eq!(
        game.world().client_name(Loopback::FIRST.id()),
        Some(b"stuffed".to_vec())
    );
    assert_eq!(
        game.world().client_name(player.loopback.id()),
        Some(b"second".to_vec())
    );
}

// spec CLIENT-12.1: a level that does not load prints id's "Couldn't spawn server" line and the
// reason to the console and the bridge
// spec CLIENT-12.2: the host stays on the level it was on
#[test]
fn a_level_that_does_not_load_says_so_and_stays() {
    let root = std::env::temp_dir().join(format!("qs-game-nomap-{}", std::process::id()));
    std::fs::create_dir_all(root.join("id1")).unwrap();
    let line = ["quakec-engine", "-basedir", root.to_str().unwrap()].map(str::to_owned);
    let args = <Args as clap::Parser>::try_parse_from(engine_style(line)).unwrap();
    let (mut game, _session) = game();
    game.take_events();
    let level = NextLevel {
        map: "nosuchmap".to_owned(),
        carried: None,
        host: game.world().host_state(),
        connection: Connection::New,
        spot: None,
        arrival: None,
    };
    let mut demos = Demos::new();
    let mut client = qs_client::Client::new(qs_client::MissionPacks::Standard);
    let outcome = args.act(
        &mut game,
        HostAction::Level(level),
        (&mut demos, &mut client),
    );
    let _gone = std::fs::remove_dir_all(&root);
    assert!(matches!(outcome, Outcome::Stay));
    let lines: Vec<String> = game
        .take_events()
        .into_iter()
        .filter(|(method, _)| *method == "console/line")
        .map(|(_, params)| params["text"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        lines.first().map(String::as_str),
        Some("Couldn't spawn server maps/nosuchmap.bsp")
    );
    assert!(
        lines
            .get(1)
            .is_some_and(|reason| reason.contains("is in none of the folders")),
        "{lines:?}"
    );
}

// spec BRIDGE-3.7: under Quake what the server sends the player's console goes over the bridge
// as console/line, and nothing else the client reads does
#[test]
fn what_the_server_prints_for_the_player_reaches_the_bridge() {
    let (mut game, _session) = game();
    game.take_events();
    game.bridge_prints(&[
        qs_client::Event::Print(b"Dune entered the game\n".to_vec()),
        qs_client::Event::WriteConfiguration,
    ]);
    let lines: Vec<Value> = game
        .take_events()
        .into_iter()
        .map(|(method, params)| json!([method, params["text"]]))
        .collect();
    assert_eq!(lines, [json!(["console/line", "Dune entered the game"])]);
    assert!(
        game.take_printed().is_empty(),
        "the screen's console prints it already"
    );
}

// spec BRIDGE-3.8: the pieces the server prints make one console/line when a line feed ends
// them, a print holding several lines makes one each, a talk marker is no character, and text
// after the last line feed waits for the rest of its line
#[test]
fn printed_pieces_make_one_line_at_their_line_feed() {
    let (mut game, _session) = game();
    game.take_events();
    let lines = |game: &mut Game, prints: &[&[u8]]| -> Vec<Value> {
        let events: Vec<qs_client::Event> = prints
            .iter()
            .map(|text| qs_client::Event::Print(text.to_vec()))
            .collect();
        game.bridge_prints(&events);
        game.take_events()
            .into_iter()
            .map(|(_, params)| params["text"].clone())
            .collect()
    };
    assert_eq!(
        lines(&mut game, &[b"health ", b"100", b"\n"]),
        [json!("health 100")]
    );
    assert_eq!(
        lines(&mut game, &[b"one\ntwo\nthr"]),
        [json!("one"), json!("two")]
    );
    assert_eq!(lines(&mut game, &[b"ee\n"]), [json!("three")]);
    assert_eq!(
        lines(&mut game, &[b"\x01Dune: hi\n", b"\n"]),
        [json!("Dune: hi"), json!("")]
    );
}

/// Every model a brush's, for a QuakeWorld client signing on to the floor.
pub(crate) struct Brushes;

impl qs_client::Models for Brushes {
    fn describe(&mut self, _name: &str) -> Option<qs_client::ModelInfo> {
        Some(qs_client::ModelInfo::brush())
    }

    fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
        None
    }
}

/// The progs of QuakeWorld's system definitions, a `worldspawn` that precaches the player's
/// model and an empty function for every other entry point.
pub(crate) fn quake_world_progs() -> Vec<u8> {
    let defs = SystemDefs::of(qc_progs::Definitions::QuakeWorld);
    let mut bodies = "string(string s) precache_model = #20;\n\
                      void() worldspawn = { precache_model(\"progs/player.mdl\"); };\n"
        .to_owned();
    for var in defs.globals() {
        if var.etype == Etype::Function && var.name != "worldspawn" {
            writeln!(bodies, "void() {} = {{}};", var.name).unwrap();
        }
    }
    let files = [("defs.qc", defs.defs_source()), ("bodies.qc", bodies)];
    let names = files.each_ref().map(|(name, _)| (*name).to_owned());
    let mut db = Db::new();
    let mut input = ModuleInput::default();
    for (i, (name, text)) in files.into_iter().enumerate() {
        db.set_file(FileId::new(i), PathBuf::from(name), text.into_bytes());
        input.compiled.push(FileId::new(i));
    }
    let compiled = compile_module(&mut db, &input, |id| names[id.index()].clone()).unwrap();
    qc_progs::write(&compiled.progs).unwrap()
}
