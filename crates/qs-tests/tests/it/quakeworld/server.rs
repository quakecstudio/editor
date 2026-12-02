// SPDX-License-Identifier: GPL-3.0-or-later

//! QuakeWorld's server in `qs-sim` (L-93, QW-5 to QW-8): its frame and clock, its movers, the
//! level's spawn and the clients' signon commands, each on a compiled room with a progs of the
//! test's own.

#![expect(
    clippy::panic,
    clippy::cast_possible_truncation,
    reason = "test code: a value of the wrong type is a failed test, and each expected value is a \
              double stored as a float, as id's C stores it"
)]

use std::rc::Rc;

use qc_progs::{Game, Progs, ReadOptions};
use qs_bsp::{Bsp, BspLoader};
use qs_map::{Brush, Item, MapFile, Surface, TexDef};
use qs_sim::{ClientId, LoadOptions, QcValue, World, WorldError};

use super::progs_with;
use crate::play_from_here::map;

/// One server frame at 72 frames a second, so the physics run every third (QW-5.2), as the
/// float `SV_Frame` takes (QW-5.1).
const TIC: f64 = (1.0_f32 / 72.0) as f64;

/// The builtins the tests' QuakeC calls, and a `worldspawn` that precaches the player's model
/// the baselines need (QW-7.3) before `body`.
fn source(worldspawn: &str, rest: &str) -> String {
    format!(
        "void(entity e, vector o) setorigin = #2;\n\
         void(entity e, string m) setmodel = #3;\n\
         void(entity e, vector min, vector max) setsize = #4;\n\
         entity() spawn = #14;\n\
         void(entity e) remove = #15;\n\
         string(string s) precache_model = #20;\n\
         float(vector v) pointcontents = #41;\n\
         float(string s) cvar = #45;\n\
         {rest}\n\
         void() worldspawn = {{ precache_model(\"progs/player.mdl\"); {worldspawn} }};\n"
    )
}

/// `map`'s BSP, compiled.
fn compiled(map: &[u8]) -> Vec<u8> {
    qs_map_bsp::Compiler::default()
        .compile(map, None)
        .unwrap()
        .bsp
}

/// The room with `entities`, point entities in map text, after its own.
fn room_with(entities: &[u8]) -> Vec<u8> {
    let mut text = map();
    text.push(b'\n');
    text.extend_from_slice(entities);
    text
}

/// The room with two pushers: `func_slider`, a block in the east room by its far wall, and
/// `func_lift`, a low platform on the west room's floor.
fn room_with_pushers() -> Vec<u8> {
    let surface = Surface {
        texture: b"wall".to_vec(),
        texdef: TexDef::Standard {
            shift: [0.0; 2],
            rotate: 0.0,
            scale: [1.0; 2],
        },
    };
    let mut pushers =
        MapFile::parse(b"{\n\"classname\" \"func_slider\"\n}\n{\n\"classname\" \"func_lift\"\n}\n")
            .unwrap();
    let boxes = [
        ([190.0, -16.0, 8.0], [222.0, 16.0, 40.0]),
        ([-150.0, -16.0, 0.0], [-100.0, 16.0, 8.0]),
    ];
    for (entity, (min, max)) in pushers.entities.iter_mut().zip(boxes) {
        entity
            .items
            .push(Item::Brush(Brush::cuboid(min, max, &surface).unwrap()));
    }
    room_with(&pushers.to_bytes())
}

/// A QuakeWorld world of `progs` on `bsp`, loaded and settled.
fn settled(progs: &Progs<'_>, bsp: &Bsp<'_>) -> World {
    let mut world = World::load(
        progs,
        "room",
        bsp,
        Rc::new(|_: &str| None),
        LoadOptions::default(),
    )
    .unwrap();
    world.settle(progs).unwrap();
    world
}

/// `n` server frames of [`TIC`].
fn frames(world: &mut World, progs: &Progs<'_>, n: usize) {
    for _ in 0..n {
        world.frame(progs, TIC).unwrap();
    }
}

/// Global `name`.
fn global(world: &World, progs: &Progs<'_>, name: &str) -> QcValue {
    let globals = world.named_globals(progs);
    globals.into_iter().find(|g| g.name == name).unwrap().value
}

/// Field `name` of edict `n`.
fn field(world: &World, progs: &Progs<'_>, n: usize, name: &str) -> QcValue {
    let fields = world.edict_fields(progs, n).unwrap();
    fields.into_iter().find(|f| f.name == name).unwrap().value
}

fn float(value: &QcValue) -> f32 {
    let &QcValue::Float(value) = value else {
        panic!("{value:?} is not a float");
    };
    value
}

fn vector(value: &QcValue) -> [f32; 3] {
    let &QcValue::Vector(value) = value else {
        panic!("{value:?} is not a vector");
    };
    value
}

fn entity(value: &QcValue) -> usize {
    let &QcValue::Entity(value) = value else {
        panic!("{value:?} is not an entity");
    };
    value
}

/// The progs of `source` for QuakeWorld.
fn quake_world(source: &str) -> Vec<u8> {
    progs_with(Game::QuakeWorld, source)
}

fn read(bytes: &[u8]) -> Progs<'_> {
    Progs::read_with(bytes, ReadOptions::of(Game::QuakeWorld)).unwrap()
}

// spec QW-5.1: each frame moves the server's clock on by the frame's time
// spec QW-5.2: the physics wait for sv_mintic of the server's own clock, so at 72 frames a second
// the first run is the third frame's, with the three frames' time as its frametime; a longer wait
// is cut to sv_maxtic while the clock keeps it all
// spec QW-7.3: the first map spawns with the clock at 0, so its two settle runs run nothing
#[test]
fn a_quake_world_world_runs_its_physics_on_its_own_clock() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source("", ""));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    let frametime = |world: &World| float(&global(world, &progs, "frametime"));
    assert_eq!(frametime(&world), 0.0);
    for _ in 0..2 {
        world.frame(&progs, TIC).unwrap();
        assert_eq!(frametime(&world), 0.0);
    }
    world.frame(&progs, TIC).unwrap();
    assert_eq!(frametime(&world), (3.0 * TIC) as f32);
    assert_eq!(
        float(&global(&world, &progs, "time")),
        (1.0 + 3.0 * TIC) as f32
    );
    world.frame(&progs, 1.0).unwrap();
    assert_eq!(frametime(&world), 0.1);
    assert_eq!(
        float(&global(&world, &progs, "time")),
        (1.0 + 3.0 * TIC + 1.0) as f32
    );
}

// spec QW-5.3: a run calls StartFrame, then each edict but the clients' in order
// spec QW-5.4: an edict runs once for each value of the clock, so newmis run early is not run
// again when the loop reaches it
// spec QW-5.5: newmis runs at once with a twentieth of a second, which the edicts after it keep
// spec QW-7.1: StartFrame runs before the map's entities spawn, with the clock at 1
#[test]
fn newmis_runs_at_once_and_the_rest_of_the_run_keeps_its_time() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "seen = starts; spawned_at = time;\n\
         a = spawn(); a.think = a_think; a.nextthink = 1.01;\n\
         c = spawn(); c.movetype = 5; setorigin(c, '-100 32 64'); c.velocity = '100 0 0';",
        "float starts, seen, spawned_at;\n\
         entity a, b, c;\n\
         void() StartFrame = { starts = starts + 1; };\n\
         void() a_think = { b = spawn(); b.movetype = 5; setorigin(b, '-100 0 64');\n\
         b.velocity = '100 0 0'; newmis = b; };",
    ));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    assert_eq!(float(&global(&world, &progs, "seen")), 1.0);
    assert_eq!(float(&global(&world, &progs, "spawned_at")), 1.0);
    frames(&mut world, &progs, 2);
    assert_eq!(float(&global(&world, &progs, "starts")), 1.0);
    frames(&mut world, &progs, 1);
    assert_eq!(float(&global(&world, &progs, "starts")), 2.0);
    let b = entity(&global(&world, &progs, "b"));
    let c = entity(&global(&world, &progs, "c"));
    assert!(b > c, "newmis comes after c, b {b} c {c}");
    assert_eq!(
        vector(&field(&world, &progs, b, "origin")),
        [-95.0, 0.0, 64.0]
    );
    assert_eq!(
        vector(&field(&world, &progs, c, "origin")),
        [-95.0, 32.0, 64.0]
    );
    assert_eq!(
        float(&field(&world, &progs, b, "lastruntime")),
        (3.0 * TIC) as f32
    );
    assert_eq!(
        float(&global(&world, &progs, "frametime")),
        (3.0 * TIC) as f32
    );
}

// spec QW-5.4: a walking edict, MOVETYPE_WALK, is a bad movetype to the server's physics
#[test]
fn a_walking_edict_is_a_bad_movetype() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source("local entity w; w = spawn(); w.movetype = 3;", ""));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    frames(&mut world, &progs, 2);
    let Err(WorldError::Frame(error)) = world.frame(&progs, TIC) else {
        panic!("the third frame runs the physics");
    };
    assert_eq!(error.message(), "SV_Physics: bad movetype 3");
}

// spec QW-6.1: a think runs again while its next think falls in the frame, and a think that
// frees its entity stops the entity's move
#[test]
fn thinks_run_until_the_next_is_past_the_frame() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "d = spawn(); d.think = d_think; d.nextthink = 1;\n\
         e = spawn(); e.think = e_think; e.nextthink = 1; e.movetype = 5;\n\
         setorigin(e, '-100 0 64'); e.velocity = '100 0 0';",
        "float thinks, removed;\n\
         entity d, e;\n\
         void() d_think = { thinks = thinks + 1; self.nextthink = time + 0.01; };\n\
         void() e_think = { removed = removed + 1; remove(self); };",
    ));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    frames(&mut world, &progs, 3);
    // Thinks at 1 + 3/72, then every hundredth to 1 + 6/72.
    assert_eq!(float(&global(&world, &progs, "thinks")), 5.0);
    assert_eq!(float(&global(&world, &progs, "removed")), 1.0);
    let e = entity(&global(&world, &progs, "e"));
    assert!(world.edict_fields(&progs, e).is_none(), "e is free");
}

// spec QW-6.2: gravity is the level's movevars, read once when it spawns, with no scale per entity
// spec QW-6.3: a tossed entity moving up leaves the ground and moves
// spec QW-7.3: the movement settings are read into movevars after the entities spawn
#[test]
fn tossed_entities_fall_by_the_levels_gravity() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "g = spawn(); g.movetype = 6; setorigin(g, '-100 0 64');\n\
         h = spawn(); h.movetype = 6; h.flags = 512; setorigin(h, '-100 32 64');\n\
         h.velocity = '0 0 100';",
        "entity g, h;",
    ));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    assert!(world.set_setting("sv_gravity", 100.0));
    frames(&mut world, &progs, 3);
    let fall = (0.0 - 800.0 * 3.0 * TIC) as f32;
    let g = entity(&global(&world, &progs, "g"));
    assert_eq!(
        vector(&field(&world, &progs, g, "velocity")),
        [0.0, 0.0, fall]
    );
    let h = entity(&global(&world, &progs, "h"));
    assert_eq!(float(&field(&world, &progs, h, "flags")), 0.0);
    let rise = (100.0 - 800.0 * 3.0 * TIC) as f32;
    assert_eq!(
        vector(&field(&world, &progs, h, "velocity")),
        [0.0, 0.0, rise]
    );
    assert!(vector(&field(&world, &progs, h, "origin"))[2] > 64.0);
}

// spec QW-6.2: a falling step mover lands hard by the level's gravity, not the setting's since
#[test]
fn a_step_mover_lands_hard_by_the_levels_gravity() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "s = spawn(); s.movetype = 4; setsize(s, '-16 -16 0', '16 16 16');\n\
         setorigin(s, '-100 0 1'); s.velocity = '0 0 -100';",
        "entity s;",
    ));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    // -100 is below the level's 800 * -0.1, but not below 2000 * -0.1.
    assert!(world.set_setting("sv_gravity", 2000.0));
    frames(&mut world, &progs, 3);
    let s = entity(&global(&world, &progs, "s"));
    assert_eq!(float(&field(&world, &progs, s, "flags")), 512.0, "landed");
    let sounds = world.take_sounds();
    assert_eq!(sounds.len(), 1);
    assert_eq!(sounds[0].sample, "demon/dland2.wav");
}

/// The pushers' progs: `func_slider` moves east at 48 units a second, its `blocked` counting,
/// and `func_lift` is `lift`, carrying `rider`, which `worldspawn` sets on it.
fn pusher_source(worldspawn: &str, lift: &str) -> String {
    source(
        &format!(
            "rider = spawn(); rider.movetype = 6; rider.solid = 3; rider.flags = 512;\n\
             setsize(rider, '-16 -16 -24', '16 16 32'); setorigin(rider, '-125 0 32.5');\n\
             {worldspawn}"
        ),
        &format!(
            "float blocks;\n\
             entity blocker, box, rider, slider, lift;\n\
             void() slider_blocked = {{ blocks = blocks + 1; blocker = other; }};\n\
             void() func_slider = {{ self.movetype = 7; self.solid = 4; setmodel(self, self.model);\n\
             self.velocity = '48 0 0'; self.nextthink = 10; self.blocked = slider_blocked;\n\
             slider = self; }};\n\
             void() lift_think = {{ setorigin(self, self.origin + '0 0 4'); }};\n\
             void() func_lift = {{ self.movetype = 7; self.solid = 4; setmodel(self, self.model);\n\
             rider.groundentity = self; lift = self; {lift} }};\n"
        ),
    )
}

/// A box by the east wall, in the slider's way, of solid `solid`.
fn boxed(solid: u8) -> String {
    format!(
        "box = spawn(); box.movetype = 6; box.solid = {solid}; box.flags = 512;\n\
         setsize(box, '-16 -16 -24', '16 16 32'); setorigin(box, '239 0 25');"
    )
}

// spec QW-6.4: an entity a pusher cannot move out of its way blocks it: the pusher goes back and
// its blocked runs with other the blocker
// spec QW-6.5: a blocked pusher's ltime does not move on
#[test]
fn a_pusher_is_blocked_by_what_it_cannot_move() {
    let bsp_bytes = compiled(&room_with_pushers());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&pusher_source(&boxed(3), "self.nextthink = 10;"));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    frames(&mut world, &progs, 3);
    let slider = entity(&global(&world, &progs, "slider"));
    assert_eq!(float(&global(&world, &progs, "blocks")), 1.0);
    assert_eq!(
        global(&world, &progs, "blocker"),
        global(&world, &progs, "box")
    );
    assert_eq!(vector(&field(&world, &progs, slider, "origin")), [0.0; 3]);
    assert_eq!(float(&field(&world, &progs, slider, "ltime")), 0.0);
}

// spec QW-6.4: an entity a pusher cannot move that is SOLID_NOT is flattened to a corpse and the
// pusher moves on
// spec QW-6.5: a pusher that was not blocked moves its ltime on
#[test]
fn a_pusher_flattens_a_corpse_in_its_way() {
    let bsp_bytes = compiled(&room_with_pushers());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&pusher_source(&boxed(0), "self.nextthink = 10;"));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    frames(&mut world, &progs, 3);
    let slider = entity(&global(&world, &progs, "slider"));
    let box_ = entity(&global(&world, &progs, "box"));
    assert_eq!(float(&global(&world, &progs, "blocks")), 0.0);
    assert_eq!(
        vector(&field(&world, &progs, box_, "mins")),
        [0.0, 0.0, -24.0]
    );
    assert_eq!(
        vector(&field(&world, &progs, box_, "maxs")),
        [0.0, 0.0, -24.0]
    );
    assert_eq!(
        vector(&field(&world, &progs, box_, "origin")),
        [239.0, 0.0, 25.0]
    );
    assert_eq!(
        vector(&field(&world, &progs, slider, "origin")),
        [2.0, 0.0, 0.0]
    );
    assert_eq!(
        float(&field(&world, &progs, slider, "ltime")),
        (3.0 * TIC) as f32
    );
}

// spec QW-6.4: an entity standing on a pusher moves with it, by its origin
#[test]
fn a_pusher_carries_its_rider() {
    let bsp_bytes = compiled(&room_with_pushers());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&pusher_source(
        "",
        "self.velocity = '0 0 24'; self.nextthink = 10;",
    ));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    frames(&mut world, &progs, 3);
    let lift = entity(&global(&world, &progs, "lift"));
    let rider = entity(&global(&world, &progs, "rider"));
    assert_eq!(
        vector(&field(&world, &progs, lift, "origin")),
        [0.0, 0.0, 1.0]
    );
    assert_eq!(
        vector(&field(&world, &progs, rider, "origin")),
        [-125.0, 0.0, 33.5]
    );
}

// spec QW-6.6: a pusher's think that moves it pushes its rider along that move
#[test]
fn a_pusher_think_that_moves_it_pushes() {
    let bsp_bytes = compiled(&room_with_pushers());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&pusher_source(
        "",
        "self.think = lift_think; self.nextthink = 0.01;",
    ));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    frames(&mut world, &progs, 3);
    let lift = entity(&global(&world, &progs, "lift"));
    let rider = entity(&global(&world, &progs, "rider"));
    assert_eq!(
        vector(&field(&world, &progs, lift, "origin")),
        [0.0, 0.0, 4.0]
    );
    assert_eq!(
        vector(&field(&world, &progs, rider, "origin")),
        [-125.0, 0.0, 36.5]
    );
}

// spec QW-6.7: pointcontents reads a current as itself in QuakeWorld, where Quake's reads water
#[test]
fn currents_stay_currents() {
    const CONTENTS_EMPTY: i32 = -1;
    const CONTENTS_CURRENT_0: i32 = -9;
    let bsp_bytes = compiled(&map());
    let mut bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    for leaf in &mut bsp.leafs {
        if leaf.contents == CONTENTS_EMPTY {
            leaf.contents = CONTENTS_CURRENT_0;
        }
    }
    let text = source("pc = pointcontents('-100 0 64');", "float pc;");
    for (game, contents) in [(Game::QuakeWorld, -9.0), (Game::Quake, -3.0)] {
        let bytes = progs_with(game, &text);
        let progs = Progs::read_with(&bytes, ReadOptions::of(game)).unwrap();
        let world = settled(&progs, &bsp);
        assert_eq!(float(&global(&world, &progs, "pc")), contents, "{game:?}");
    }
}

// spec QW-7.1: the world's edict is the map's model, SOLID_BSP and MOVETYPE_PUSH, and mapname
// is set before the entities spawn
#[test]
fn the_world_is_set_before_the_entities_spawn() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source("named = mapname;", "string named;"));
    let progs = read(&bytes);
    let world = settled(&progs, &bsp);
    assert_eq!(float(&field(&world, &progs, 0, "modelindex")), 1.0);
    assert_eq!(float(&field(&world, &progs, 0, "solid")), 4.0);
    assert_eq!(float(&field(&world, &progs, 0, "movetype")), 7.0);
    assert_eq!(
        global(&world, &progs, "named"),
        QcValue::String(b"room".to_vec())
    );
}

// spec QW-7.2: the map's entities are inhibited by NOT_DEATHMATCH alone, none by skill, and a key
// is read with its trailing spaces
#[test]
fn only_not_deathmatch_inhibits() {
    let bsp_bytes = compiled(&room_with(
        b"{\n\"classname\" \"thing\"\n\"spawnflags\" \"2048\"\n}\n\
         {\n\"classname\" \"thing\"\n\"spawnflags\" \"1792\"\n}\n\
         {\n\"classname\" \"thing\"\n\"health \" \"5\"\n}\n",
    ));
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "",
        "float things, healths;\n\
         void() thing = { things = things + 1; healths = healths + self.health; };",
    ));
    let progs = read(&bytes);
    let world = settled(&progs, &bsp);
    assert_eq!(float(&global(&world, &progs, "things")), 2.0);
    assert_eq!(float(&global(&world, &progs, "healths")), 0.0);
}

// spec QW-7.3: the baselines fail when the level did not precache the player's model
#[test]
fn the_baselines_need_the_players_model() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = progs_with(Game::QuakeWorld, "");
    let progs = read(&bytes);
    let mut world = World::load(
        &progs,
        "room",
        &bsp,
        Rc::new(|_: &str| None),
        LoadOptions::default(),
    )
    .unwrap();
    let Err(WorldError::Frame(error)) = world.settle(&progs) else {
        panic!("the baselines fail");
    };
    assert_eq!(
        error.message(),
        "SV_ModelIndex: model progs/player.mdl not precached"
    );
}

// spec QW-7.4: the server's settings are QuakeWorld's with its defaults, and Quake's own are not
// there
#[test]
fn the_settings_are_quake_worlds() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "dm = cvar(\"deathmatch\"); sk = cvar(\"skill\");",
        "float dm, sk;",
    ));
    let progs = read(&bytes);
    let world = settled(&progs, &bsp);
    for (name, value) in [
        ("deathmatch", 1.0),
        ("sv_aim", 2.0),
        ("sv_mintic", 0.03),
        ("sv_maxtic", 0.1),
        ("sv_gravity", 800.0),
        ("sv_maxspeed", 320.0),
    ] {
        assert_eq!(world.setting(name), Some(value), "{name}");
    }
    for name in ["skill", "coop", "noexit"] {
        assert_eq!(world.setting(name), None, "{name}");
    }
    assert_eq!(float(&global(&world, &progs, "dm")), 1.0);
    assert_eq!(float(&global(&world, &progs, "sk")), 0.0);
}

// spec QW-8.1: connect runs SetNewParms and keeps the parms as the client's
// spec QW-8.2: spawn for another level, or a start past the clients, does nothing; for this one
// it clears and names the client's edict, its gravity 1 and maxspeed sv_maxspeed
// spec QW-8.3: begin copies the parms back and runs ClientConnect and PutClientInServer with self
// the client's edict, once
// spec QW-8.4: the other commands, god among them, run no QuakeC
#[test]
fn a_client_signs_on() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "",
        ".float gravity, maxspeed;\n\
         float newparms, connects, puts, seen_parm;\n\
         entity put;\n\
         void() SetNewParms = { newparms = newparms + 1; parm1 = 7; };\n\
         void() ClientConnect = { connects = connects + 1; seen_parm = parm1; };\n\
         void() PutClientInServer = { puts = puts + 1; put = self; };",
    ));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    let id = ClientId::new(0).unwrap();
    let send = |world: &mut World, text: &str| {
        world.client_command(id, text);
        world.frame(&progs, TIC).unwrap();
    };
    send(&mut world, "connect \"player\"");
    assert_eq!(float(&global(&world, &progs, "newparms")), 1.0);
    for refused in ["spawn 2 0", "spawn 1 33", "spawn 1 -1"] {
        send(&mut world, refused);
        assert_eq!(
            field(&world, &progs, 1, "netname"),
            QcValue::String(Vec::new()),
            "{refused}"
        );
    }
    send(&mut world, "spawn 1 32");
    assert_eq!(
        field(&world, &progs, 1, "netname"),
        QcValue::String(b"player".to_vec())
    );
    send(&mut world, "spawn 1 0");
    assert_eq!(
        field(&world, &progs, 1, "netname"),
        QcValue::String(b"player".to_vec())
    );
    assert_eq!(float(&field(&world, &progs, 1, "colormap")), 1.0);
    assert_eq!(float(&field(&world, &progs, 1, "gravity")), 1.0);
    assert_eq!(float(&field(&world, &progs, 1, "maxspeed")), 320.0);
    send(&mut world, "god");
    assert_eq!(float(&field(&world, &progs, 1, "flags")), 0.0);
    assert_eq!(float(&global(&world, &progs, "connects")), 0.0);
    send(&mut world, "begin 1");
    send(&mut world, "begin 1");
    assert_eq!(float(&global(&world, &progs, "connects")), 1.0);
    assert_eq!(float(&global(&world, &progs, "puts")), 1.0);
    assert_eq!(float(&global(&world, &progs, "seen_parm")), 7.0);
    assert_eq!(entity(&global(&world, &progs, "put")), 1);
    assert!(world.is_spawned(id));
}

// spec QW-7.1: each later level's spawncount is one more, and realtime and SV_Physics's old_time
// go on from the level before
#[test]
fn the_next_level_carries_the_clocks_and_counts_its_spawn() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source("", ""));
    let progs = read(&bytes);
    let mut first = settled(&progs, &bsp);
    frames(&mut first, &progs, 3);
    let waited = 0.02;
    first.frame(&progs, waited).unwrap();
    let mut world = World::load(
        &progs,
        "room",
        &bsp,
        Rc::new(|_: &str| None),
        LoadOptions {
            host: Some(first.host_state()),
            ..LoadOptions::default()
        },
    )
    .unwrap();
    world.settle(&progs).unwrap();
    assert_eq!(float(&global(&world, &progs, "frametime")), 0.0);
    world.frame(&progs, TIC).unwrap();
    assert_eq!(
        float(&global(&world, &progs, "frametime")),
        (f64::from(waited as f32) + TIC) as f32
    );
    let id = ClientId::new(0).unwrap();
    for text in ["connect \"player\"", "spawn 1 0"] {
        world.client_command(id, text);
        world.frame(&progs, TIC).unwrap();
    }
    assert_eq!(
        field(&world, &progs, 1, "netname"),
        QcValue::String(Vec::new())
    );
    world.client_command(id, "spawn 2 0");
    world.frame(&progs, TIC).unwrap();
    assert_eq!(
        field(&world, &progs, 1, "netname"),
        QcValue::String(b"player".to_vec())
    );
}

// spec QW-6.8: a move whose thinks run LIMIT_RUNAWAY times fails with a fatal error
#[test]
fn a_think_that_never_ends_fails_the_frame() {
    let bsp_bytes = compiled(&map());
    let bsp = Bsp::read(&bsp_bytes, BspLoader::default()).unwrap();
    let bytes = quake_world(&source(
        "local entity d; d = spawn(); d.think = d_think; d.nextthink = 1;",
        "void() d_think = { self.nextthink = time; };",
    ));
    let progs = read(&bytes);
    let mut world = settled(&progs, &bsp);
    frames(&mut world, &progs, 2);
    let Err(WorldError::Frame(error)) = world.frame(&progs, TIC) else {
        panic!("the third frame runs the physics");
    };
    assert_eq!(
        error.message(),
        "SV_RunThink: more than 100000 thinks in one move"
    );
}
